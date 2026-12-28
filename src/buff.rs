//! Port of app/battle/models/buff.dart.
use crate::battle::*;
use crate::enums::*;
use crate::gamedata::*;
use crate::indiv;
use crate::skill::SkillInfoType;
use crate::svt::Order;
use crate::vals::DataVals;
use std::cell::Cell;

pub const NO_FIELD: i64 = 1;
pub const NO_ACT: i64 = 16;

#[derive(Clone, Debug)]
pub struct BuffData {
    pub buff: &'static Buff,
    pub vals: &'static DataVals,
    pub addOrder: i64,
    pub count: i64,
    pub logicTurn: i64,
    pub param: i64,
    pub additionalParam: i64,
    pub tdTypeChange: Option<&'static Td>,
    pub shortenMaxCountEachSkill: Option<Vec<i64>>,
    pub intervalTurn: Cell<i64>,
    pub ownerUniqueId: Option<i64>,
    pub activatorUniqueId: Option<i64>,
    pub isUsed: Cell<bool>,
    pub passive: bool,
    pub skillInfoType: Option<SkillInfoType>,
    pub state: i64,
}

impl BuffData {
    pub fn new(buff: &'static Buff, vals: &'static DataVals, addOrder: i64) -> BuffData {
        BuffData {
            buff,
            vals,
            addOrder,
            count: vals.Count.unwrap_or(-1),
            logicTurn: vals.Turn.map_or(-1, |t| t * 2),
            param: vals.Value.unwrap_or(0),
            additionalParam: vals.Value2.unwrap_or(0),
            tdTypeChange: None,
            shortenMaxCountEachSkill: None,
            intervalTurn: Cell::new(-1),
            ownerUniqueId: None,
            activatorUniqueId: None,
            isUsed: Cell::new(false),
            passive: false,
            skillInfoType: None,
            state: 0,
        }
    }
    pub fn irremovable(&self) -> bool {
        self.passive || self.vals.isUnSubState || self.vals.isIgnoreIndividuality || self.vals.isUnSubStateWhileLinkedToOthers
    }
    pub fn traits(&self) -> Vec<i64> {
        let mut r = self.buff.vals.clone();
        r.extend(self.vals.get_add_individuality());
        r
    }
    pub fn has_trait(&self, t: i64) -> bool {
        self.buff.vals.contains(&t) || self.vals.get_add_individuality().contains(&t)
    }
    pub fn check_act(&self) -> bool {
        self.state & (NO_ACT | NO_FIELD) == 0
    }
    pub fn check_field(&self) -> bool {
        self.state & NO_FIELD == 0
    }
    pub fn set_state(&mut self, s: i64, on: bool) {
        if on {
            self.state |= s
        } else {
            self.state &= !s
        }
    }
    pub fn can_stack(&self, group: i64) -> bool {
        group == 0 || group != self.buff.buffGroup
    }
    pub fn use_once(&mut self) {
        self.isUsed.set(false);
        if self.count > 0 {
            self.count -= 1;
        }
    }
    pub fn turn_pass(&mut self) {
        if self.logicTurn > 0 {
            self.logicTurn -= 1;
        }
    }
    pub fn turn_pass_param_add(&mut self) {
        let v = self.vals;
        let Some(add) = v.ParamAdd else { return };
        if v.ParamAddSelfIndividuality.is_none()
            && v.ParamAddOpIndividuality.is_none()
            && v.ParamAddFieldIndividuality.is_none()
            && v.ParamAddSelfIndividualityAndCheck.is_none()
            && v.ParamAddOpIndividualityAndCheck.is_none()
            && v.ParamAddFieldIndividualityAndCheck.is_none()
        {
            self.param += add;
            self.param = clamp(self.param, 0, some(v.ParamMax, "ParamMax"));
        }
    }
}

/// `BattleBuff`: lists of buff ids.
#[derive(Clone, Debug, Default)]
pub struct BuffList {
    pub passive: Vec<Bid>,
    pub active: Vec<Bid>,
    pub commandCode: Vec<Bid>,
}

impl BuffList {
    /// `getAllBuffs`
    pub fn all(&self) -> Vec<Bid> {
        let mut v = self.passive.clone();
        v.extend(&self.active);
        v.extend(&self.commandCode);
        v
    }
}

/// Optional arguments of `shouldActivateBuff`.
#[derive(Clone, Copy, Default)]
pub struct BuffCheck<'a> {
    pub opponent: Option<&'a [i64]>,
    pub no_battle: bool,
    pub skillInfoType: Option<SkillInfoType>,
    pub received: Option<&'a [&'static BaseFunc]>,
    pub triggeredSkillIds: Option<&'a [i64]>,
    pub buffToCheck: Option<&'static Buff>,
    pub actorTargetFlag: Option<i64>,
}

/// `BuffScript.matchesValueCondition`
pub fn matches_value_condition(value: i64, cond: &str) -> bool {
    let digits: String = cond.chars().filter(char::is_ascii_digit).collect();
    let t = digits.parse::<i64>().ok().filter(|v| *v <= 0x7fffffff).unwrap_or(0);
    if cond.contains("!=") || cond.contains("<>") {
        return value != t;
    }
    let eq = cond.contains('=');
    if cond.contains('>') {
        return if eq { value >= t } else { value > t };
    }
    if cond.contains('<') {
        return if eq { value <= t } else { value < t };
    }
    value == t
}

/// `FuncTriggerActorTargetFlag.fromValue`
fn flags(v: i64) -> impl Iterator<Item = i64> {
    [1, 2, 4, 8, 16].into_iter().filter(move |f| f & v != 0)
}

impl Battle {
    /// Buffs of a list that act now (`checkAct`).
    pub fn acting<'a>(&'a self, l: &'a [Bid]) -> impl DoubleEndedIterator<Item = Bid> + 'a {
        l.iter().copied().filter(|b| self.buffs[*b].check_act())
    }
    pub fn valid_iter(&self, s: Sid, order: Order) -> impl Iterator<Item = Bid> + '_ {
        let l = &self.svts[s].buffs;
        let (a, b) = if order == Order::ActiveFirst { (&l.active, &l.passive) } else { (&l.passive, &l.active) };
        self.acting(a).chain(self.acting(b)).chain(self.acting(&l.commandCode))
    }
    pub fn valid_buffs(&self, s: Sid) -> Vec<Bid> {
        self.valid_iter(s, Order::PassiveFirst).collect()
    }
    /// `collectBuffsPerAction`
    pub fn per_action(&self, buffs: impl IntoIterator<Item = Bid>, a: BuffAction) -> Vec<Bid> {
        let Some(i) = game().action(a) else { return vec![] };
        buffs.into_iter().filter(|b| i.types[self.buffs[*b].buff.ty as usize]).collect()
    }
    pub fn check_used_buff(&mut self, s: Sid) {
        for passive in [true, false] {
            let l = if passive { &self.svts[s].buffs.passive } else { &self.svts[s].buffs.active };
            // Dart filters first and then replaces the list.
            let keep: Vec<Bid> = l.iter().copied().filter(|b| !self.check_buff_clear(*b)).collect();
            if passive {
                self.svts[s].buffs.passive = keep
            } else {
                self.svts[s].buffs.active = keep
            }
        }
    }
    pub fn check_buff_clear(&self, b: Bid) -> bool {
        let x = &self.buffs[b];
        if let (true, Some(t)) = (x.vals.isSyncUsedSameIndivBuffActorOnField, x.vals.SameIndivBuffActorOnField) {
            return !self.nonnull_all_actors().into_iter().any(|s| {
                self.valid_buffs(s).into_iter().any(|b| {
                    let y = &self.buffs[b];
                    y.has_trait(t) && y.count != 0 && y.logicTurn != 0
                })
            });
        }
        x.count == 0 || x.logicTurn == 0
    }
    /// `BattleBuff.isSelectable`
    /// `BattleBuff.selfTurnPass`
    pub fn buffs_self_turn_pass(&mut self, s: Sid) {
        for b in self.valid_buffs(s) {
            self.buffs[b].turn_pass_param_add();
        }
        for b in self.svts[s].buffs.all() {
            let i = &self.buffs[b].intervalTurn;
            if i.get() > 0 {
                i.set(i.get() - 1);
            }
        }
    }
    /// `BattleBuff.turnProgress`
    pub fn buffs_turn_progress(&mut self, s: Sid) {
        for b in self.svts[s].buffs.all() {
            if self.buffs[b].check_field() {
                self.buffs[b].turn_pass();
            }
        }
    }

    /// `BuffData.getValue`; `with_battle` is false where Dart passes no battle data.
    pub fn buff_value(&self, b: Bid, me: Sid, opponent: Option<Sid>, with_battle: bool) -> i64 {
        let x = &self.buffs[b];
        let v = x.vals;
        let mut add_value = 0;
        if let Some(per) = v.ParamAddValue.or(v.SnapShotParamAddValue) {
            let mut n = 0;
            let target_type = v.ParamAddIndividualityTargetType.and_then(FuncTargetType::from_value);
            let max_count = v.ParamAddMaxCount.or(v.SnapShotParamAddMaxCount);
            let max_value = v.ParamAddMaxValue.or(v.SnapShotParamAddMaxValue);
            let mut self_and =
                v.ParamAddSelfIndividualityAndCheck.as_ref().or(v.SnapShotParamAddSelfIndividualityAndCheck.as_ref());
            let opp_and = v.ParamAddOpIndividualityAndCheck.as_ref().or(v.SnapShotParamAddOpIndividualityAndCheck.as_ref());
            let field_and =
                v.ParamAddFieldIndividualityAndCheck.as_ref().or(v.SnapShotParamAddFieldIndividualityAndCheck.as_ref());
            let mut self_check = v.ParamAddSelfIndividuality.as_ref().or(v.SnapShotParamAddSelfIndv.as_ref());
            let opp_check = v.ParamAddOpIndividuality.as_ref().or(v.SnapShotParamAddOpIndv.as_ref());
            let field_check = v.ParamAddFieldIndividuality.as_ref().or(v.SnapShotParamAddFieldIndv.as_ref());
            let targets = match target_type {
                Some(t) if with_battle => {
                    let (ally, enemy) = (self.targeted_ally(Some(me), true), self.targeted_enemy(Some(me), true));
                    self.simple_function_target(t, Some(me), ally, enemy, true)
                }
                _ => std::iter::once(me).chain(opponent).collect(),
            };
            if target_type.is_some() {
                self_check = self_check.or(opp_check);
                self_and = self_and.or(opp_and);
            }
            for t in targets {
                let extra = self.buff_traits(t, false, v.isIgnoreIndivUnreleaseable, v.isIncludeIgnoreIndividuality);
                let traits = self.get_traits(t, &extra);
                let (and, check) = if self.svts[t].uniqueId == self.svts[me].uniqueId {
                    (self_and, self_check)
                } else {
                    (opp_and, opp_check)
                };
                if let Some(a) = and {
                    n += indiv::signed_matched_multi(&traits, a);
                }
                if let Some(c) = check {
                    n += indiv::matched_total(&traits, c);
                }
            }
            if with_battle {
                if let Some(a) = field_and {
                    n += indiv::signed_matched_multi(&self.quest_individuality(), a);
                }
                if let Some(c) = field_check {
                    n += indiv::count_any(&self.quest_individuality(), c);
                }
            }
            if let Some(m) = max_count {
                n = n.min(m);
            }
            add_value += n * per;
            if let Some(m) = max_value {
                add_value = add_value.min(m);
            }
        }
        let mut base = x.param;
        if v.RatioHPLow.is_some() || v.RatioHPHigh.is_some() {
            let lower = v.RatioHPHigh.unwrap_or(0);
            let addition = v.RatioHPLow.unwrap_or(0) - lower;
            let max_ratio = v.RatioHPRangeHigh.unwrap_or(1000);
            let min_ratio = v.RatioHPRangeLow.unwrap_or(0);
            let now = to_int(self.svts[me].hp as f64 / self.max_hp(me) as f64 * 1000.0);
            let applied = if now > max_ratio { 0 } else { lower };
            let pct = (max_ratio - clamp(now, min_ratio, max_ratio)) as f64 / (max_ratio - min_ratio) as f64;
            base += applied + to_int(addition as f64 * pct);
        }
        base + add_value
    }

    /// `shouldActivateBuffNoProbabilityCheck`
    pub fn buff_active_no_roll(&self, b: Bid, traits: &[i64], c: BuffCheck) -> bool {
        let x = &self.buffs[b];
        if !x.check_act() || !self.check_buff_vals(b, traits, &c) || !self.check_buff_script(b, traits, &c) {
            return false;
        }
        let bf = x.buff;
        if matches!(bf.ty, BuffType::addIndividuality | BuffType::subIndividuality) {
            return true;
        }
        match bf.script.checkIndvType {
            Some(1 | 3) => indiv::check_all(Some(traits), Some(&bf.ckSelfIndv)) && indiv::check_all(c.opponent, Some(&bf.ckOpIndv)),
            Some(4) => {
                let p = indiv::is_partial_match;
                indiv::check_or(Some(traits), Some(&bf.ckSelfIndv), p, p)
                    && indiv::check_or(Some(c.opponent.unwrap_or(&[])), Some(&bf.ckOpIndv), p, p)
            }
            _ => indiv::check_partial(Some(traits), Some(&bf.ckSelfIndv)) && indiv::check_partial(c.opponent, Some(&bf.ckOpIndv)),
        }
    }

    /// `shouldActivateBuff`
    pub fn buff_active(&mut self, b: Bid, traits: &[i64], c: BuffCheck) -> bool {
        self.buff_active_no_roll(b, traits, c) && self.probability_check(b, c.opponent)
    }

    pub fn probability_check(&mut self, b: Bid, opponent: Option<&[i64]>) -> bool {
        let Some(rate) = self.buffs[b].vals.UseRate else { return true };
        let owner = self.buffs[b].ownerUniqueId.and_then(|u| self.servant_data(u, false));
        let rate = match owner {
            Some(o) => self.apply_change_buff_use_rate(o, b, opponent),
            None => rate,
        };
        self.can_activate(rate)
    }

    fn check_buff_vals(&self, b: Bid, traits: &[i64], c: &BuffCheck) -> bool {
        let x = &self.buffs[b];
        let v = x.vals;
        if let Some(t) = &v.HpReduceToRegainIndiv {
            if !indiv::check_partial(Some(traits), Some(t)) {
                return false;
            }
        }
        if !check_target_func(v, c.received) {
            return false;
        }
        if let Some(t) = v.SameIndivBuffActorOnField {
            if c.no_battle || !self.nonnull_actors().into_iter().any(|s| self.buff_traits(s, false, false, false).contains(&t)) {
                return false;
            }
        }
        if v.ApplyBuffIndividuality.is_some() && !indiv::check_multi(Some(traits), v.ApplyBuffIndividuality.as_deref()) {
            return false;
        }
        if v.isExecOnce && x.param != 0 && c.triggeredSkillIds.is_some_and(|l| l.contains(&x.param)) {
            return false;
        }
        if let Some(f) = v.FunctionTriggerActorTargetFlag {
            let (Some(actor), Some(req)) = (c.actorTargetFlag, flags(f).next()) else { return false };
            if !flags(actor).any(|x| x == req) {
                return false;
            }
        }
        true
    }

    fn check_buff_script(&self, b: Bid, traits: &[i64], c: &BuffCheck) -> bool {
        let bf = self.buffs[b].buff;
        let s = &bf.script;
        if !s.has_source {
            return true;
        }
        let mut ok = true;
        if let Some(t) = &s.UpBuffRateBuffIndiv {
            ok &= indiv::check_partial(Some(traits), Some(t));
        }
        if s.useFirstTimeInTurn == Some(1) {
            ok &= !c.no_battle && self.isFirstSkillInTurn;
        }
        if s.fromCommandSpell == Some(1) {
            ok &= c.skillInfoType == Some(SkillInfoType::commandSpell);
        }
        if s.fromMasterEquip == Some(1) {
            ok &= c.skillInfoType == Some(SkillInfoType::masterEquip);
        }
        let (above, below) = (s.ckIndvCountAbove.unwrap_or(0), s.ckIndvCountBelow.unwrap_or(0));
        if let Some(t) = &s.ckSelfCountIndividuality {
            ok &= indiv::check_count(Some(traits), t, above, below);
        }
        if let Some(t) = &s.ckOpCountIndividuality {
            ok &= indiv::check_count(c.opponent, t, above, below);
        }
        if let (Some(conv), Some(target)) = (&s.convert, c.buffToCheck) {
            // Dart breaks out after the first entry of each list.
            ok &= match conv.convertType {
                BuffConvertType::none => false,
                BuffConvertType::buff => conv.targetBuffs.first().is_some_and(|t| t.id == target.id),
                BuffConvertType::individuality => conv.targetIndividualities.first().is_some_and(|t| bf.vals.contains(t)),
            };
        }
        ok
    }

    /// `BuffData.setUsed`
    pub fn set_used(&self, b: Bid, owner: Sid, with_battle: bool) {
        if self.peeking.get() {
            return;
        }
        let x = &self.buffs[b];
        x.isUsed.set(true);
        let v = x.vals;
        if let (Some(t), true) = (v.AddLinkageTargetIndividualty, v.isBehaveAsFamilyBuff) {
            for o in self.svts[owner].buffs.all() {
                let y = &self.buffs[o];
                if y.vals.get_add_individuality().contains(&t) && y.vals.isBehaveAsFamilyBuff {
                    y.isUsed.set(true);
                }
            }
        }
        if let Some(i) = v.IntervalTurn {
            x.intervalTurn.set(i);
        }
        if let (true, Some(t), true) = (v.isSyncUsedSameIndivBuffActorOnField, v.SameIndivBuffActorOnField, with_battle) {
            for s in self.nonnull_actors() {
                if let Some(y) = self.valid_buffs(s).into_iter().find(|y| self.buffs[*y].has_trait(t)) {
                    self.buffs[y].isUsed.set(true);
                    break;
                }
            }
        }
    }

    /// `BuffData.updateActState`
    pub fn update_buff_act_state(&mut self, b: Bid, owner: Sid) {
        let s = &self.buffs[b].buff.script;
        let mut act = self.check_act_state(b, owner, s);
        if let Some(l) = &s.INDIVIDUALITIE_MULTI_OR {
            act &= l.iter().any(|x| self.check_act_state(b, owner, x));
        }
        self.buffs[b].set_state(NO_ACT, !act);
        let x = &self.buffs[b];
        let on_field = match x.activatorUniqueId {
            Some(a) if x.vals.isOnField => self.is_actor_on_field(a),
            _ => true,
        };
        self.buffs[b].set_state(NO_FIELD, !on_field);
    }

    fn check_act_state(&self, b: Bid, owner: Sid, s: &BuffScript) -> bool {
        let mut act = true;
        let over = s.individualityCondTargetType.filter(|t| *t > 0).and_then(BuffConditionTargetType::from_value);
        let include_ignore = s.IncludeIgnoreIndividuality == Some(1);
        let unreleasable = s.ExcludeUnSubStateIndiv == Some(1);
        let check = |matches: &dyn Fn(&[i64]) -> bool| -> bool {
            let field = self.quest_individuality();
            let of = |t: Sid, include: bool| {
                let extra = self.buff_traits(t, false, unreleasable, include);
                let mut traits = self.get_traits(t, &extra);
                traits.extend(&field);
                traits
            };
            match over {
                None => matches(&of(owner, false)),
                Some(o) => {
                    let targets = self.buff_condition_targets(o, owner, s.condGrantorRelativePosition);
                    let n = targets.into_iter().filter(|t| matches(&of(*t, include_ignore))).count();
                    matches_value_condition(n as i64, &s.individualityTargetCount)
                }
            }
        };
        if let Some(t) = &s.INDIVIDUALITIE_OR {
            act &= check(&|x| indiv::check_or(Some(x), Some(t), indiv::is_partial_match, indiv::is_match));
        }
        if let Some(t) = &s.INDIVIDUALITIE_AND {
            act &= check(&|x| indiv::check2(Some(x), Some(t), indiv::is_match, indiv::is_partial_match));
        }
        if let Some(t) = s.INDIVIDUALITIE {
            let (above, below) = (s.INDIVIDUALITIE_COUNT_ABOVE.unwrap_or(0), s.INDIVIDUALITIE_COUNT_BELOW.unwrap_or(0));
            act &= check(&|x| {
                if above <= 0 && below <= 0 {
                    indiv::check_partial(Some(x), Some(&[t]))
                } else {
                    indiv::check_count(Some(x), &[t], above, below)
                }
            });
        }
        let x = &self.buffs[b];
        if let (Some(-1), Some(t)) = (x.vals.OnFieldCount, s.TargetIndiv) {
            let allies = if self.svts[owner].isPlayer { self.nonnull_players() } else { self.nonnull_enemies() };
            act &= !allies.into_iter().any(|a| {
                let extra = self.buff_traits(a, false, unreleasable, include_ignore);
                a != owner && indiv::check_partial(Some(&self.get_traits(a, &extra)), Some(&[t]))
            });
        }
        if s.HP_HIGHER.is_some() || s.HP_LOWER.is_some() {
            let ratio = || to_int(self.svts[owner].hp as f64 / self.max_hp(owner) as f64 * 1000.0);
            if let Some(h) = s.HP_HIGHER {
                act &= ratio() >= h;
            }
            if let Some(l) = s.HP_LOWER {
                act &= ratio() <= l;
            }
        }
        if let Some(conds) = &s.condBuffValue {
            act &= conds.iter().any(|c| {
                let list = c.buffIndividualitie.as_ref();
                let Some(ty) = BuffConditionTargetType::from_value(c.valueCondTargetType.unwrap_or(-1)) else { return false };
                let Some(cond) = &c.condValue else { return false };
                if c.buffType.is_none() && list.is_none_or(|l| l.is_empty()) {
                    return false;
                }
                let mut sum = 0;
                for t in self.buff_condition_targets(ty, owner, s.condGrantorRelativePosition) {
                    for y in self.valid_buffs(t) {
                        if Some(self.buffs[y].buff.ty.value()) != c.buffType {
                            continue;
                        }
                        let traits = self.buffs[y].traits();
                        let l = list.map(|l| &l[..]);
                        let ok = if matches!(c.buffCheckIndvType, Some(1 | 3)) {
                            indiv::check_all(Some(&traits), l)
                        } else {
                            indiv::check_or(Some(&traits), l, indiv::is_partial_match, indiv::is_partial_match)
                        };
                        if ok {
                            sum += self.buff_value(y, owner, None, true);
                        }
                    }
                }
                matches_value_condition(sum, cond)
            });
        }
        if let Some(pos) = s.condGrantorRelativePosition {
            let find = |u: Option<i64>| u.and_then(|u| self.servant_data(u, true));
            act &= match (find(x.activatorUniqueId), find(x.ownerUniqueId)) {
                (Some(a), Some(o)) => {
                    let (a, o) = (&self.svts[a], &self.svts[o]);
                    a.isPlayer == o.isPlayer && o.fieldIndex + pos == a.fieldIndex
                }
                _ => false,
            };
        }
        act && x.intervalTurn.get() <= 0
    }
}

/// `checkTargetFunctionIndividuality`
fn check_target_func(v: &DataVals, funcs: Option<&[&'static BaseFunc]>) -> bool {
    let Some(t) = &v.TargetFunctionIndividuality else { return true };
    funcs.unwrap_or(&[]).iter().any(|f| {
        if !indiv::check_partial(Some(&f.func_individuality()), Some(t)) {
            return false;
        }
        match &v.TargetBuffIndividuality {
            Some(bt) if f.funcType.is_add_state() => indiv::check_partial(f.buff().map(|b| &b.vals[..]), Some(bt)),
            _ => true,
        }
    })
}
