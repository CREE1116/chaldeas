//! Port of app/battle/functions/function_executor.dart.
use crate::battle::*;
use crate::card::Card;
use crate::damage::Hits;
use crate::enums::*;
use crate::gamedata::*;
use crate::indiv;
use crate::skill::*;
use crate::svt::Ask;
use crate::vals::DataVals;
use crate::valsrc::is_satisfy_ranges;
use crate::fast::HashMap;
use std::sync::{LazyLock, Mutex};

/// Optional arguments of `executeFunctions`.
#[derive(Clone, Copy)]
pub struct Exec<'a> {
    pub activator: Option<Sid>,
    pub targetedAlly: Option<Sid>,
    pub targetedEnemy: Option<Sid>,
    pub card: Option<&'a Card>,
    pub script: Option<&'static SkillScript>,
    pub skillType: Option<SkillType>,
    pub skillInfoType: Option<SkillInfoType>,
    pub selectedActionIndex: Option<i64>,
    pub effectiveness: Option<i64>,
    pub defaultToPlayer: bool,
    pub isTransform: bool,
    pub overchargeLvl: i64,
    pub overchargeState: Option<i64>,
    pub ignoreBattlePoints: Option<&'a [i64]>,
    pub consumedNp: Option<i64>,
}

impl Default for Exec<'_> {
    fn default() -> Self {
        Exec {
            activator: None,
            targetedAlly: None,
            targetedEnemy: None,
            card: None,
            script: None,
            skillType: None,
            skillInfoType: None,
            selectedActionIndex: None,
            effectiveness: None,
            defaultToPlayer: true,
            isTransform: false,
            overchargeLvl: 1,
            overchargeState: None,
            ignoreBattlePoints: None,
            consumedNp: None,
        }
    }
}

/// Results of one function per unique id.
pub type Results = Vec<(i64, bool)>;

/// `validateFunctionTargetTeam`: "enemy" and "player" name the side that is hit, so a player may use
/// an "enemy" function that targets enemies.
pub fn validate_target_team(f: &BaseFunc, is_player: bool) -> bool {
    use FuncTargetType::*;
    let t = f.funcTargetType;
    f.funcTargetTeam == FuncApplyTarget::all
        || t.is_field()
        || matches!(t, enemyOneNoTargetNoAction | noTarget)
        || if (f.funcTargetTeam == FuncApplyTarget::player) == is_player { t.is_ally() } else { t.is_enemy() }
}

static NO_VALS: LazyLock<DataVals> = LazyLock::new(DataVals::default);

fn data_vals(f: &Func, lv: i64, oc: i64) -> &'static DataVals {
    let lists = f.svals.iter().flatten().count() as i64;
    let l = usize::try_from(oc.min(lists) - 1).ok().and_then(|i| f.svals.iter().flatten().nth(i));
    nth(l.map_or(f.first(), |l| l), lv - 1).unwrap_or(&NO_VALS)
}

/// The same values with another `Value`.
fn with_value(v: &'static DataVals, value: i64) -> &'static DataVals {
    static MADE: LazyLock<Mutex<HashMap<(usize, i64), &'static DataVals>>> = LazyLock::new(Default::default);
    if v.Value == Some(value) {
        return v;
    }
    MADE.lock()
        .unwrap()
        .entry((v as *const DataVals as usize, value))
        .or_insert_with(|| Box::leak(Box::new(DataVals { Value: Some(value), ..v.clone() })))
}

fn is_dmg(t: Option<&Func>) -> bool {
    use FuncType::*;
    t.is_some_and(|f| f.funcType.is_damage_np() || matches!(f.funcType, damage | damageValue | damageValueSafe | damageValueSafeOnce))
}

impl Battle {
    /// `executeCustomSkill`
    pub fn execute_custom_skill(&mut self, id: i64, activator: Option<Sid>, target: Option<Sid>, lv: Option<i64>) {
        let Some(k) = self.load_skill(id) else { return };
        let targetedAlly = self.targeted_ally(activator, true);
        self.execute_functions(
            &k.functions,
            clamp(lv.unwrap_or(1), 1, k.max_lv()),
            Exec { activator, targetedAlly, targetedEnemy: target, script: k.script, skillType: Some(k.ty), ..Exec::default() },
        );
    }

    /// `withFunctions(() => withFunction(..))` around code that is no NiceFunction.
    pub fn with_function(&mut self, f: impl FnOnce(&mut Battle)) {
        self.functionResults.push(vec![]);
        self.curFuncResults.push(vec![]);
        f(self);
        self.curFuncResults.pop();
        self.functionResults.pop();
    }

    pub fn set_func_result(&mut self, uid: i64, ok: bool) {
        let l = self.curFuncResults.last_mut().expect("function results");
        match l.iter_mut().find(|x| x.0 == uid) {
            Some(x) => x.1 = ok,
            None => l.push((uid, ok)),
        }
    }
    pub fn set_ok(&mut self, s: Sid) {
        self.set_func_result(self.svts[s].uniqueId, true);
    }

    pub fn execute_functions(&mut self, functions: &[Func], lv: i64, e: Exec) {
        self.functionResults.push(vec![]);
        let is_player = e.activator.map_or(e.defaultToPlayer, |a| self.svts[a].isPlayer);
        let random = functions.iter().any(|f| {
            validate_target_team(f, is_player) && {
                let v = data_vals(f, lv, e.overchargeLvl);
                v.ActSet.unwrap_or(0) != 0 && v.ActSetWeight.unwrap_or(0) > 0
            }
        });
        let selected = if !random {
            None
        } else if self.scripted {
            self.delegate.act_weight()
        } else {
            let mut sets: Vec<(i64, i64)> = vec![];
            for v in functions.iter().filter(|f| validate_target_team(f, is_player)).map(|f| data_vals(f, lv, e.overchargeLvl)) {
                let set = (v.ActSet.unwrap_or(0), v.ActSetWeight.unwrap_or(0));
                if set.0 != 0 && set.1 > 0 && !sets.iter().any(|s| s.0 == set.0) {
                    sets.push(set);
                }
            }
            let weights: Vec<i64> = sets.iter().map(|s| s.1).collect();
            self.dice.weighted(&weights).map(|i| sets[i].0)
        };
        for (i, f) in functions.iter().enumerate() {
            let v = data_vals(f, lv, e.overchargeLvl);
            if v.ActSet.unwrap_or(0) != 0 && v.ActSet != selected {
                self.functionResults.last_mut().unwrap().push(None);
                continue;
            }
            let gender = v.ActMasterGenderType.unwrap_or(0);
            if gender != 0 && gender != if self.options.isGirl { 2 } else { 1 } {
                continue;
            }
            if e.isTransform && v.isNotExecOnTransform {
                continue;
            }
            let near = [!is_dmg(i.checked_sub(1).and_then(|p| functions.get(p))), !is_dmg(functions.get(i + 1))];
            if !self.execute_function(f, i, lv, is_player, near, &e) {
                self.functionResults.last_mut().unwrap().push(None);
            }
        }
        if let Some(s) = e.script {
            let get = |l: &Option<Vec<i64>>| l.as_ref().and_then(|l| nth(l, lv - 1));
            if let Some(id) = get(&s.additionalSkillId).filter(|i| *i != 0) {
                let skill = self.load_skill(id);
                self.use_loose(
                    skill,
                    e.skillInfoType.unwrap_or(SkillInfoType::skillAdditional),
                    get(&s.additionalSkillLv).unwrap_or(1),
                    Use { activator: e.activator, preferredEnemy: e.targetedEnemy, ..Use::default() },
                );
            }
        }
        self.functionResults.pop();
    }

    fn update_last(&mut self, f: &BaseFunc, i: usize) {
        let r = self.curFuncResults.last().unwrap().clone();
        self.checkDuplicate.insert((i, f.funcId), r.clone());
        self.functionResults.last_mut().unwrap().push(Some(r));
    }

    /// `executeFunction`; false when it was not even tried.
    fn execute_function(&mut self, f: &Func, i: usize, lv: i64, is_player: bool, near: [bool; 2], e: &Exec) -> bool {
        use FuncType::*;
        if !validate_target_team(f, is_player) || matches!(f.funcType, servantFriendshipUp | eventDropUp | eventPointUp | none) {
            return false;
        }
        let mut v = data_vals(f, lv, e.overchargeLvl);
        if v.ActSelectIndex.is_some() && v.ActSelectIndex != e.selectedActionIndex {
            return false;
        }
        let event = v.EventId.unwrap_or(0);
        if event != 0 && Some(event) != self.quest.eventId {
            return false;
        }
        if let Some(a) = e.activator {
            v = self.vals_for_activator(v, a);
        }
        v = effective_vals(f, e.script, v, e.effectiveness);
        let targets = self.targets_with(f.funcTargetType, e.activator, e.targetedAlly, e.targetedEnemy, e.defaultToPlayer, Some(v));

        self.curFuncResults.push(vec![]);
        for t in &targets {
            self.set_func_result(self.svts[*t].uniqueId, false);
        }
        self.run_function(f, i, v, targets, is_player, near, e);
        self.curFuncResults.pop();
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn run_function(&mut self, f: &Func, i: usize, v: &'static DataVals, mut targets: Vec<Sid>, is_player: bool, near: [bool; 2], e: &Exec) {
        use FuncType::*;
        let act = e.activator;
        let mut go = indiv::check_partial(Some(&self.quest_individuality()), Some(&f.funcquestTvals))
            && !v.StarHigher.is_some_and(|h| self.criticalStars < h as f64)
            && self.position_check(v)
            && self.position_all_check(v)
            && self.field_count_check(v, is_player)
            && self.func_check_target_traits(f, v, e);
        if let (true, Some(a)) = (go, act) {
            go = !self.has_buff(a, BuffAction::avoidFunctionExecuteSelf, Ask { add: Some(&f.func_individuality()), ..Ask::default() });
        }
        if go {
            self.update_targets(f, i, v, &mut targets);
            go = self.check_common_release(act, v);
        }
        if !go {
            self.update_last(f, i);
            return;
        }
        let activator = || some(act, "activator");
        let ty = f.funcType;
        let buff = || some(f.buff(), "buff");
        match ty {
            absorbNpturn | gainNpFromTargets => self.gain_np_from_targets(v, activator(), e),
            addState | addStateShort => self.add_state(buff(), f.funcId, v, act, &targets, ty == addStateShort, e),
            subState => self.sub_state(&f.vals, v, act, &targets),
            moveState => self.move_state(v, activator(), e),
            addFieldChangeToField | addStateToField | addStateShortToField => {
                self.add_field_buff(buff(), v, act, &targets, ty == addStateShortToField)
            }
            subFieldBuff => self.sub_field_buff(&f.vals, v, &targets),
            gainNp | lossNp => self.gain_np(v, &targets, ty == lossNp),
            gainMultiplyNp | lossMultiplyNp => self.gain_multiply_np(v, &targets, ty == lossMultiplyNp),
            gainNpIndividualSum => self.gain_np_individual(v, &targets, &f.vals),
            gainNpBuffIndividualSum => self.gain_np_buff_individual(v, &targets, &f.vals),
            gainNpTargetSum => self.gain_np_target_sum(v, &targets, &f.vals),
            gainNpCriticalstarSum => self.gain_np_star_sum(v, &targets),
            hastenNpturn | delayNpturn => self.hasten_npturn(v, act, &targets, ty == delayNpturn, None),
            gainStar | lossStar => self.gain_star(v, act, Some(&targets), ty == lossStar),
            shortenSkill | extendSkill => self.change_skill_turn(v, &targets, ty == shortenSkill),
            shortenUserEquipSkill | extendUserEquipSkill => self.change_master_skill_turn(v, ty == shortenUserEquipSkill),
            damage | damageNp | damageNpIndividual | damageNpAndOrCheckIndividuality | damageNpPierce | damageNpHpratioLow
            | damageNpHpratioHigh | damageNpRare | damageNpIndividualSum | damageNpStateIndividualFix | damageNpBattlePointPhase
            | damageNpSafe => {
                let hits = Hits { shouldTrigger: near[0], shouldDamageRelease: near[1], ..Hits::default() };
                self.damage(Some(f.base), v, activator(), &targets, some(e.card, "card"), hits)
            }
            instantDeath | forceInstantDeath => self.instant_death(f.base, v, act, &targets, e.card),
            gainHp | gainHpPer => self.func_gain_hp(v, act, &targets, ty),
            lossHp | lossHpSafe | lossHpPer | lossHpPerSafe => self.func_loss_hp(v, act, &targets, ty),
            damageValue | damageValueSafe => self.damage_value(v, act, &targets, ty),
            gainHpFromTargets => self.gain_hp_from_targets(v, activator(), e),
            transformServant => self.transform_servant(v, &targets),
            shiftServant => self.func_skill_shift(v, &targets),
            changeServant => self.func_change_servant(v, act),
            callServant => self.call_servant(v, act),
            moveToLastSubmember => self.move_to_last(v, &targets),
            replaceMember => self.replace_member(v),
            cardReset => {
                self.unfix_cards();
                self.refill_card_deck();
                targets.iter().for_each(|t| self.set_ok(*t));
            }
            fixCommandcard | displayBuffstring => targets.iter().for_each(|t| self.set_ok(*t)),
            shortenBuffturn | extendBuffturn | shortenBuffcount | extendBuffcount => self.change_buff_value(ty, v, &targets),
            updateEntryPositions => self.update_entry_positions(v),
            breakGaugeUp | breakGaugeDown => self.break_gauge(ty, v, &targets),
            damageNpCounter => self.damage_np_counter(v, act, &targets),
            addBattlePoint | subBattlePoint => {
                self.change_battle_point(v, &targets, e.overchargeState, e.ignoreBattlePoints, ty == addBattlePoint)
            }
            gainNpFromOtherUsedNpValue => self.gain_np_from_consumed(v, e.consumedNp.unwrap_or(0), &targets),
            hastenNpturnFromOtherUsedNpturn => self.hasten_npturn(v, act, &targets, false, Some(e.consumedNp.unwrap_or(0))),
            addStateUserEquipSkillAvailable | addStateShortUserEquipSkillAvailable => {
                self.add_state_by_master_skill(f, v, act, &targets, ty == addStateShortUserEquipSkillAvailable, e)
            }
            // Chaldea does nothing for the rest.
            _ if !self.scripted => self.ai_function(f, v, act, &targets),
            _ => {}
        }
        for t in targets {
            let ok = (self.svts[t].uniqueId, true);
            if self.curFuncResults.last().unwrap().contains(&ok) {
                self.svts[t].receivedFunctionsList.push(f.base);
            }
        }
        self.update_last(f, i);
        self.check_actor_status();
    }

    /// `updateDataValsForActivatorConds`
    fn vals_for_activator(&self, v: &'static DataVals, a: Sid) -> &'static DataVals {
        let (Some(mut value), Some(p)) = (v.Value, &self.svts[a].player) else { return v };
        let stat = |ty: i64, ids: &Option<Vec<i64>>| p.board.class_stat_val(ty, ids.as_deref().unwrap_or(&[]));
        let range = v.CondParamRangeType.unwrap_or(0);
        let max = v.CondParamRangeMaxCount.unwrap_or(0);
        if range != 0 && max > 0 {
            let n = stat(range, &v.CondParamRangeTargetId).min(max);
            value += (n as f64 / max as f64 * v.CondParamRangeMaxValue.unwrap_or(0) as f64).floor() as i64;
        }
        let add = v.CondParamAddType.unwrap_or(0);
        if add != 0 {
            let n = v.CondParamAddValue.unwrap_or(0) * stat(add, &v.CondParamAddTargetId);
            value += v.CondParamAddMaxValue.map_or(n, |m| n.min(m));
        }
        with_value(v, value)
    }

    // ------------------------------------------------------------ targets

    pub fn acquire_function_target(&mut self, ty: FuncTargetType, act: Option<Sid>, ally: Option<Sid>, enemy: Option<Sid>, to_player: bool) -> Vec<Sid> {
        self.targets_with(ty, act, ally, enemy, to_player, None)
    }

    fn targets_with(
        &mut self,
        ty: FuncTargetType,
        act: Option<Sid>,
        ally: Option<Sid>,
        enemy: Option<Sid>,
        to_player: bool,
        v: Option<&DataVals>,
    ) -> Vec<Sid> {
        let mut r = self.simple_targets(ty, act, ally, enemy, to_player, v);
        if !self.scripted {
            use FuncTargetType as T;
            let mine = act.map_or(to_player, |a| self.svts[a].isPlayer);
            let (mut l, not) = match ty {
                T::ptRandom => (self.nonnull_side(mine), None),
                T::ptSelfAnotherRandom => (self.nonnull_side(mine), act),
                T::ptOneAnotherRandom => (self.nonnull_side(mine), ally),
                T::enemyRandom => (self.nonnull_side(!mine), None),
                T::enemyOneAnotherRandom => (self.nonnull_side(!mine), enemy),
                T::fieldRandom => (self.nonnull_actors(), None),
                _ => return r,
            };
            l.retain(|s| Some(*s) != not);
            r.extend(nth(&l, self.dice.roll(l.len() as i64)));
        } else if ty == FuncTargetType::ptRandom {
            let allies = self.nonnull_side(act.map_or(to_player, |a| self.svts[a].isPlayer));
            r.extend(self.delegate.pt_random().and_then(|i| nth(&allies, i)));
        }
        r
    }

    pub fn simple_function_target(&self, ty: FuncTargetType, act: Option<Sid>, ally: Option<Sid>, enemy: Option<Sid>, to_player: bool) -> Vec<Sid> {
        self.simple_targets(ty, act, ally, enemy, to_player, None)
    }

    fn simple_targets(
        &self,
        ty: FuncTargetType,
        act: Option<Sid>,
        ally: Option<Sid>,
        enemy: Option<Sid>,
        to_player: bool,
        v: Option<&DataVals>,
    ) -> Vec<Sid> {
        use FuncTargetType as T;
        let mine = act.map_or(to_player, |a| self.svts[a].isPlayer);
        let allies = || self.nonnull_side(mine);
        let enemies = || self.nonnull_side(!mine);
        let full = |side: bool| {
            let mut l = self.nonnull_side(side);
            l.extend(self.nonnull_backup(side));
            l
        };
        let without = |mut l: Vec<Sid>, x: Option<Sid>| {
            l.retain(|s| Some(*s) != x);
            l
        };
        let field = || {
            let mut l = allies();
            l.extend(enemies());
            l
        };
        let fits = |s: &Sid| {
            let ok = v.and_then(|v| v.TargetIndiv.as_deref()).is_none_or(|t| {
                let extra = self.buff_traits(*s, false, false, v.is_some_and(|v| v.isIncludeIgnoreIndividuality));
                indiv::check_partial(Some(&self.get_traits(*s, &extra)), Some(t))
            });
            Some(*s) != act && ok
        };
        match ty {
            T::self_ | T::commandTypeSelfTreasureDevice | T::ptselectSub => act.or_else(|| allies().first().copied()).into_iter().collect(),
            T::ptOne | T::playerAttackPreselectTargetPtOne => ally.into_iter().collect(),
            T::enemy => enemy.into_iter().collect(),
            T::ptAll => allies(),
            T::enemyAll => enemies(),
            T::ptFull => full(mine),
            T::enemyFull => full(!mine),
            T::ptOther => without(allies(), act),
            T::ptOneOther => without(allies(), ally),
            T::enemyOther => without(enemies(), enemy),
            T::ptOtherFull => without(full(mine), act),
            T::enemyOtherFull => without(full(!mine), enemy),
            T::fieldOther => without(field(), act),
            T::fieldAll => field(),
            T::ptSelfAnotherFirst => allies().into_iter().find(fits).into_iter().collect(),
            T::ptSelfAnotherLast => allies().into_iter().rev().find(fits).into_iter().collect(),
            T::ptOneHpLowestValue => allies().into_iter().reduce(|a, b| if self.svts[b].hp < self.svts[a].hp { b } else { a }).into_iter().collect(),
            T::ptOneHpLowestRate => {
                let rate = |s: Sid| self.svts[s].hp as f64 / self.max_hp(s) as f64;
                allies().into_iter().reduce(|a, b| if rate(b) < rate(a) { b } else { a }).into_iter().collect()
            }
            T::enemyOneNoTargetNoAction => {
                act.and_then(|a| self.servant_data(self.svts[a].revenge_target(), true)).into_iter().collect()
            }
            // Not implemented in Chaldea either.
            _ => vec![],
        }
    }

    // ------------------------------------------------------------ conditions

    fn results_at(&self, pos: i64) -> Option<&Results> {
        self.functionResults.last()?.get(usize::try_from(pos.abs() - 1).ok()?)?.as_ref().filter(|r| !r.is_empty())
    }
    fn position_check(&self, v: &DataVals) -> bool {
        let p = v.TriggeredFuncPosition.unwrap_or(0);
        p == 0 || self.results_at(p).map_or(p < 0, |r| r.iter().any(|x| x.1 == (p > 0)))
    }
    fn position_all_check(&self, v: &DataVals) -> bool {
        let p = v.TriggeredFuncPositionAll.unwrap_or(0);
        p == 0 || self.results_at(p).map_or(p < 0, |r| r.iter().all(|x| x.1 == (p > 0)))
    }
    fn position_target_check(&self, v: &DataVals, t: Sid) -> bool {
        let p = v.TriggeredFuncPositionSameTarget.unwrap_or(0);
        let last = || self.results_at(p).is_some_and(|r| r.contains(&(self.svts[t].uniqueId, true)));
        p == 0 || last() == (p > 0)
    }
    fn field_count_check(&self, v: &DataVals, is_player: bool) -> bool {
        let (Some(side), Some(range)) = (v.TriggeredFieldCountTarget, &v.TriggeredFieldCountRange) else { return true };
        let (a, e) = (self.nonnull_side(is_player).len(), self.nonnull_side(!is_player).len());
        let n = match side {
            0 => a,
            1 => e,
            2 => a + e,
            _ => 0,
        };
        let clauses: Vec<&str> = range.split('/').collect();
        is_satisfy_ranges(n as i64, &clauses, true)
    }

    /// Traits of the buffs `v` tells to look at.
    fn checked_buff_traits(&self, s: Sid, v: &DataVals) -> Vec<i64> {
        self.buff_traits(s, !v.isIncludePassiveIndividuality, v.isExcludeUnSubStateIndiv, v.isIncludeIgnoreIndividuality)
    }
    fn field_buff_traits(&self) -> Vec<i64> {
        self.fieldBuffs.iter().flat_map(|b| self.buffs[*b].traits()).collect()
    }

    /// `funcCheckTargetIndividualityTargetType`
    fn func_check_target_traits(&mut self, f: &Func, v: &'static DataVals, e: &Exec) -> bool {
        let Some(ty) = v.FuncCheckTargetIndividualityTargetType else { return true };
        let ty = some(FuncTargetType::from_value(ty), "FuncTargetType");
        let mut traits = vec![];
        for t in self.targets_with(ty, e.activator, e.targetedAlly, e.targetedEnemy, e.defaultToPlayer, Some(v)) {
            traits.extend(self.get_traits(t, &self.checked_buff_traits(t, v)));
        }
        if v.isFuncCheckFieldIndividuality {
            traits.extend(self.field_buff_traits());
        }
        let (above, below) = if let Some(n) = v.FuncCheckTargetIndividualityCountEqual {
            (n, n)
        } else if let Some(n) = v.FuncCheckTargetIndividualityCountHigher {
            (n, 0)
        } else if let Some(n) = v.FuncCheckTargetIndividualityCountLower {
            (0, n)
        } else {
            return indiv::check2(Some(&traits), Some(&f.functvals), indiv::is_match, indiv::is_match);
        };
        indiv::check_count(Some(&traits), &f.functvals, above, below)
    }

    fn update_targets(&mut self, f: &Func, i: usize, v: &DataVals, targets: &mut Vec<Sid>) {
        // `is_alive` marks guts as used, so it runs even when the dead count too.
        targets.retain(|t| self.is_alive(*t, Some(f)) || v.CheckDead.unwrap_or(0) > 0);
        let field = if v.isFuncCheckFieldIndividuality { self.field_buff_traits() } else { vec![] };
        let traits = |t: Sid| {
            let mut extra = field.clone();
            extra.extend(self.checked_buff_traits(t, v));
            self.get_traits(t, &extra)
        };
        if !f.overwriteTvalsList.is_empty() {
            targets.retain(|t| {
                let mine = traits(*t);
                f.overwriteTvalsList.iter().any(|l| indiv::check_all(Some(&mine), Some(l)))
            });
        } else if v.FuncCheckTargetIndividualityTargetType.is_none() && !f.functvals.is_empty() {
            targets.retain(|t| indiv::check_partial(Some(&traits(*t)), Some(&f.functvals)));
        }
        let (hp, rate) = (&v.x.TriggeredTargetHpRange, &v.x.TriggeredTargetHpRateRange);
        if hp.is_some() || rate.is_some() {
            targets.retain(|t| {
                hp.as_ref().is_none_or(|r| is_satisfy_ranges(self.svts[*t].hp, r, true)) && {
                    let now = to_int(self.svts[*t].hp as f64 / self.max_hp(*t) as f64 * 1000.0);
                    rate.as_ref().is_none_or(|r| is_satisfy_ranges(now, r, true))
                }
            });
        }
        targets.retain(|t| self.position_target_check(v, *t));
        for (id, r) in v.x.CheckBattlePointPhaseRange.iter().flatten() {
            targets.retain(|t| is_satisfy_ranges(self.battle_point_phase(*t, *id), r, false));
        }
        for (id, r) in v.x.TriggeredTargetBattlePointRateRange.iter().flatten() {
            targets.retain(|t| is_satisfy_ranges(self.battle_point_rate(*t, *id), r, false));
        }
        if v.isCheckDuplicate {
            if let Some(prev) = self.checkDuplicate.get(&(i, f.funcId)).cloned() {
                let of = |b: &Battle, t: Sid| prev.iter().find(|p| p.0 == b.svts[t].uniqueId).map(|p| p.1);
                for t in targets.iter() {
                    if let Some(r) = of(self, *t) {
                        self.set_func_result(self.svts[*t].uniqueId, r);
                    }
                }
                targets.retain(|t| of(self, *t) == Some(false));
            }
        }
    }

    /// `_checkCommonRelease`
    fn check_common_release(&self, act: Option<Sid>, v: &DataVals) -> bool {
        let id = v.CommonReleaseId.unwrap_or(0);
        if id == 0 {
            return true;
        }
        let Some(l) = game().common_release(id) else {
            throw(format!("common release {id} is not in the game data: add it with add_common_release"))
        };
        let ok = check_releases(&l, |r| {
            if r.condType != "selfIndividuality" {
                return Some(true);
            }
            let Some(a) = act else { return Some(false) };
            let mine = self.get_traits(a, &self.buff_traits(a, false, false, false));
            Some(mine.contains(&r.condId.abs()) == (r.condId >= 0))
        });
        ok != Some(false)
    }
}

/// `CommonRelease.check`
pub fn check_releases(l: &[CommonRelease], test: impl Fn(&CommonRelease) -> Option<bool>) -> Option<bool> {
    let mut groups: Vec<(i64, Vec<Option<bool>>)> = vec![];
    for r in l {
        let v = test(r);
        match groups.iter_mut().find(|g| g.0 == r.condGroup) {
            Some(g) => g.1.push(v),
            None => groups.push((r.condGroup, vec![v])),
        }
    }
    if l.is_empty() || groups.iter().any(|g| g.1.iter().all(|v| *v == Some(true))) {
        return Some(true);
    }
    groups.iter().all(|g| g.1.contains(&Some(false))).then_some(false)
}

/// `updateDataValsWithEffectiveness`
fn effective_vals(f: &Func, script: Option<&SkillScript>, v: &'static DataVals, effectiveness: Option<i64>) -> &'static DataVals {
    let (Some(e), Some(value)) = (effectiveness.filter(|e| *e != 1000), v.Value) else { return v };
    if v.isIgnoreValueUp || script.is_some_and(|s| s.IgnoreValueUp == Some(true)) {
        return v;
    }
    let g = game();
    let ignored = if f.funcType.is_add_state() {
        f.buff().is_some_and(|b| g.buff_ignore_value_up(b.ty.value()))
    } else {
        g.ignore_value_up(f.funcType.value())
    };
    if ignored { v } else { with_value(v, to_int(value as f64 * to_mod(e))) }
}
