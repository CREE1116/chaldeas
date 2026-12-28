//! Port of the small files of app/battle/functions/ (everything but damage).
use crate::battle::*;
use crate::buff::*;
use crate::card::Card;
use crate::enums::*;
use crate::exec::Exec;
use crate::gamedata::*;
use crate::indiv;
use crate::setup::Support;
use crate::skill::*;
use crate::svt::*;
use crate::vals::DataVals;
use crate::valsrc::is_satisfy_ranges;

const STAR_MAX_FOR_NP: i64 = 50;

fn value(v: &DataVals) -> i64 {
    some(v.Value, "Value")
}

impl Battle {
    /// `Rate`, for functions where the app does not roll.
    pub fn rate_ok(&self, v: &DataVals) -> bool {
        if !self.scripted {
            return self.chance(v.Rate.unwrap_or(1000));
        }
        v.Rate.unwrap_or(1000) >= self.options.threshold
    }
    pub fn unfix_cards(&mut self) {
        for p in self.nonnull_players() {
            self.remove_buffs_of_type(p, BuffType::fixCommandcard);
        }
    }

    // ------------------------------------------------------------ add_state.dart

    #[allow(clippy::too_many_arguments)]
    pub fn add_state(&mut self, buff: &'static Buff, func_id: i64, v: &'static DataVals, act: Option<Sid>, targets: &[Sid], short: bool, e: &Exec) {
        use SkillInfoType::*;
        let info = e.skillInfoType;
        let passive_info = matches!(info, Some(svtEquip | classBoardSkill | svtClassPassive | svtOtherPassive));
        let is_cc = info == Some(commandCode);
        let passive = if v.isProcActive { false } else { v.isProcPassive || (e.skillType == Some(SkillType::passive) && info.is_some()) };
        if buff.ty == BuffType::donotSelectCommandcard {
            for a in self.nonnull_actors() {
                self.remove_buffs_of_type(a, BuffType::donotSelectCommandcard);
            }
        }
        for &t in targets {
            let mut b = BuffData::new(buff, v, self.next_add_order());
            b.activatorUniqueId = act.map(|a| self.svts[a].uniqueId);
            b.ownerUniqueId = Some(self.svts[t].uniqueId);
            b.passive = passive;
            b.skillInfoType = info;
            if short {
                b.logicTurn -= 1;
            }
            let s = &self.svts[t];
            if (s.niceSvt.is_some_and(|n| n.svtBuffTurnExtend) || s.svtId == 1001100)
                && game().strs.extendTurnBuffType.contains(&buff.ty.value())
            {
                b.logicTurn += 1;
            }
            let (extend, shorten) = if s.isPlayer != self.isPlayerTurn {
                (v.isExtendBuffHalfTurnInOpponentTurn, v.isShortenBuffHalfTurnInOpponentTurn)
            } else {
                (v.isExtendBuffHalfTurnInPartyTurn, v.isShortenBuffHalfTurnInPartyTurn)
            };
            b.logicTurn += extend as i64 - shorten as i64;

            use BuffType::*;
            match buff.ty {
                tdTypeChange | tdTypeChangeArts | tdTypeChangeBuster | tdTypeChangeQuick => b.tdTypeChange = self.type_change_td(t, buff.ty),
                upDamageEventPoint => {
                    let p = self.options.pointBuffs.values().find(|p| p.funcIds.is_empty() || p.funcIds.contains(&func_id));
                    let Some(p) = p else { continue };
                    b.param += p.value;
                }
                overwriteBattleclass if v.isTargetEnemyClass => {
                    let class = self.targeted_enemy(Some(t), true).map(|e| self.logical_class_id(e));
                    let Some(c) = class.filter(|c| *c != self.logical_class_id(t) && game().strs.enableOverwriteClassIds.contains(c)) else {
                        continue;
                    };
                    b.param = c;
                }
                _ => {}
            }
            b.shortenMaxCountEachSkill = v.ShortenMaxCountEachSkill.clone();
            if let Some(c) = self.get_buff_convert(t, buff, act) {
                if let Some(conv) = &self.buffs[c].buff.script.convert {
                    let i = match conv.convertType {
                        BuffConvertType::none => None,
                        BuffConvertType::buff => conv.targetBuffs.iter().position(|x| x.id == buff.id),
                        BuffConvertType::individuality => conv.targetIndividualities.iter().position(|x| buff.vals.contains(x)),
                    };
                    if let Some(i) = i {
                        b.buff = at_ref(&conv.convertBuffs, i);
                        self.set_used(c, t, true);
                    }
                }
            }
            let room = v.SameBuffLimitNum.is_none_or(|n| {
                let l = [some(v.SameBuffLimitTargetIndividuality, "SameBuffLimitTargetIndividuality")];
                n > self.buffs_with_traits(t, &l, false, false, false).len() as i64
            });
            if self.is_buff_stackable(t, b.buff.buffGroup) && room && self.should_add_state(v, act, t, &b, is_cc, passive_info) {
                let id = self.new_buff(b);
                let l = &mut self.svts[t].buffs;
                if is_cc { &mut l.commandCode } else if passive { &mut l.passive } else { &mut l.active }.push(id);
                self.update_buff_act_state(id, t);
                self.set_ok(t);
                self.post_add_state(t, id, v);
            }
        }
    }

    fn should_add_state(&mut self, v: &DataVals, act: Option<Sid>, t: Sid, b: &BuffData, is_cc: bool, passive_info: bool) -> bool {
        if v.isForceAddState || is_cc {
            return true;
        }
        let support = act.is_some_and(|a| self.svts[a].is_support());
        if v.x.ApplySupportSvt.is_some_and(|x| (x < 1) == support) {
            return false;
        }
        let rate = v.Rate.unwrap_or(1000);
        let uid = self.svts[t].uniqueId;
        if rate < 0 && !matches!(self.functionResults.last().unwrap().last(), Some(Some(r)) if r.contains(&(uid, true))) {
            return false;
        }
        let traits = b.traits();
        let add = Some(&traits[..]);
        let (mut resist, mut grant) = (0, 0);
        if !passive_info {
            if self.has_buff(t, BuffAction::avoidState, Ask { opponent: act, add, ..Ask::default() }) {
                return false;
            }
            resist = self.get_buff_value(t, BuffAction::resistanceState, Ask { opponent: act, add, ..Ask::default() });
            if let Some(a) = act {
                grant = self.get_buff_value(a, BuffAction::grantState, Ask { opponent: Some(t), add, ..Ask::default() });
            }
        }
        self.can_activate(rate.abs() + grant - resist)
    }

    /// The card types a noble phantasm can be changed to by a buff of this type.
    pub fn td_change_options(&self, s: Sid, ty: BuffType) -> Vec<i64> {
        let Some(script) = self.svts[s].base_td().and_then(|t| t.script) else { return vec![] };
        let n = script.tdTypeChangeIDs.as_ref().map_or(0, |l| l.len() as i64);
        let no = script.excludeTdChangeTypes.as_deref().unwrap_or(&[]);
        let fits = |c: &i64| match ty {
            BuffType::tdTypeChangeArts => *c == 1,
            BuffType::tdTypeChangeBuster => *c == 2,
            BuffType::tdTypeChangeQuick => *c == 3,
            BuffType::tdTypeChange => !no.contains(c),
            _ => false,
        };
        (1..=n.min(3)).filter(fits).collect()
    }

    /// `getTypeChangeTd`
    fn type_change_td(&mut self, s: Sid, ty: BuffType) -> Option<&'static Td> {
        let base = self.svts[s].base_td()?;
        let script = base.script?;
        let ids = script.tdTypeChangeIDs.as_ref()?;
        let mut valid: Vec<i64> = [1, 2, 3].into_iter().filter(|c| *c <= ids.len() as i64).collect();
        if valid.is_empty() {
            return None;
        }
        let i = match ty {
            _ if !self.scripted => {
                let l = self.td_change_options(s, ty);
                // The player chooses; an enemy's choice is random.
                let c = if self.svts[s].isPlayer && l.len() > 1 { self.delegate.td_type_change() } else { None };
                c.or_else(|| nth(&l, self.dice.roll(l.len() as i64)))?
            }
            BuffType::tdTypeChangeArts => 1,
            BuffType::tdTypeChangeBuster => 2,
            BuffType::tdTypeChangeQuick => 3,
            _ => {
                if let Some(x) = &script.excludeTdChangeTypes {
                    valid.retain(|c| !x.contains(c));
                }
                self.delegate.td_type_change()?
            }
        };
        if !valid.contains(&i) {
            return None;
        }
        let id = nth(ids, i - 1)?;
        let v = &self.svts[s];
        let known: Vec<&'static Td> = match (&v.player, v.niceSvt) {
            (Some(p), _) if v.isPlayer => p.svt.noblePhantasms.clone(),
            (_, Some(n)) => n.noblePhantasms.clone(),
            _ => v.enemy().np.into_iter().collect(),
        };
        known.into_iter().rev().find(|t| t.id == id).or_else(|| load_td(id))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_state_by_master_skill(&mut self, f: &Func, v: &'static DataVals, act: Option<Sid>, targets: &[Sid], short: bool, e: &Exec) {
        let want = v.TypeIndividualityEachFunc.as_deref().unwrap_or(&[]);
        let n = self.masterSkills.iter().filter(|k| {
            let mine = k.skill().and_then(|s| s.individuality.as_deref()).unwrap_or(&[]);
            k.chargeTurn <= 0 && (want.is_empty() || indiv::check_multi_allow_empty(Some(mine), Some(want)))
        });
        let n = n.count() as i64;
        let n = v.ParamAddMaxCount.map_or(n, |m| n.min(m));
        let Some(buff) = f.buff().filter(|_| n > 0) else {
            targets.iter().for_each(|t| self.set_func_result(self.svts[*t].uniqueId, false));
            return;
        };
        for _ in 0..n {
            // `withFunction` keeps the results of each round to itself.
            self.curFuncResults.push(vec![]);
            self.add_state(buff, f.funcId, v, act, targets, short, e);
            self.curFuncResults.pop();
        }
    }

    pub fn add_field_buff(&mut self, buff: &'static Buff, v: &'static DataVals, act: Option<Sid>, targets: &[Sid], short: bool) {
        if !self.rate_ok(v) {
            return;
        }
        let mut b = BuffData::new(buff, v, self.next_add_order());
        b.activatorUniqueId = act.map(|a| self.svts[a].uniqueId);
        b.logicTurn -= short as i64;
        let id = self.new_buff(b);
        self.fieldBuffs.push(id);
        targets.iter().for_each(|t| self.set_ok(*t));
    }

    // ------------------------------------------------------------ sub_state.dart, sub_field_buff.dart

    pub fn sub_state(&mut self, traits: &[i64], v: &'static DataVals, act: Option<Sid>, targets: &[Sid]) {
        for &t in targets {
            let l = self.svts[t].buffs.active.clone();
            let (keep, removed, n) = self.remove_buffs(l, traits, v, Some((t, act)));
            self.svts[t].buffs.active = keep;
            self.post_sub_state(t, &removed);
            if n > 0 {
                self.set_ok(t);
            }
        }
    }

    pub fn sub_field_buff(&mut self, traits: &[i64], v: &'static DataVals, targets: &[Sid]) {
        let (keep, removed, n) = self.remove_buffs(self.fieldBuffs.clone(), traits, v, None);
        self.fieldBuffs = keep;
        for s in self.nonnull_all_actors() {
            self.post_sub_state(s, &removed);
        }
        if n > 0 {
            targets.iter().for_each(|t| self.set_ok(*t));
        }
    }

    /// The loop both share; `on` is (target, activator), or nothing for field buffs.
    fn remove_buffs(&mut self, mut l: Vec<Bid>, traits: &[i64], v: &'static DataVals, on: Option<(Sid, Option<Sid>)>) -> (Vec<Bid>, Vec<Bid>, i64) {
        let from_start = v.Value.is_some_and(|x| x > 0);
        let limit = v.Value.zip(v.Value2).map(|(a, b)| a.max(b));
        let mut n = 0;
        let (mut family, mut removed) = (vec![], vec![]);
        if from_start {
            l.reverse();
        }
        for i in (0..l.len()).rev() {
            let b = l[i];
            let sub = on.and_then(|(t, _)| self.get_buff(t, BuffAction::substituteAddState, Ask::default(), true)).map(|s| self.buffs[s].vals);
            let custom = |me: &mut Battle, id: i64, lv: Option<i64>| {
                let (t, act) = on.unwrap();
                me.execute_custom_skill(id, Some(t), act, lv);
            };
            if self.buffs[b].check_field() && self.should_sub_state(b, traits, v, on, sub) {
                if let Some((id, s)) = sub.and_then(|s| Some((s.SubstituteSkillId?, s))) {
                    custom(self, id, s.SubstituteSkillLv);
                } else {
                    removed.push(l.remove(i));
                    n += 1;
                    let x = self.buffs[b].vals;
                    if let (Some(t), true) = (x.AddLinkageTargetIndividualty, x.isBehaveAsFamilyBuff) {
                        family.push(t);
                    }
                }
            } else if let Some((id, s)) = sub.and_then(|s| Some((s.ResistSkillId?, s))) {
                custom(self, id, s.ResistSkillLv);
            }
            if limit == Some(n) {
                break;
            }
        }
        l.retain(|b| {
            let x = self.buffs[*b].vals;
            let gone = x.isBehaveAsFamilyBuff && x.get_add_individuality().iter().any(|i| family.contains(i));
            if gone {
                removed.push(*b);
            }
            !gone
        });
        if from_start {
            l.reverse();
        }
        (l, removed, n)
    }

    fn should_sub_state(&mut self, b: Bid, traits: &[i64], v: &DataVals, on: Option<(Sid, Option<Sid>)>, sub: Option<&DataVals>) -> bool {
        let x = self.buffs[b].vals;
        if !indiv::check_partial(Some(&self.buffs[b].traits()), Some(traits))
            || x.isIgnoreIndividuality
            || x.isUnSubStateWhileLinkedToOthers
            || (x.isUnSubState && !v.isForceSubState)
        {
            return false;
        }
        if v.isForceSubState {
            return true;
        }
        let mut rate = v.Rate.unwrap_or(1000);
        if let Some((t, act)) = on {
            let add = Some(traits);
            let resist = self.get_buff_value(t, BuffAction::toleranceSubstate, Ask { opponent: act, add, ..Ask::default() });
            let grant = act.map_or(0, |a| self.get_buff_value(a, BuffAction::grantSubstate, Ask { opponent: Some(t), add, ..Ask::default() }));
            let s = |f: fn(&DataVals) -> Option<i64>| sub.and_then(f).unwrap_or(0);
            rate += grant - s(|v| v.SubstituteRate) - resist - s(|v| v.SubstituteResist);
        }
        self.can_activate(rate)
    }

    // ------------------------------------------------------------ functions that take from others

    /// `getDependFunc` and `DependFuncVals`
    fn depend(&self, v: &DataVals) -> (&'static BaseFunc, &'static DataVals) {
        let f = v.DependFuncId.and_then(|id| game().func(id).or(v.x.DependFunc));
        let Some(f) = f else { throw(format!("DependFunctionId={:?} not found", v.DependFuncId)) };
        (f, some(v.x.DependFuncVals, "DependFuncVals"))
    }
    fn depend_targets(&mut self, f: &BaseFunc, me: Sid) -> Vec<Sid> {
        self.acquire_function_target(f.funcTargetType, Some(me), Some(me), self.targeted_enemy(None, true), true)
    }
    fn run_depend(&mut self, f: &'static BaseFunc, v: &'static DataVals, me: Sid, e: &Exec) {
        let f = Func { base: f, svals: [Some(vec![v]), None, None, None, None] };
        self.execute_functions(&[f], 1, Exec { activator: Some(me), targetedAlly: e.targetedAlly, targetedEnemy: e.targetedEnemy, ..Exec::default() });
    }

    pub fn move_state(&mut self, v: &DataVals, me: Sid, e: &Exec) {
        if !self.rate_ok(v) {
            return;
        }
        let (f, fv) = self.depend(v);
        use FuncType::*;
        let not_traits = f.funcType.is_add_state()
            || matches!(f.funcType, addBattleValue | setBattleValue | addBattleMissionValue | setBattleMissionValue | setBattleMissionValueAsMax);
        let traits: &[i64] = if not_traits { &[] } else { &f.vals };
        for t in self.depend_targets(f, me) {
            for b in self.buffs_with_traits(t, traits, false, false, false) {
                let id = self.new_buff(self.buffs[b].clone());
                self.svts[me].buffs.active.push(id);
            }
        }
        self.set_ok(me);
        self.run_depend(f, fv, me, e);
    }

    pub fn gain_np_from_targets(&mut self, v: &DataVals, me: Sid, e: &Exec) {
        if !self.rate_ok(v) {
            return;
        }
        let (f, fv) = self.depend(v);
        let check = value(fv);
        let player = self.svts[me].isPlayer;
        let mut gain = 0;
        for t in self.depend_targets(f, me) {
            let t = &self.svts[t];
            let np = if t.isPlayer { t.np } else { t.npLineCount };
            if np >= check {
                gain += if player { fv.Value2.unwrap_or(check) } else { 1 };
            } else if player && t.isPlayer {
                gain += np;
            }
        }
        if player {
            self.svts[me].change_np(gain);
        } else {
            self.svts[me].change_np_line(gain);
        }
        self.set_ok(me);
        self.run_depend(f, fv, me, e);
    }

    pub fn gain_hp_from_targets(&mut self, v: &DataVals, me: Sid, e: &Exec) {
        if !self.rate_ok(v) {
            return;
        }
        let (f, fv) = self.depend(v);
        let check = value(fv);
        let before = self.svts[me].hp;
        let gain = self.depend_targets(f, me).into_iter().map(|t| (self.svts[t].hp - 1).min(check)).sum();
        self.heal(me, gain);
        self.proc_accumulation(me, before);
        self.set_ok(me);
        self.run_depend(f, fv, me, e);
    }

    // ------------------------------------------------------------ gain_np.dart

    fn change_np_each(&mut self, v: &DataVals, targets: &[Sid], f: impl Fn(&Battle, Sid, i64) -> Option<i64>) {
        if !self.rate_ok(v) {
            return;
        }
        for &t in targets {
            if let Some(d) = f(self, t, value(v)) {
                self.svts[t].change_np(d);
                self.set_ok(t);
            }
        }
    }
    pub fn gain_np(&mut self, v: &DataVals, targets: &[Sid], neg: bool) {
        self.change_np_each(v, targets, |_, _, x| Some(if neg { -x } else { x }));
    }
    pub fn gain_multiply_np(&mut self, v: &DataVals, targets: &[Sid], neg: bool) {
        self.change_np_each(v, targets, |b, t, x| Some(to_int(b.svts[t].np as f64 * to_mod(if neg { -x } else { x }))));
    }
    pub fn gain_np_from_consumed(&mut self, v: &DataVals, consumed: i64, targets: &[Sid]) {
        if consumed > 0 {
            self.change_np_each(v, targets, |_, _, x| Some(to_int(consumed as f64 * to_mod(x))));
        }
    }
    pub fn gain_np_star_sum(&mut self, v: &DataVals, targets: &[Sid]) {
        self.change_np_each(v, targets, |b, _, x| Some(x * (b.criticalStars.floor() as i64).min(v.Value2.unwrap_or(STAR_MAX_FOR_NP))));
    }
    pub fn gain_np_individual(&mut self, v: &DataVals, targets: &[Sid], traits: &[i64]) {
        self.change_np_each(v, targets, |b, t, x| {
            let n: i64 = b
                .count_targets(t, v.Value2.unwrap_or(0))
                .into_iter()
                .map(|c| {
                    b.buffs_with_traits(c, traits, !v.isGainNpTargetPassiveIndividuality, false, false).len() as i64 + b.count_trait(c, traits)
                })
                .sum();
            (n > 0).then_some(x * n)
        });
    }
    pub fn gain_np_buff_individual(&mut self, v: &DataVals, targets: &[Sid], traits: &[i64]) {
        self.change_np_each(v, targets, |b, t, x| {
            let n = b.buffs_with_traits(t, traits, !v.isGainNpTargetPassiveIndividuality, false, false).len() as i64;
            (n > 0).then_some(x * n)
        });
    }
    pub fn gain_np_target_sum(&mut self, v: &DataVals, targets: &[Sid], traits: &[i64]) {
        self.change_np_each(v, targets, |b, t, x| {
            let l = b.count_targets(t, v.Value2.unwrap_or(0)).into_iter().filter(|c| {
                let extra = b.buff_traits(*c, !v.isGainNpTargetPassiveIndividuality, false, false);
                indiv::check_partial(Some(&b.get_traits(*c, &extra)), Some(traits))
            });
            let n = l.count() as i64;
            (n > 0).then_some(x * n)
        });
    }
    fn count_targets(&self, t: Sid, ty: i64) -> Vec<Sid> {
        let side = self.svts[t].isPlayer;
        let all = || {
            let mut l = self.nonnull_side(side);
            l.extend(self.nonnull_side(!side));
            l
        };
        match ty {
            0 => vec![t],
            1 => self.nonnull_side(side),
            2 => self.nonnull_side(!side),
            3 => all(),
            4 => all().into_iter().filter(|x| *x != t).collect(),
            _ => vec![],
        }
    }

    // ------------------------------------------------------------ stars, NP gauge, skill turns

    pub fn gain_star(&mut self, v: &DataVals, act: Option<Sid>, targets: Option<&[Sid]>, neg: bool) {
        if !self.rate_ok(v) {
            return;
        }
        let n = targets.map_or(0, |t| t.len());
        for _ in 0..if act.is_none() && n == 0 { 1 } else { n } {
            self.change_star(if neg { -value(v) } else { value(v) } as f64);
        }
        targets.unwrap_or(&[]).iter().for_each(|t| self.set_ok(*t));
    }

    /// `hastenNpturn` and, with `consumed`, `hastenNpturnFromConsumed`
    pub fn hasten_npturn(&mut self, v: &DataVals, act: Option<Sid>, targets: &[Sid], neg: bool, consumed: Option<i64>) {
        for &t in targets {
            if self.svts[t].isPlayer {
                continue;
            }
            if neg {
                let resist = self.get_buff_value(t, BuffAction::resistanceDelayNpturn, Ask { opponent: act, ..Ask::default() });
                if !self.can_activate(v.Rate.unwrap_or(1000) - resist) {
                    continue;
                }
            }
            let x = if consumed == Some(0) || consumed.is_some_and(|c| c < 0) {
                continue;
            } else if let Some(c) = consumed {
                to_int(c as f64 * to_mod(value(v)))
            } else {
                value(v)
            };
            self.svts[t].change_np_line(if neg { -x } else { x });
            self.set_ok(t);
        }
    }

    pub fn change_skill_turn(&mut self, v: &DataVals, targets: &[Sid], shorten: bool) {
        if !self.rate_ok(v) {
            return;
        }
        let n = v.Value.unwrap_or(0);
        for &t in targets {
            for (i, k) in self.svts[t].skills.iter_mut().enumerate() {
                if !other_skill(v, i) {
                    if shorten { k.shorten(n) } else { k.extend(n) }
                }
            }
            self.set_ok(t);
        }
    }
    pub fn change_master_skill_turn(&mut self, v: &DataVals, shorten: bool) {
        if !self.rate_ok(v) {
            return;
        }
        let n = v.Value.unwrap_or(0);
        let mut done = 0;
        for (i, k) in self.masterSkills.iter_mut().enumerate() {
            if other_skill(v, i) || (v.isOnlyAvailableSkill && k.chargeTurn > 0) {
                continue;
            }
            if v.UserEquipSkillMaxTargetNum.is_some_and(|m| done >= m) {
                break;
            }
            if shorten { k.shorten(n) } else { k.extend(n) }
            done += 1;
        }
        self.set_func_result(-8888, true);
    }

    // ------------------------------------------------------------ HP

    pub fn func_gain_hp(&mut self, v: &DataVals, act: Option<Sid>, targets: &[Sid], ty: FuncType) {
        if !self.rate_ok(v) {
            return;
        }
        for &t in targets {
            let before = self.svts[t].hp;
            if before <= 0 {
                continue;
            }
            let base = if ty == FuncType::gainHpPer { self.max_hp(t) as f64 * to_mod(value(v)) } else { value(v) as f64 };
            let grant = act.map_or(1000, |a| self.get_buff_value(a, BuffAction::giveGainHp, Ask { opponent: Some(t), ..Ask::default() }));
            let receive = self.get_buff_value(t, BuffAction::gainHp, Ask::default());
            self.heal(t, to_int(base * to_mod(receive) * to_mod(grant)));
            self.proc_accumulation(t, before);
            self.set_ok(t);
        }
    }
    pub fn func_loss_hp(&mut self, v: &DataVals, act: Option<Sid>, targets: &[Sid], ty: FuncType) {
        use FuncType::*;
        if !self.rate_ok(v) {
            return;
        }
        let lethal = matches!(ty, lossHp | lossHpPer) && (!self.is_battle_win() || v.isEvenIfWinDie);
        let percent = matches!(ty, lossHpPer | lossHpPerSafe);
        self.lose_hp_each(v, act, targets, lethal, percent);
    }
    pub fn damage_value(&mut self, v: &DataVals, act: Option<Sid>, targets: &[Sid], ty: FuncType) {
        if self.rate_ok(v) {
            // The "safe" one is lethal in Chaldea.
            self.lose_hp_each(v, act, targets, ty == FuncType::damageValueSafe, false);
        }
    }
    fn lose_hp_each(&mut self, v: &DataVals, act: Option<Sid>, targets: &[Sid], lethal: bool, percent: bool) {
        let from = act.map_or(-1, |a| self.svts[a].uniqueId);
        for &t in targets {
            let before = self.svts[t].hp;
            if before <= 0 {
                continue;
            }
            let mut loss = if percent { to_int(self.max_hp(t) as f64 * to_mod(value(v))) } else { value(v) };
            if let Some(high) = v.Value2 {
                if percent {
                    self.max_hp(t);
                }
                let high = if percent { to_int(self.max_hp(t) as f64 * to_mod(high)) } else { high };
                loss = self.adjusted_damage(loss, high);
            }
            self.svts[t].loss_hp(loss, lethal);
            self.svts[t].actionHistory.push(Hit { from });
            self.proc_accumulation(t, before);
            self.set_ok(t);
        }
    }
    /// `DamageValueAdjustor.show`: the app takes the lowest value unless a choice was given.
    fn adjusted_damage(&mut self, min: i64, max: i64) -> i64 {
        if !self.scripted {
            return min + self.dice.roll(max - min + 1);
        }
        if self.options.tailoredExecution { self.delegate.damage_random(min) } else { min }
    }

    pub fn damage_np_counter(&mut self, v: &DataVals, act: Option<Sid>, targets: &[Sid]) {
        let Some(a) = act else { return };
        if !self.rate_ok(v) {
            return;
        }
        let damage = to_int(self.svts[a].accumulationDamage as f64 * to_mod(v.Value.unwrap_or(0)));
        for &t in targets {
            let before = self.svts[t].hp;
            self.svts[t].hp -= damage;
            if t != a {
                self.proc_accumulation(t, before);
            }
            let from = self.svts[a].uniqueId;
            self.svts[t].actionHistory.push(Hit { from });
            self.set_ok(t);
        }
    }

    // ------------------------------------------------------------ instant_death.dart

    pub fn instant_death(&mut self, f: &'static BaseFunc, v: &DataVals, act: Option<Sid>, targets: &[Sid], card: Option<&Card>) {
        for &t in targets {
            let before = self.svts[t].hp;
            let force = f.funcType == FuncType::forceInstantDeath || (act == Some(t) && v.isForceSelfInstantDeath);
            let sub = self.get_buff(t, BuffAction::substituteInstantDeath, Ask::default(), true).map(|b| self.buffs[b].vals);
            if self.should_instant_death(v, act, t, force, card, sub) {
                if let Some((id, s)) = sub.and_then(|s| Some((s.SubstituteSkillId?, s))) {
                    self.execute_custom_skill(id, Some(t), act, s.SubstituteSkillLv);
                } else {
                    self.svts[t].hp = 0;
                    if !force && act != Some(t) {
                        self.proc_accumulation(t, before);
                    }
                }
                let from = act.map_or(-1, |a| self.svts[a].uniqueId);
                let s = &mut self.svts[t];
                s.lastHitBy = act;
                s.lastHitByFunc = Some(f);
                s.actionHistory.push(Hit { from });
                self.set_ok(t);
            } else if let Some((id, s)) = sub.and_then(|s| Some((s.ResistSkillId?, s))) {
                self.execute_custom_skill(id, Some(t), act, s.ResistSkillLv);
            }
        }
    }
    fn should_instant_death(&mut self, v: &DataVals, act: Option<Sid>, t: Sid, force: bool, card: Option<&Card>, sub: Option<&DataVals>) -> bool {
        if force {
            return true;
        }
        let by = || Ask { opponent: act, ..Ask::default() };
        if self.has_buff(t, BuffAction::avoidInstantdeath, by()) {
            return false;
        }
        let resist = self.get_buff_value(t, BuffAction::resistInstantdeath, by());
        let nonresist = self.get_buff_value(t, BuffAction::nonresistInstantdeath, by());
        let grant = act.map_or(0, |a| self.get_buff_value(a, BuffAction::grantInstantdeath, Ask { opponent: Some(t), card, ..Ask::default() }));
        let death = sub.and_then(|s| s.SubstituteRate).unwrap_or(if v.isIgnoreDeathRate { 1000 } else { self.svts[t].death_rate() });
        let buff = grant - (resist - nonresist) - sub.and_then(|s| s.SubstituteResist).unwrap_or(0);
        self.can_activate(to_int(v.Rate.unwrap_or(1000) as f64 * to_mod(death) * to_mod(1000 + buff)))
    }

    // ------------------------------------------------------------ buff turns, break gauges

    pub fn change_buff_value(&mut self, ty: FuncType, v: &DataVals, targets: &[Sid]) {
        use FuncType::*;
        if !self.rate_ok(v) {
            return;
        }
        let turn = matches!(ty, shortenBuffturn | extendBuffturn);
        let mut d = v.Value.unwrap_or(0);
        if matches!(ty, shortenBuffturn | shortenBuffcount) {
            d = -d;
        }
        if turn {
            d *= 2;
        }
        let min = if v.isAllowRemoveBuff { 0 } else { 1 };
        let traits = v.TargetList.as_deref().unwrap_or(&[]);
        for &t in targets {
            let mut changed = false;
            let l = if traits.is_empty() { vec![] } else { self.buffs_with_traits(t, traits, false, v.isIgnoreIndivUnreleaseable, false) };
            for b in l {
                let x = &mut self.buffs[b];
                let n = if turn { &mut x.logicTurn } else { &mut x.count };
                if *n > 0 {
                    *n = (*n + d).max(min);
                    changed = true;
                }
            }
            self.set_func_result(self.svts[t].uniqueId, changed);
        }
    }

    /// Functions of enemy skills that the app leaves out.
    pub fn ai_function(&mut self, f: &Func, v: &DataVals, act: Option<Sid>, targets: &[Sid]) {
        use FuncType::*;
        if !self.rate_ok(v) {
            return;
        }
        match f.funcType {
            withdraw => {
                for &t in targets {
                    let side = self.svts[t].isPlayer;
                    if let Some(x) = self.lists_mut(side).0.iter_mut().find(|x| **x == Some(t)) {
                        *x = None;
                        self.svts[t].fieldIndex = -1;
                    }
                }
                self.update_targeted_index();
            }
            lossCommandSpell => self.commandSpells = (self.commandSpells - v.Value.unwrap_or(0)).max(0),
            forceAllBuffNoact => targets.iter().for_each(|t| self.svts[*t].noBuffs = true),
            ptShuffle => {
                let places = |l: &[Option<Sid>]| (0..l.len()).filter(|i| l[*i].is_some_and(|s| self.can_order_change(s))).collect::<Vec<_>>();
                let (on, off) = (places(&self.onFieldAllies), places(&self.backupAllies));
                if !on.is_empty() && !off.is_empty() {
                    self.unfix_cards();
                    let pick = |l: &[usize]| l[self.dice.roll(l.len() as i64) as usize] as i64;
                    let (f, b) = (pick(&on), pick(&off));
                    self.swap_members(f, b);
                }
            }
            // The data names no amount of HP that makes sense: a full bar.
            resurrection => {
                let me = act.filter(|a| self.svts[*a].hp <= 0);
                if let Some(t) = me.or(self.dead.last().map(|d| d.0)) {
                    self.revive(t, i64::MAX);
                }
            }
            revival => {
                let mut l: Vec<Sid> = self.dead.iter().map(|d| d.0).filter(|t| self.svts[*t].hp <= 0).collect();
                if f.funcTargetType != FuncTargetType::ptAll && !l.is_empty() {
                    l = vec![l[self.dice.roll(l.len() as i64) as usize]];
                }
                l.into_iter().for_each(|t| self.revive(t, v.Value.unwrap_or(0).max(1)));
            }
            lastUsePlayerSkillCopy => {
                // shortcut: `CopyTarget*` of the only skill that has this, 94081500; read them from the data when there is another
                const BUFFS: [i64; 9] = [9, 11, 13, 15, 18, 110, 112, 116, 136];
                let Some((k, lv)) = self.lastSkill else { return };
                let copied = |f: &&Func| {
                    let to = f.funcTargetType.name();
                    matches!(f.funcType, addState | addStateShort)
                        && (to == "self" || to.starts_with("pt"))
                        && f.buff().is_some_and(|b| BUFFS.contains(&b.ty.value()))
                };
                let l: Vec<Func> = k.functions.iter().filter(copied).cloned().collect();
                self.execute_functions(&l, lv, Exec { activator: act, targetedAlly: act, ..Exec::default() });
            }
            _ => {}
        }
    }

    /// Bring an enemy back: one about to die, or a dead one whose place is still free.
    fn revive(&mut self, t: Sid, hp: i64) {
        if self.svts[t].hp > 0 {
            return;
        }
        if self.svts[t].fieldIndex < 0 {
            let place = self.dead.iter().find(|d| d.0 == t).map(|d| d.1);
            let Some(i) = place.filter(|i| self.onFieldEnemies.get(*i).is_some_and(|e| e.is_none())) else { return };
            self.onFieldEnemies[i] = Some(t);
            self.svts[t].fieldIndex = i as i64;
            self.dead.retain(|d| d.0 != t);
        }
        self.svts[t].hp = self.max_hp(t).min(hp);
        self.svts[t].reset_last_hits();
    }

    pub fn break_gauge(&mut self, ty: FuncType, v: &DataVals, targets: &[Sid]) {
        let mut d = v.Value.unwrap_or(0);
        if ty == FuncType::breakGaugeDown {
            d = -d;
        }
        for &t in targets {
            if d != 0 {
                let s = &mut self.svts[t];
                let last = s.shiftNpcIds.len() as i64 - 1;
                s.shiftDeckIndex = clamp(s.shiftDeckIndex - d, -1, last);
                if v.isChangeMaxBreakGauge {
                    s.shiftLowLimit = clamp(s.shiftLowLimit - d, 0, last);
                }
                s.shiftLowLimit = s.shiftLowLimit.min(s.shiftDeckIndex + 1);
                s.shiftDeckIndex -= 1;
                self.shift(t);
            }
            self.set_ok(t);
        }
    }

    // ------------------------------------------------------------ who is on the field

    pub fn transform_servant(&mut self, v: &DataVals, targets: &[Sid]) {
        if !self.rate_ok(v) {
            return;
        }
        let id = value(v);
        for &t in targets {
            if self.svts[t].isPlayer && id != 0 {
                let Some(n) = game().servant(id) else { throw(format!("servant {id} is not in the game data")) };
                self.transform_ally(t, n, v);
            } else if let Some(e) = self.enemy_deck(DeckType::transform).find(|e| e.svt.id == id) {
                self.transform_enemy(t, e);
            }
            self.set_ok(t);
        }
    }

    pub fn func_skill_shift(&mut self, v: &DataVals, targets: &[Sid]) {
        for &t in targets {
            if self.svts[t].isPlayer {
                continue;
            }
            if let Some(e) = self.deck_enemy(DeckType::shift, v.ShiftNpcId.unwrap_or(0)) {
                self.skill_shift(t, e);
                self.init_actor_skills(&[t]);
                self.set_ok(t);
            }
        }
    }

    pub fn func_change_servant(&mut self, v: &DataVals, act: Option<Sid>) {
        let Some(a) = act.filter(|a| !self.svts[*a].isPlayer) else { return };
        if value(v) == 0 {
            return;
        }
        let s = &self.svts[a];
        let Some(npc) = nth(&s.changeNpcIds, s.shiftDeckIndex + 1) else { return };
        let Some(e) = self.deck_enemy(DeckType::shift, npc) else { return };
        if let Some(l) = e.shift.as_ref().filter(|l| !l.is_empty()) {
            self.svts[a].shiftNpcIds = l.clone();
        }
        self.change_servant(a, e);
    }

    pub fn call_servant(&mut self, v: &DataVals, act: Option<Sid>) {
        if !self.rate_ok(v) || act.is_some_and(|a| self.svts[a].isPlayer) {
            return;
        }
        let i = value(v);
        let own = act.and_then(|a| self.svts[a].enemy().call.as_ref()).and_then(|l| nth(l, i));
        let Some(npc) = own.or_else(|| self.stage.and_then(|s| nth(&s.call, i))) else { return };
        let Some(e) = self.deck_enemy(DeckType::call, npc) else { return };
        for i in 0..self.enemyOnFieldCount as usize {
            if at_ref(&self.onFieldEnemies, i).is_none() && at_ref(&self.enemyValidAppear, i) {
                let s = self.new_enemy(e);
                self.onFieldEnemies[i] = Some(s);
                self.init_script(s);
                self.init_actor_skills(&[s]);
                self.enter_field(s);
                break;
            }
        }
    }

    pub fn move_to_last(&mut self, v: &DataVals, targets: &[Sid]) {
        if !self.rate_ok(v) {
            return;
        }
        for &t in targets {
            let side = self.svts[t].isPlayer;
            if self.nonnull_side(side).len() == 1 || !self.can_attack(t) {
                continue;
            }
            self.unfix_cards();
            let (field, backup) = self.lists_mut(side);
            if let Some(i) = field.iter().position(|x| *x == Some(t)) {
                field[i] = None;
            } else if let Some(i) = backup.iter().position(|x| *x == Some(t)) {
                backup[i] = None;
            }
            backup.push(Some(t));
            self.set_ok(t);
        }
    }

    pub fn replace_member(&mut self, v: &DataVals) {
        if !self.rate_ok(v) {
            return;
        }
        let can = |l: Vec<Sid>| l.into_iter().filter(|s| self.can_order_change(*s)).count() > 0;
        if !can(self.nonnull_players()) || !can(self.nonnull_backup(true)) {
            return;
        }
        self.unfix_cards();
        let Some((f, b)) = self.delegate.replace_member() else {
            if self.scripted {
                return;
            }
            throw("choose who changes places: replaceMemberIndexes")
        };
        self.swap_members(f, b);
    }

    fn swap_members(&mut self, f: i64, b: i64) {
        let get = |l: &Vec<Option<Sid>>, i: i64| nth(l, i).flatten();
        let (Some(out), Some(come)) = (get(&self.onFieldAllies, f), get(&self.backupAllies, b)) else { return };
        self.onFieldAllies[f as usize] = Some(come);
        self.backupAllies[b as usize] = Some(out);
        self.set_ok(out);
        self.set_ok(come);
        if !self.scripted {
            self.refill_card_deck();
        }
        self.enter_field(come);
    }

    pub fn update_entry_positions(&mut self, v: &DataVals) {
        if !self.rate_ok(v) {
            return;
        }
        for (l, on) in [(&v.OnPositions, true), (&v.OffPositions, false)] {
            for p in l.iter().flatten() {
                if let Some(x) = usize::try_from(p - 1).ok().and_then(|i| self.enemyValidAppear.get_mut(i)) {
                    *x = on;
                }
            }
        }
    }

    // ------------------------------------------------------------ battle_point_calc.dart

    pub fn change_battle_point(&mut self, v: &DataVals, targets: &[Sid], oc: Option<i64>, ignore: Option<&[i64]>, add: bool) {
        let id = v.BattlePointId.unwrap_or(0);
        if !self.rate_ok(v) || id == 0 || self.quest.IgnoreBattlePointUp.contains(&id) || ignore.is_some_and(|l| l.contains(&id)) {
            return;
        }
        for &t in targets {
            let Some(p) = self.battle_point(t, id) else { continue };
            let s = &self.svts[t];
            if (p.flags.iter().any(|f| f == "notTargetOtherPlayer") && s.player.as_ref().is_some_and(|p| p.support == Support::friend))
                || v.FriendShipAbove.unwrap_or(0) > s.bondLv
                || v.StartingPosition.as_ref().is_some_and(|l| !l.contains(&s.startingPosition))
                || v.CheckOverChargeStageRange.as_ref().is_some_and(|r| oc.is_none_or(|o| !is_satisfy_ranges(o, r, false)))
            {
                continue;
            }
            let max = self.battle_point_max(t, id);
            let e = self.svts[t].curBattlePoints.entry(id).or_insert((0, max));
            let d = some(v.BattlePointValue, "BattlePointValue");
            let next = e.0 + if add { d } else { -d };
            *e = match max {
                None => (if add { next } else { next.max(0) }, None),
                Some(m) => (clamp(next, 0, m), max),
            };
            self.set_ok(t);
        }
    }

    /// `getBattlePointDefinition`
    fn battle_point(&self, s: Sid, id: i64) -> Option<&'static BattlePoint> {
        let p = game().battlePoints.get(&id)?;
        let traits = self.traits_of(s, &[], false);
        let mine = |(svt, l): &(i64, Option<Vec<Vec<i64>>>)| {
            *svt == self.svts[s].svtId || l.as_ref().is_some_and(|l| indiv::check_multi(Some(&traits), Some(l)))
        };
        p.svts.iter().any(mine).then_some(p)
    }
    pub fn battle_point_max(&self, s: Sid, id: i64) -> Option<i64> {
        let p = self.battle_point(s, id)?;
        let mut max = p.defaultMax;
        if let Some(l) = p.maxChange.as_ref().filter(|l| !l.is_empty()) {
            let traits = self.traits_of(s, &[], false);
            let first = l.iter().find(|c| c.1.is_some() && indiv::check_partial(Some(&traits), c.0.as_deref()));
            max = first.map_or(max, |c| c.1);
        }
        for b in self.per_action(self.valid_iter(s, Order::PassiveFirst), BuffAction::maxBattlePoint) {
            if self.buffs[b].vals.BattlePointId.is_none_or(|i| i == id) {
                max = Some(max.unwrap_or(0) + self.buffs[b].param);
            }
        }
        match (max, p.maxLimit) {
            (Some(m), Some(l)) if l != 0 => Some(m.min(l)),
            _ => max,
        }
    }
    /// `determineBattlePointPhase`
    pub fn battle_point_phase(&self, s: Sid, id: i64) -> i64 {
        let Some(&(cur, max)) = self.svts[s].curBattlePoints.get(&id) else { return 0 };
        let Some(p) = self.battle_point(s, id) else { return 0 };
        let v = if p.flags.iter().any(|f| f == "battlePointCheckAsPercentage") {
            match max.unwrap_or(0) {
                0 => 0,
                m => cur * 1000 / m,
            }
        } else {
            cur
        };
        p.phases.iter().filter(|x| x.1 <= v).map(|x| x.0).fold(0, i64::max)
    }
    pub fn battle_point_max_phase(&self, s: Sid, id: i64) -> i64 {
        self.battle_point(s, id).map_or(0, |p| p.phases.iter().map(|x| x.0).fold(0, i64::max))
    }
    pub fn battle_point_rate(&self, s: Sid, id: i64) -> i64 {
        match self.battle_point_max(s, id) {
            Some(m) if m > 0 => clamp(self.svts[s].curBattlePoints.get(&id).map_or(0, |p| p.0) * 1000 / m, 0, 1000),
            _ => 0,
        }
    }
}

/// `_ignoreSkill`
fn other_skill(v: &DataVals, i: usize) -> bool {
    let want = v.Value2.unwrap_or(0) - 1;
    want >= 0 && want != i as i64
}
