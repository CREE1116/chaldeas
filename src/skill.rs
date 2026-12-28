//! Port of app/battle/models/skill.dart.
use crate::battle::*;
use crate::card::Card;
use crate::enums::*;
use crate::exec::{validate_target_team, Exec};
use crate::gamedata::*;
use crate::indiv;
use crate::svt::Act;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillInfoType {
    none,
    masterEquip,
    commandSpell,
    svtClassPassive,
    svtOtherPassive,
    svtSelf,
    svtEquip,
    commandCode,
    fieldAi,
    svtAi,
    custom,
    skillAdditional,
    classBoardSkill,
}

/// `BattleSkillInfoData`
#[derive(Clone, Debug)]
pub struct SkillInfo {
    pub ty: SkillInfoType,
    pub skillNum: i64,
    pub base: Option<&'static Skill>,
    pub strengthStatus: i64,
    pub rankUp: i64,
    pub rankUps: Option<Vec<Option<&'static Skill>>>,
    pub lv: i64,
    pub script: Option<&'static SkillScript>,
    pub chargeTurn: i64,
    /// Object identity: a transform replaces the skill in a slot.
    pub oid: u64,
}

impl SkillInfo {
    pub fn new(base: Option<&'static Skill>, ty: SkillInfoType, num: i64, lv: i64) -> SkillInfo {
        SkillInfo {
            ty,
            skillNum: num,
            base,
            strengthStatus: 0,
            rankUp: 0,
            rankUps: None,
            lv,
            script: base.and_then(|s| s.script),
            chargeTurn: 0,
            oid: 0,
        }
    }
    pub fn nice(s: Option<&'static NiceSkill>, ty: SkillInfoType, num: i64, lv: i64) -> SkillInfo {
        let strengthStatus = s.map_or(0, |s| s.svt.strengthStatus);
        SkillInfo { strengthStatus, ..SkillInfo::new(s.map(|s| s.base), ty, num, lv) }
    }
    /// `skill?.svt.strengthStatus`
    pub fn strength_status(&self) -> Option<i64> {
        let s = self.skill()?;
        Some(if self.base.is_some_and(|b| std::ptr::eq(b, s)) {
            self.strengthStatus
        } else {
            s.skillSvts.first().map_or(0, |s| s.strengthStatus)
        })
    }
    pub fn skill(&self) -> Option<&'static Skill> {
        match &self.rankUps {
            Some(r) if self.rankUp != 0 && !r.is_empty() => {
                if self.rankUp > r.len() as i64 { *r.last().unwrap() } else { r[self.rankUp as usize - 1] }
            }
            _ => self.base,
        }
    }
    pub fn skill_lv(&self) -> i64 {
        match self.skill().map(|s| s.max_lv()) {
            None | Some(0) => self.lv,
            Some(m) => clamp(self.lv, 1, m),
        }
    }
    pub fn set_rank_up(&mut self, n: i64) {
        self.rankUp = n;
        self.script = self.skill().and_then(|s| s.script);
    }
    pub fn shorten(&mut self, t: i64) {
        self.chargeTurn = (self.chargeTurn - t).max(0);
    }
    pub fn extend(&mut self, t: i64) {
        self.chargeTurn = (self.chargeTurn + t).min(999);
    }
    pub fn turn_end(&mut self) {
        if self.chargeTurn > 0 {
            self.chargeTurn -= 1;
        }
    }
}

/// Where the skill being used lives, so later changes to it are seen.
#[derive(Clone, Copy, Debug)]
pub enum Slot {
    Svt(Sid, usize),
    Code(Sid, usize, usize),
    Master(usize),
    Loose,
}

/// Optional arguments of `BattleSkillInfoData.activate`.
#[derive(Clone, Copy, Default)]
pub struct Use<'a> {
    pub activator: Option<Sid>,
    pub card: Option<&'a Card>,
    pub to_enemy_side: bool,
    pub isTransform: bool,
    pub preferredEnemy: Option<Sid>,
}

impl Battle {
    fn slot_mut(&mut self, slot: Slot) -> Option<&mut SkillInfo> {
        match slot {
            Slot::Svt(s, i) => self.svts[s].skills.get_mut(i),
            Slot::Code(s, c, i) => self.svts[s].commandCodeSkills.get_mut(c)?.get_mut(i),
            Slot::Master(i) => self.masterSkills.get_mut(i),
            Slot::Loose => None,
        }
    }

    pub fn use_loose(&mut self, base: Option<&'static Skill>, ty: SkillInfoType, lv: i64, u: Use) -> bool {
        self.use_skill_info(SkillInfo::new(base, ty, -1, lv), Slot::Loose, u)
    }

    pub fn use_slot(&mut self, slot: Slot, u: Use) -> bool {
        let info = self.slot_mut(slot).expect("skill slot").clone();
        self.use_skill_info(info, slot, u)
    }

    /// `BattleSkillInfoData.activate`
    fn use_skill_info(&mut self, mut info: SkillInfo, slot: Slot, u: Use) -> bool {
        let Some(cur) = info.skill() else { return false };
        let act = u.activator;
        let lv = info.skill_lv();
        if !act.is_some_and(|a| !self.svts[a].isPlayer) {
            info.chargeTurn = at(&cur.coolDown, lv - 1);
        }
        info.script = cur.script;
        if let Some(live) = self.slot_mut(slot) {
            live.chargeTurn = info.chargeTurn;
            live.script = info.script;
        }
        // Dart reads `skillScript` from the object again after buffs ran.
        let refresh = |b: &mut Battle, info: &mut SkillInfo| {
            let oid = info.oid;
            if let Some(live) = b.slot_mut(slot).filter(|l| l.oid == oid) {
                info.script = live.script;
            }
        };

        let traits = act.map(|a| self.get_traits(a, &[]));
        let trait_ok = indiv::check_partial(traits.as_deref(), Some(&cur.actIndividuality));
        let script_ok = self.check_skill_script(act, info.script, lv);
        if !(trait_ok && script_ok) {
            return false;
        }
        if cur.ty == SkillType::active {
            if let Some(a) = act {
                self.activate_buff(a, BuffAction::functionSkillBefore, Act::default());
            }
        }
        let to_player = !u.to_enemy_side;
        let ally = self.targeted_ally(act, to_player);
        let enemy = u.preferredEnemy.or_else(|| self.targeted_enemy(act, to_player));
        let mut functions: &'static [Func] = &cur.functions;
        refresh(self, &mut info);
        for (ty, value, skill_id) in info.script.map_or(&[][..], |s| &s.condBranchSkillInfo) {
            if *skill_id <= 0 {
                continue;
            }
            match ty {
                CondBranch::None => {}
                CondBranch::IsSelfTarget => {
                    let Some(a) = act else { continue };
                    let same = ally.is_some_and(|t| self.svts[a].uniqueId == self.svts[t].uniqueId);
                    if (value.first().copied().unwrap_or(0) != 0) != same {
                        continue;
                    }
                }
                CondBranch::Individuality => {
                    let traits = act.map(|a| self.get_traits(a, &[]));
                    if !indiv::check_partial(traits.as_deref(), Some(value)) {
                        continue;
                    }
                }
            }
            if let Some(b) = self.load_skill(*skill_id) {
                functions = &b.functions;
            }
            break;
        }

        let is_player = act.map_or(to_player, |a| self.svts[a].isPlayer);
        let mut affected: Vec<Sid> = vec![];
        for f in functions {
            if !validate_target_team(f, is_player) {
                continue;
            }
            for t in self.acquire_function_target(f.funcTargetType, act, ally, enemy, to_player) {
                if !affected.contains(&t) {
                    affected.push(t);
                }
            }
        }
        for &t in &affected {
            refresh(self, &mut info);
            self.activate_buff(t, BuffAction::functionSkillTargetedBefore, Act { skill: Some((info.ty, info.script)), ..Act::default() });
        }

        refresh(self, &mut info);
        let mut selected = None;
        if let Some(sel) = info.script.and_then(|s| s.SelectAddInfo.as_ref()).filter(|s| !s.is_empty()) {
            selected = self.delegate.skill_act_select();
            if selected.is_none() && !self.scripted {
                let n = usize::try_from(lv - 1).ok().and_then(|i| sel.get(i)).map_or(0, |b| b.len() as i64);
                if act.is_some_and(|a| self.svts[a].isPlayer) {
                    throw("this skill needs a choice: skillActSelectSelections");
                }
                selected = Some(self.dice.roll(n));
            }
            // Dart indexes the level row even when nothing is selected.
            if lv < 1 || lv > sel.len() as i64 {
                throw(format!("SelectAddInfo has no level {lv}"));
            }
        }
        let mut effectiveness = 1000;
        if info.ty == SkillInfoType::masterEquip {
            let mut highest = crate::fast::HashMap::default();
            for s in self.nonnull_players() {
                effectiveness += self.get_buff_value(s, BuffAction::masterSkillValueUp, crate::svt::Ask { highest: Some(&mut highest), ..Default::default() });
            }
        }
        refresh(self, &mut info);
        self.done.ids.push(cur.id);
        self.execute_functions(
            functions,
            lv,
            Exec {
                activator: act,
                targetedAlly: ally,
                targetedEnemy: enemy,
                card: u.card,
                script: info.script,
                skillType: Some(cur.ty),
                skillInfoType: Some(info.ty),
                selectedActionIndex: selected,
                effectiveness: Some(effectiveness),
                defaultToPlayer: to_player,
                isTransform: u.isTransform,
                ..Exec::default()
            },
        );
        if cur.ty == SkillType::active {
            if let Some(a) = act {
                self.activate_buff(a, BuffAction::functionSkillAfter, Act::default());
                self.activate_buff(a, BuffAction::functionSkillAfterMainOnly, Act::default());
            }
        }
        if info.ty == SkillInfoType::commandSpell {
            let cs = functions.first().and_then(|f| f.first().first()).and_then(|v| v.CommandSpellId);
            if matches!(cs, Some(1 | 9)) {
                for &t in &affected {
                    refresh(self, &mut info);
                    let skill = Some((info.ty, info.script));
                    self.activate_buff(t, BuffAction::functionClassboardCommandSpellAfter, Act { skill, ..Act::default() });
                }
            }
        }
        self.activate_functioned_function();
        true
    }

    /// The `functionedFunction` round that ends every skill and NP.
    pub fn activate_functioned_function(&mut self) {
        for s in self.nonnull_actors() {
            self.activate_buff(s, BuffAction::functionedFunction, Act { received: true, ..Act::default() });
        }
    }

    /// `BattleSkillInfoData.checkSkillScript`
    pub fn check_skill_script(&self, act: Option<Sid>, script: Option<&SkillScript>, lv: i64) -> bool {
        let Some(s) = script else { return true };
        let get = |l: &Option<Vec<i64>>| l.as_ref().and_then(|l| nth(l, lv - 1));
        if let Some(r) = s.actRarity.as_ref().and_then(|l| nth(l, lv - 1)) {
            if !act.is_some_and(|a| r.contains(&self.rarity(a))) {
                return false;
            }
        }
        use SkillScriptCond::*;
        [
            (npHigher, &s.NP_HIGHER),
            (npLower, &s.NP_LOWER),
            (starHigher, &s.STAR_HIGHER),
            (starLower, &s.STAR_LOWER),
            (hpValHigher, &s.HP_VAL_HIGHER),
            (hpValLower, &s.HP_VAL_LOWER),
            (hpPerHigher, &s.HP_PER_HIGHER),
            (hpPerLower, &s.HP_PER_LOWER),
        ]
        .into_iter()
        .all(|(c, l)| get(l).is_none_or(|v| self.check_script_cond(act, c, Some(v))))
    }

    /// `checkSkillScriptCondition`
    pub fn check_script_cond(&self, act: Option<Sid>, c: SkillScriptCond, value: Option<i64>) -> bool {
        let Some(v) = value else { return true };
        let on = |f: &dyn Fn(Sid) -> bool| act.is_some_and(f);
        use SkillScriptCond::*;
        match c {
            none => true,
            npHigher => on(&|a| self.svts[a].np as f64 / 100.0 >= v as f64),
            npLower => on(&|a| self.svts[a].np as f64 / 100.0 <= v as f64),
            starHigher => self.criticalStars >= v as f64,
            starLower => self.criticalStars <= v as f64,
            hpValHigher => on(&|a| self.svts[a].hp >= v),
            // `>=` is what Chaldea has
            hpValLower => on(&|a| self.svts[a].hp >= v),
            hpPerHigher => on(&|a| self.svts[a].hp as f64 / self.max_hp(a) as f64 >= v as f64 / 1000.0),
            hpPerLower => on(&|a| self.svts[a].hp as f64 / self.max_hp(a) as f64 <= v as f64 / 1000.0),
        }
    }
}
