//! Port of app/battle/models/svt_entity.dart.
use crate::ai::SvtAi;
use crate::battle::*;
use crate::board;
use crate::buff::*;
use crate::card::*;
use crate::enums::*;
use crate::exec::Exec;
use crate::gamedata::*;
use crate::indiv;
use crate::quest::Enemy;
use crate::setup::Player;
use crate::skill::*;
use crate::vals::DataVals;
use crate::fast::HashMap;
use std::collections::BTreeMap;
use std::sync::Arc;

const NP_PITY: i64 = 9900;
const TRAIT_SERVANT: i64 = 1000;
pub const CANT_BE_SACRIFICED: i64 = 3076;

/// `BattleServantActionHistory`; every kind but `none` counts as damage and none is `none`.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub from: i64,
}

/// `BattleCEData`
#[derive(Clone, Copy, Debug)]
pub struct Equip {
    pub ce: &'static CraftEssence,
    pub limitBreak: bool,
    pub lv: i64,
}

impl Equip {
    pub fn new(ce: &'static CraftEssence, limitBreak: bool, lv: i64) -> Equip {
        Equip { ce, limitBreak, lv: lv.min(ce.atkGrowth.len() as i64) }
    }
    pub fn atk(&self) -> i64 {
        nth(&self.ce.atkGrowth, self.lv - 1).unwrap_or(0)
    }
    pub fn hp(&self) -> i64 {
        nth(&self.ce.hpGrowth, self.lv - 1).unwrap_or(0)
    }
}

#[derive(Clone, Debug)]
pub struct Svt {
    pub isPlayer: bool,
    pub isGrandSvt: bool,
    pub eventId: Option<i64>,
    pub niceEnemy: Option<&'static Enemy>,
    pub baseEnemy: Option<&'static Enemy>,
    pub niceSvt: Option<&'static Servant>,
    pub player: Option<Arc<Player>>,
    /// `playerSvtData.limitCount` / `playerSvtData.td`: the parts a battle can change.
    pub playerLimitCount: i64,
    pub playerTd: Option<&'static Td>,
    pub ai: SvtAi,
    /// The noble phantasm its AI makes it use now.
    pub forcedNp: Option<&'static Td>,
    /// Its buffs no longer work, so nothing keeps it alive.
    pub noBuffs: bool,
    pub fieldIndex: i64,
    pub deckIndex: i64,
    pub uniqueId: i64,
    pub svtId: i64,
    pub level: i64,
    pub baseAtk: i64,
    pub hp: i64,
    pub _maxHp: i64,
    pub bondLv: i64,
    pub startingPosition: i64,
    /// id -> (value, max)
    pub curBattlePoints: BTreeMap<i64, (i64, Option<i64>)>,
    pub np: i64,
    pub npLineCount: i64,
    pub usedNpThisTurn: bool,
    pub reducedHp: i64,
    pub accumulationDamage: i64,
    pub skills: Vec<SkillInfo>,
    pub equips: [Option<Equip>; 3],
    pub buffs: BuffList,
    pub commandCodeSkills: Vec<Vec<SkillInfo>>,
    pub shiftNpcIds: Vec<i64>,
    pub shiftLowLimit: i64,
    pub shiftDeckIndex: i64,
    pub changeNpcIds: Vec<i64>,
    pub attacked: bool,
    pub lastHitBy: Option<Sid>,
    pub lastHitByCard: Option<Box<Card>>,
    pub lastHitByFunc: Option<&'static BaseFunc>,
    pub receivedFunctionsList: Vec<&'static BaseFunc>,
    pub triggeredSkillIds: Vec<i64>,
    pub actionHistory: Vec<Hit>,
}

/// `BuffsOrder`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    ActiveFirst,
    PassiveFirst,
}

/// Optional arguments of `activateBuffs`.
#[derive(Clone, Copy, Default)]
pub struct Act<'a> {
    pub opponent: Option<Sid>,
    pub card: Option<&'a Card>,
    pub overchargeState: Option<i64>,
    pub skill: Option<(SkillInfoType, Option<&'static SkillScript>)>,
    /// Pass the servant's own `receivedFunctionsList`.
    pub received: bool,
    pub consumedNp: Option<i64>,
    pub order: Order,
}

/// Optional arguments of `getBuffValue`, `hasBuff` and `getBuff`.
#[derive(Default)]
pub struct Ask<'a> {
    pub opponent: Option<Sid>,
    pub oppTraits: Option<&'a [i64]>,
    pub card: Option<&'a Card>,
    /// `isAttack: false`
    pub defend: bool,
    pub add: Option<&'a [i64]>,
    pub skipDamage: bool,
    pub highest: Option<&'a mut HashMap<i64, i64>>,
}

/// Running total of `getBuffValue` and its variants.
#[derive(Default)]
struct Sum {
    total: i64,
    maxRate: Option<i64>,
    minRate: Option<i64>,
}

impl Sum {
    fn rates(&mut self, b: &Buff) {
        self.maxRate = Some(self.maxRate.map_or(b.maxRate, |m| m.max(b.maxRate)));
        let low = -b.script.extendLowerLimit.unwrap_or(0);
        self.minRate = Some(self.minRate.map_or(low, |m| m.min(low)));
    }
    fn add(&mut self, i: &ActionInfo, b: &Buff, v: i64) {
        self.total += if i.plusTypes.contains(&b.ty) { v } else { -v };
        self.rates(b);
    }
    /// `capBuffValue`
    fn cap(&self, i: &ActionInfo) -> i64 {
        let mut v = i.baseParam + self.total;
        if matches!(i.limit, BuffLimit::normal | BuffLimit::lower) {
            v = v.max(self.minRate.unwrap_or(0));
        }
        v -= i.baseValue;
        if let (BuffLimit::normal | BuffLimit::upper, Some(m)) = (i.limit, self.maxRate) {
            v = v.min(m);
        }
        v
    }
}

fn add_all(v: &mut Vec<i64>, o: impl IntoIterator<Item = i64>) {
    v.extend(o);
}

/// Dart collects these traits in a `Set`.
fn add_unique(v: &mut Vec<i64>, o: &[i64]) {
    for t in o {
        if !v.contains(t) {
            v.push(*t);
        }
    }
}

pub fn grand_detail(class_id: i64) -> Option<&'static board::Grand> {
    board::grands().get(&class_id)
}

impl Svt {
    fn blank(isPlayer: bool) -> Svt {
        Svt {
            isPlayer,
            isGrandSvt: false,
            eventId: None,
            niceEnemy: None,
            baseEnemy: None,
            niceSvt: None,
            player: None,
            playerLimitCount: 0,
            playerTd: None,
            ai: SvtAi::default(),
            fieldIndex: -1,
            deckIndex: -1,
            uniqueId: 0,
            svtId: -1,
            level: 0,
            baseAtk: 0,
            hp: 0,
            _maxHp: 0,
            bondLv: 5,
            startingPosition: 0,
            curBattlePoints: BTreeMap::new(),
            np: 0,
            npLineCount: 0,
            usedNpThisTurn: false,
            forcedNp: None,
            noBuffs: false,
            reducedHp: 0,
            accumulationDamage: 0,
            skills: vec![],
            equips: [None; 3],
            buffs: BuffList::default(),
            commandCodeSkills: vec![],
            shiftNpcIds: vec![],
            shiftLowLimit: 0,
            shiftDeckIndex: -1,
            changeNpcIds: vec![],
            attacked: false,
            lastHitBy: None,
            lastHitByCard: None,
            lastHitByFunc: None,
            receivedFunctionsList: vec![],
            triggeredSkillIds: vec![],
            actionHistory: vec![],
        }
    }

    fn enemy_skills(e: &Enemy) -> Vec<SkillInfo> {
        e.skills.iter().zip(1..).map(|((s, lv), n)| SkillInfo::nice(*s, SkillInfoType::svtSelf, n, *lv)).collect()
    }

    pub fn from_enemy(e: &'static Enemy, uniqueId: i64, eventId: Option<i64>) -> Svt {
        Svt {
            isGrandSvt: e.isGrandSvt && grand_detail(e.svt.classId).is_some(),
            eventId,
            niceEnemy: Some(e),
            baseEnemy: Some(e),
            ai: SvtAi::new(e.aiId),
            uniqueId,
            startingPosition: e.deckId,
            hp: e.hp,
            _maxHp: e.hp,
            baseAtk: e.atk,
            svtId: e.svt.id,
            level: e.lv,
            bondLv: 0,
            deckIndex: e.deckId,
            shiftNpcIds: e.shift.clone().unwrap_or_default(),
            changeNpcIds: e.change.clone().unwrap_or_default(),
            skills: Svt::enemy_skills(e),
            ..Svt::blank(false)
        }
    }

    /// `fromPlayerSvtData`
    pub fn from_player(p: &Arc<Player>, uniqueId: i64, startingPosition: i64, isUseGrandBoard: bool) -> Svt {
        let psvt = p.disp_svt();
        let grand = p.grandSvt && grand_detail(psvt.classId).is_some();
        let (atk, hp) = psvt.growth(p.limitCount);
        let mut s = Svt {
            isGrandSvt: grand,
            player: Some(p.clone()),
            playerLimitCount: p.limitCount,
            playerTd: p.td,
            uniqueId,
            niceSvt: Some(psvt),
            svtId: psvt.id,
            level: p.lv,
            bondLv: p.bondLv,
            startingPosition,
            _maxHp: p.fixedHp.unwrap_or_else(|| nth(&hp, p.lv - 1).unwrap_or(0) + p.hpFou),
            baseAtk: p.fixedAtk.unwrap_or_else(|| nth(&atk, p.lv - 1).unwrap_or(0) + p.atkFou),
            ..Svt::blank(true)
        };
        if grand {
            s._maxHp += 1000;
            s.baseAtk += 1000;
        }
        for (i, e) in p.equips.iter().enumerate() {
            if let (Some(e), true) = (e, i == 0 || grand && isUseGrandBoard) {
                s._maxHp += e.hp();
                s.equips[i] = Some(*e);
            }
        }
        s.hp = s._maxHp;
        for (i, (skill, n)) in p.skills.iter().zip(1..).enumerate() {
            let lv = at(&p.skillLvs, i as i64);
            let mut info = SkillInfo::nice(*skill, SkillInfoType::svtSelf, n, lv);
            let start = skill.and_then(|s| s.base.script).and_then(|s| s.battleStartRemainingTurn.as_ref()).and_then(|l| nth(l, lv - 1));
            if let Some(t) = start.filter(|t| *t > 0) {
                info.chargeTurn = t;
            }
            if let Some(r) = &psvt.skillRankUp {
                let ids = skill.and_then(|s| r.get(&s.base.id)).map_or(&[][..], |l| l);
                info.rankUps = Some(ids.iter().map(|id| game().skill(*id)).collect());
            }
            s.skills.push(info);
        }
        for cc in &p.commandCodes {
            let l = cc.iter().flat_map(|c| &c.skills);
            s.commandCodeSkills.push(l.map(|x| SkillInfo::new(Some(x.base), SkillInfoType::commandCode, -1, 1)).collect());
        }
        s
    }

    pub fn enemy(&self) -> &'static Enemy {
        some(self.niceEnemy, "niceEnemy")
    }
    pub fn nice_svt(&self) -> &'static Servant {
        some(self.niceSvt, "niceSvt")
    }
    pub fn player(&self) -> &Player {
        some(self.player.as_deref(), "playerSvtData")
    }
    pub fn limit_count(&self) -> i64 {
        if self.isPlayer { self.playerLimitCount } else { self.enemy().limitCount }
    }
    pub fn td_lv(&self) -> i64 {
        clamp(if self.isPlayer { self.player().tdLv } else { self.enemy().npLv }, 0, 5)
    }
    pub fn atk(&self) -> i64 {
        let n = if !self.isPlayer { 0 } else if self.isGrandSvt { 3 } else { 1 };
        self.baseAtk + self.equips[..n].iter().flatten().map(Equip::atk).sum::<i64>()
    }
    pub fn original_class_id(&self) -> i64 {
        if self.isPlayer { self.nice_svt().classId } else { self.enemy().svt.classId }
    }
    pub fn base_class_id(&self) -> i64 {
        let c = self.original_class_id();
        grand_detail(c).filter(|_| self.isGrandSvt).map_or(c, |g| g.grandClassId)
    }
    pub fn defence_np_gain(&self) -> i64 {
        match self.playerTd {
            Some(t) if self.isPlayer => at(&t.npGain.defence, self.player().tdLv - 1),
            _ => 0,
        }
    }
    pub fn death_rate(&self) -> i64 {
        if self.isPlayer { self.nice_svt().instantDeathChance } else { self.enemy().deathRate }
    }
    pub fn is_support(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.support.is_support())
    }
    pub fn base_td(&self) -> Option<&'static Td> {
        if self.isPlayer { self.playerTd } else { self.enemy().np }
    }

    /// `getBasicSvtTraits`
    pub fn basic_traits(&self) -> Vec<i64> {
        let mut r: Vec<i64> = vec![];
        let limit = self.limit_count();
        if let Some(e) = self.niceEnemy {
            add_unique(&mut r, &e.traits);
        } else if let Some(s) = self.niceSvt {
            add_unique(&mut r, s.individuality2.all(limit).filter(|l| !l.is_empty()).unwrap_or(&s.traits));
            for a in &s.traitAdd {
                if a.eventId != 0 && Some(a.eventId) != self.eventId {
                    continue;
                }
                if a.limitCount < 0 || a.limitCount == limit || s.costume_by_key(limit).is_some_and(|c| c.0 == a.limitCount) {
                    add_unique(&mut r, &a.traits);
                }
            }
        }
        if let Some(s) = self.niceSvt {
            if let Some(a) = s.addAttribute.all(limit).filter(|a| **a != ServantSubAttribute::default_) {
                let old = s.attribute.trait_id();
                r.retain(|t| Some(*t) != old);
                if let Some(t) = a.trait_id() {
                    add_unique(&mut r, &[t]);
                }
            }
        }
        let c = &game().consts;
        if self.is_support() {
            add_unique(&mut r, &[c.individualityIsSupport]);
        }
        if self.isPlayer {
            add_unique(&mut r, &[c.individualityIsPlayer]);
            if let Some(g) = grand_detail(self.original_class_id()).filter(|_| self.isGrandSvt) {
                add_unique(&mut r, &g.adjustIndividuality);
            }
        }
        r
    }

    pub fn loss_hp(&mut self, loss: i64, lethal: bool) {
        let prev = self.hp;
        self.hp -= loss;
        if prev > 0 && self.hp <= 0 && !lethal {
            self.hp = 1;
        }
    }
    pub fn change_np_line(&mut self, d: i64) {
        if !self.isPlayer {
            self.npLineCount = clamp(self.npLineCount + d, 0, self.enemy().chargeTurn);
        }
    }
    pub fn change_np(&mut self, d: i64) {
        if !self.isPlayer || self.playerTd.is_none() {
            return;
        }
        let full = game().consts.fullTdPoint;
        let cap = full * match self.player().tdLv { 1 => 1, x if x < 5 => 2, _ => 3 };
        self.np = clamp(self.np + d, 0, cap);
        if d > 0 && self.np >= NP_PITY {
            self.np = self.np.max(full);
        }
    }
    pub fn is_np_full(&self) -> bool {
        if self.isPlayer {
            self.np >= game().consts.fullTdPoint
        } else {
            let c = self.enemy().chargeTurn;
            self.npLineCount >= c && c != 0
        }
    }
    pub fn reset_last_hits(&mut self) {
        self.lastHitBy = None;
        self.lastHitByCard = None;
        self.lastHitByFunc = None;
    }
    /// `getRevengeTargetUniqueId`
    pub fn revenge_target(&self) -> i64 {
        self.actionHistory.iter().rev().find(|h| h.from != self.uniqueId).map_or(-1, |h| h.from)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SelfTraits {
    Buffs,
    CardBuffs,
    Card,
    CardIfAttack,
    Add,
    Np,
    Other,
}

fn self_group(a: BuffAction) -> SelfTraits {
    use BuffAction::*;
    match a {
        avoidanceIndividuality
        | specialInvincible
        | invincible
        | avoidance
        | avoidanceAttackDeathDamage
        | avoidInstantdeath
        | commandDef
        | defencePierce
        | defence
        | damageDef
        | criticalDamageDef
        | npdamageDef
        | specialdefence
        | receiveDamagePierce
        | receiveDamage
        | specialReceiveDamage
        | commandNpDef
        | commandStarDef
        | criticalStarDamageTaken
        | avoidState
        | resistanceState
        | toleranceSubstate
        | resistInstantdeath
        | nonresistInstantdeath
        | resistanceDelayNpturn
        | chagetd
        | guts
        | functionGuts
        | overwriteDamageDef
        | buffConvert => SelfTraits::Buffs,
        functionCommandcodeattackBefore
        | functionCommandcodeattackBeforeMainOnly
        | functionCommandattackBefore
        | functionCommandattackBeforeMainOnly
        | functionAttackBefore
        | functionAttackBeforeMainOnly
        | functionCommandcodeattackAfter
        | functionCommandcodeattackAfterMainOnly
        | functionCommandattackAfter
        | functionCommandattackAfterMainOnly
        | functionAttackAfter
        | functionAttackAfterMainOnly
        | functionDeadattack
        | functionConfirmCommand
        | functionComboStart
        | functionComboEnd
        | pierceDefence
        | pierceSubdamage
        | pierceInvincible
        | breakAvoidance
        | commandAtk
        | atk
        | criticalDamage
        | npdamage
        | damageSpecial
        | givenDamage
        | damage
        | damageIndividuality
        | damageIndividualityActiveonly
        | damageEventPoint
        | commandNpAtk
        | commandStarAtk
        | grantInstantdeath
        | multiattack => SelfTraits::CardBuffs,
        donotActCommandtype
        | donotNobleCondMismatch => SelfTraits::Card,
        dropNp
        | criticalPoint => SelfTraits::CardIfAttack,
        grantState
        | grantSubstate
        | avoidFunctionExecuteSelf
        | overwriteBuffUseRate
        | changeBuffUseRate => SelfTraits::Add,
        functionDamage
        | functionReflection
        | functionDead
        | functionEntry
        | functionWavestart
        | functionSelfturnstart
        | functionSelfturnend
        | functionSelfturnprogress
        | donotAct
        | donotNoble
        | donotSkill
        | donotRecovery
        | donotReplace
        | giveGainHp
        | gainHp
        | masterSkillValueUp
        | turnvalNp
        | turnendHpRegain
        | turnendStar
        | turnendNp
        | gutsHp
        | functionFieldIndividualityChanged
        | shortenSkillAfterUseSkill
        | functionSkillBefore
        | functionSkillAfter
        | functionSkillTargetedBefore
        | functionedFunction
        | functionTreasureDeviceBefore
        | functionTreasureDeviceAfter
        | functionTreasureDeviceAfterMainOnly => SelfTraits::Np,
        _ => SelfTraits::Other,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum OppTraits {
    Buffs,
    BuffsOnly,
    ActiveOnly,
    EventPoint,
    Add,
    CardBuffs,
    CardIfAttack,
    Empty,
    Other,
}

fn opp_group(a: BuffAction) -> OppTraits {
    use BuffAction::*;
    match a {
        functionCommandcodeattackBefore
        | functionCommandcodeattackBeforeMainOnly
        | functionCommandattackBefore
        | functionCommandattackBeforeMainOnly
        | functionAttackBefore
        | functionAttackBeforeMainOnly
        | functionCommandcodeattackAfter
        | functionCommandcodeattackAfterMainOnly
        | functionCommandattackAfter
        | functionCommandattackAfterMainOnly
        | functionAttackAfter
        | functionAttackAfterMainOnly
        | functionDeadattack
        | functionComboStart
        | functionComboEnd
        | commandAtk
        | atk
        | criticalDamage
        | npdamage
        | damageSpecial
        | givenDamage
        | damage
        | commandNpAtk
        | commandStarAtk
        | pierceDefence
        | pierceSubdamage
        | pierceInvincible
        | breakAvoidance
        | avoidInstantdeath
        | giveGainHp
        | resistInstantdeath
        | nonresistInstantdeath
        | resistanceDelayNpturn
        | grantInstantdeath
        | grantState
        | grantSubstate
        | multiattack
        | functionGuts
        | buffConvert => OppTraits::Buffs,
        damageIndividuality => OppTraits::BuffsOnly,
        damageIndividualityActiveonly => OppTraits::ActiveOnly,
        damageEventPoint => OppTraits::EventPoint,
        avoidState
        | resistanceState
        | toleranceSubstate
        | guts => OppTraits::Add,
        functionDamage
        | avoidanceIndividuality
        | specialInvincible
        | invincible
        | avoidance
        | avoidanceAttackDeathDamage
        | commandDef
        | defencePierce
        | defence
        | damageDef
        | criticalDamageDef
        | npdamageDef
        | specialdefence
        | receiveDamagePierce
        | receiveDamage
        | specialReceiveDamage
        | commandNpDef
        | commandStarDef
        | criticalStarDamageTaken
        | overwriteDamageDef => OppTraits::CardBuffs,
        dropNp
        | criticalPoint => OppTraits::CardIfAttack,
        functionReflection
        | functionDead
        | functionEntry
        | functionWavestart
        | functionSelfturnstart
        | functionSelfturnend
        | functionSelfturnprogress
        | avoidFunctionExecuteSelf
        | donotAct
        | donotActCommandtype
        | donotNoble
        | donotNobleCondMismatch
        | donotSkill
        | donotReplace
        | donotRecovery
        | gainHp
        | masterSkillValueUp
        | chagetd
        | turnvalNp
        | turnendHpRegain
        | turnendStar
        | turnendNp
        | gutsHp
        | functionFieldIndividualityChanged
        | functionConfirmCommand
        | shortenSkillAfterUseSkill
        | functionSkillBefore
        | functionSkillAfter
        | functionTreasureDeviceBefore
        | functionTreasureDeviceAfter
        | functionTreasureDeviceAfterMainOnly
        | functionSkillTargetedBefore
        | functionedFunction => OppTraits::Empty,
        _ => OppTraits::Other,
    }
}

impl Battle {
    // ------------------------------------------------------------ plain values

    /// `getMaxHpBuffValue`
    fn max_hp_buff(&self, s: Sid, percent: bool) -> i64 {
        use BuffAction::*;
        let actions = if percent { [maxhpRate, baseHpRate] } else { [maxhpValue, baseHpValue] };
        let mut result = 0;
        let mut traits = None;
        for a in actions {
            let Some(i) = game().action(a) else { continue };
            let mut sum = Sum::default();
            for b in self.per_action(self.valid_iter(s, Order::PassiveFirst), a) {
                let t = traits.get_or_insert_with(|| self.get_traits(s, &[]));
                if self.buff_active_no_roll(b, t, BuffCheck { no_battle: true, ..Default::default() }) {
                    self.set_used(b, s, false);
                    sum.add(i, self.buffs[b].buff, self.buff_value(b, s, None, false));
                }
            }
            result += sum.cap(i);
        }
        result
    }
    pub fn max_hp(&self, s: Sid) -> i64 {
        let base = self.svts[s]._maxHp;
        let add = self.max_hp_buff(s, false);
        let pct = to_int(to_mod(self.max_hp_buff(s, true) * base));
        (base + add + pct).max(1)
    }
    pub fn rarity(&self, s: Sid) -> i64 {
        let v = &self.svts[s];
        if !v.isPlayer {
            return v.enemy().svt.rarity;
        }
        let n = v.nice_svt();
        n.ascended_int(v.limit_count(), &n.overwriteRarity).unwrap_or(n.rarity)
    }
    pub fn logical_class_id(&self, s: Sid) -> i64 {
        let l = self.per_action(self.valid_iter(s, Order::ActiveFirst), BuffAction::overwriteBattleclass);
        let p = l.into_iter().rev().map(|b| self.buffs[b].param).find(|p| *p != 0);
        p.unwrap_or_else(|| self.svts[s].base_class_id())
    }
    pub fn attribute(&self, s: Sid) -> ServantSubAttribute {
        let l = self.per_action(self.valid_iter(s, Order::ActiveFirst), BuffAction::overwriteSubattribute);
        let v = l.first().and_then(|b| self.buffs[*b].vals.Value);
        match v.and_then(ServantSubAttribute::from_value) {
            Some(a) if a != ServantSubAttribute::default_ => a,
            _ => {
                let v = &self.svts[s];
                if v.isPlayer { v.nice_svt().get_attribute(v.limit_count()) } else { v.enemy().svt.attribute }
            }
        }
    }
    pub fn refresh_battle_point_max(&mut self, s: Sid) {
        for id in self.svts[s].curBattlePoints.keys().copied().collect::<Vec<_>>() {
            let max = self.battle_point_max(s, id);
            let e = self.svts[s].curBattlePoints.get_mut(&id).unwrap();
            e.1 = max;
            if let Some(m) = max {
                e.0 = clamp(e.0, 0, m);
            }
        }
    }

    // ------------------------------------------------------------ setup

    pub fn load_ai(&mut self, s: Sid) {
        let old = &self.svts[s].ai;
        // A break changes the AI, not the enemy.
        let (total, since) = if old.since > 0 { (old.total, old.since) } else { (0, self.totalTurnCount + (self.turnCount == 0) as i64) };
        self.svts[s].ai = SvtAi { total, since, ..SvtAi::new(self.svts[s].niceEnemy.map_or(0, |e| e.aiId)) };
        if self.options.simulateAi {
            self.fetch_svt_ai(s);
        }
    }

    pub fn init_script(&mut self, s: Sid) {
        self.load_ai(s);
        let Some(e) = self.svts[s].niceEnemy else { return };
        let len = e.shift.as_ref().map_or(0, |l| l.len() as i64);
        if len == 0 {
            return;
        }
        let v = &mut self.svts[s];
        let pos = e.shiftPosition.unwrap_or(-1);
        if pos >= 0 {
            v.shiftDeckIndex = pos;
            v.shiftLowLimit = clamp(pos + 1, 0, len - 1);
        }
        let brk = e.dispBreakShift.unwrap_or(0);
        if brk > 0 {
            v.shiftDeckIndex += brk;
        }
        v.shiftDeckIndex = clamp(v.shiftDeckIndex, -1, len - 1);
        if brk > 0 || pos >= 0 {
            v.shiftDeckIndex -= 1;
            self.shift(s);
        }
    }

    fn player_class_passives(&mut self, s: Sid, svt: &'static Servant) -> Vec<&'static Skill> {
        match svt.ascended(self.svts[s].limit_count(), &svt.overwriteClassPassive, |l| l.is_empty()) {
            None => svt.classPassive.iter().map(|s| s.base).collect(),
            Some(ids) => ids.iter().filter_map(|id| self.load_skill(*id)).collect(),
        }
    }

    fn passive(&mut self, s: Sid, skill: Option<&'static Skill>, ty: SkillInfoType, lv: i64) {
        self.use_loose(skill, ty, lv, Use { activator: Some(s), ..Use::default() });
    }

    pub fn activate_class_passive(&mut self, s: Sid) {
        let is_player = self.svts[s].isPlayer;
        let passives = if is_player {
            let n = self.svts[s].nice_svt();
            self.player_class_passives(s, n)
        } else {
            self.svts[s].enemy().classPassive.clone()
        };
        for p in passives {
            self.passive(s, Some(p), SkillInfoType::svtClassPassive, 0);
        }
        if !is_player {
            let e = self.svts[s].enemy();
            for (i, p) in e.addPassive.iter().enumerate() {
                let lv = nth(&e.addPassiveLvs, i as i64).unwrap_or(p.max_lv());
                self.passive(s, Some(p), SkillInfoType::svtOtherPassive, lv);
            }
            return;
        }
        let p = self.svts[s].player.clone().unwrap();
        for (i, a) in p.svt.appendPassive.iter().enumerate() {
            let lv = nth(&p.appendLvs, i as i64).unwrap_or(0);
            if lv > 0 {
                self.passive(s, Some(a.2.base), SkillInfoType::svtOtherPassive, lv);
            }
        }
    }

    pub fn activate_class_board(&mut self, s: Sid) {
        let Some(p) = self.svts[s].player.clone() else { return };
        let class = self.svts[s].nice_svt().classId;
        let mut boards = vec![(Some(class), &p.board.squares)];
        if self.isUseGrandBoard && self.svts[s].isGrandSvt {
            boards.push((grand_detail(class).map(|g| g.grandClassId), &p.board.grandSquares));
        }
        for (class, squares) in boards {
            if let Some(k) = class.and_then(board::of_class).and_then(|b| b.to_skill(squares)) {
                self.passive(s, Some(k), SkillInfoType::classBoardSkill, 0);
            }
        }
    }

    pub fn activate_equip(&mut self, s: Sid) {
        let e = self.svts[s].equips;
        self.activate_ce(s, e[0]);
        if self.isUseGrandBoard && self.svts[s].isPlayer && self.svts[s].isGrandSvt {
            if self.svts[s].player().board.grandBondEquipSkillChange && e[1].is_some() {
                let k = self.load_skill(game().consts.grandFriendshipEquipSkillId);
                self.passive(s, k, SkillInfoType::svtEquip, 0);
            } else {
                self.activate_ce(s, e[1]);
            }
            self.activate_ce(s, e[2]);
        }
    }

    /// `BattleCEData.activateCE`
    fn activate_ce(&mut self, s: Sid, e: Option<Equip>) {
        let Some(e) = e else { return };
        for (num, skills) in board::activated_skills(e.ce, e.limitBreak) {
            if self.quest.hasLvPointBuff && num > 1 {
                let event = self.quest.eventId;
                let group = event.and_then(|e| board::point_buff_group(e, num));
                let lv = group.and_then(|g| self.options.pointBuffs.get(&g)).map_or(0, |p| p.lv);
                let l: Vec<_> = skills
                    .into_iter()
                    .filter(|k| k.functions.iter().any(|f| f.groupEventIds.iter().any(|g| Some(*g) == event)))
                    .collect();
                if lv > 0 && !l.is_empty() {
                    let k = l[(lv as usize).min(l.len()) - 1];
                    self.passive(s, Some(k), SkillInfoType::svtEquip, 0);
                }
            } else {
                for k in skills {
                    self.passive(s, Some(k), SkillInfoType::svtEquip, 0);
                }
            }
        }
    }

    pub fn activate_extra_passive(&mut self, s: Sid) {
        let Some(p) = self.svts[s].player.clone() else { return };
        let mut used: Vec<i64> = p.customPassives.iter().map(|k| k.0.id).collect();
        for k in p.active_extra_passives(&self.quest) {
            if p.disabledExtraSkills.contains(&k.id) || used.contains(&k.id) {
                continue;
            }
            used.push(k.id);
            self.passive(s, Some(k), SkillInfoType::svtOtherPassive, 0);
        }
        for id in &p.allowedExtraSkills {
            if used.contains(id) {
                continue;
            }
            used.push(*id);
            let k = self.load_skill(*id);
            self.passive(s, k, SkillInfoType::svtOtherPassive, 0);
        }
    }

    pub fn activate_additional_passive(&mut self, s: Sid) {
        let Some(p) = self.svts[s].player.clone() else { return };
        for (k, lv) in &p.customPassives {
            self.passive(s, Some(k), SkillInfoType::svtOtherPassive, *lv);
        }
    }

    // ------------------------------------------------------------ HP effects of buffs

    /// Sum of base HP that `buffs` gave.
    fn base_hp_of(&self, s: Sid, buffs: &[Bid]) -> i64 {
        let g = game();
        let mut lose = 0;
        for &b in buffs {
            let x = &self.buffs[b];
            let v = x.vals.Value.unwrap_or(0);
            if g.check_plus(BuffAction::baseHpValue, x.buff.ty) {
                lose += v;
            } else if g.check_plus(BuffAction::baseHpRate, x.buff.ty) {
                lose += to_int(to_mod(self.svts[s]._maxHp * v));
            }
        }
        lose
    }
    fn lose_base_hp(&mut self, s: Sid, buffs: &[Bid], acting: bool) {
        if self.svts[s].hp <= 0 {
            return;
        }
        let l: Vec<Bid> = buffs.iter().copied().filter(|b| self.buffs[*b].check_act() == acting).collect();
        let lose = self.base_hp_of(s, &l);
        if lose > 0 {
            self.svts[s].loss_hp(lose, false);
        }
        let max = self.max_hp(s);
        self.svts[s].hp = clamp(self.svts[s].hp, 1, max);
    }
    pub fn post_add_state(&mut self, s: Sid, b: Bid, v: &DataVals) {
        if !self.buffs[b].check_act() {
            return;
        }
        let g = game();
        let ty = self.buffs[b].buff.ty;
        use BuffAction::*;
        if self.svts[s].hp > 0 {
            let any = |l: [BuffAction; 2], f: fn(&GameData, BuffAction, BuffType) -> bool| l.into_iter().any(|a| f(g, a, ty));
            let value = || some(v.Value, "Value");
            let base = self.svts[s]._maxHp;
            if any([maxhpValue, baseHpValue], GameData::check_plus) {
                self.gain_hp(s, value());
            } else if any([maxhpValue, baseHpValue], GameData::check_minus) {
                self.svts[s].loss_hp(value(), false);
            } else if any([maxhpRate, baseHpRate], GameData::check_plus) {
                self.gain_hp(s, to_int(to_mod(base * value())));
            } else if any([maxhpRate, baseHpRate], GameData::check_minus) {
                self.svts[s].loss_hp(to_int(to_mod(base * value())), false);
            }
        } else if g.check_plus(functionReflection, ty) {
            self.svts[s].accumulationDamage = 0;
        }
    }
    pub fn post_sub_state(&mut self, s: Sid, buffs: &[Bid]) {
        self.lose_base_hp(s, buffs, true);
    }
    pub fn gain_hp(&mut self, s: Sid, gain: i64) {
        self.set_hp(s, self.svts[s].hp + gain);
    }
    pub fn set_hp(&mut self, s: Sid, hp: i64) {
        self.svts[s].hp = hp.min(self.max_hp(s));
    }
    pub fn heal(&mut self, s: Sid, heal: i64) {
        if !self.has_no_roll(s, BuffAction::donotRecovery, Ask::default()) && heal >= 0 {
            self.gain_hp(s, heal);
        }
    }
    pub fn proc_accumulation(&mut self, s: Sid, previous: i64) {
        let v = &self.svts[s];
        let min = (v.shiftDeckIndex < v.shiftNpcIds.len() as i64 - 1) as i64;
        let sum = v.accumulationDamage + previous.max(min) - v.hp.max(min);
        self.svts[s].accumulationDamage = clamp(sum, 0, self.max_hp(s));
    }

    // ------------------------------------------------------------ cards

    pub fn card(&self, s: Sid, ty: i64, detail: &'static CardDetail) -> Card {
        Card {
            cardType: ty,
            hits: &detail.hitsDistribution,
            attackType: detail.attackType,
            detail: Some(detail),
            cardIndex: -1,
            cardStrengthen: 0,
            npGain: self.np_gain(s, ty),
            base_traits: card_info(ty, None).individuality.clone(),
            isTD: false,
            critical: false,
            td: None,
            counterVals: None,
            chainType: Chain::None,
        }
    }
    fn td_card(td: Option<&'static Td>, npGain: i64) -> Card {
        let all = td.is_some_and(|t| t.damage_type() == TdEffectFlag::attackEnemyAll);
        Card {
            cardType: td.map_or(0, |t| t.card),
            hits: td.map_or(&[100], |t| &t.damage),
            attackType: if all { CommandCardAttackType::all } else { CommandCardAttackType::one },
            detail: None,
            cardIndex: -1,
            cardStrengthen: 0,
            npGain,
            base_traits: td.map(|t| t.get_individuality()).unwrap_or_default(),
            isTD: true,
            critical: false,
            td,
            counterVals: None,
            chainType: Chain::None,
        }
    }

    pub fn get_cards(&self, s: Sid) -> Vec<Card> {
        let v = &self.svts[s];
        if !v.isPlayer {
            return vec![];
        }
        let n = v.nice_svt();
        let detail = |c: i64| n.cardDetails.iter().find(|d| d.0 == c).map(|d| d.1);
        let mut cards: Vec<i64> = n.cards.iter().copied().filter(|c| detail(*c).is_some()).collect();
        let change = self.per_action(self.valid_iter(s, Order::PassiveFirst), BuffAction::changeCommandCardType).first().map(|b| self.buffs[*b].param);
        if cards.is_empty() {
            for c in [10, 11] {
                if detail(c).is_some() {
                    cards.extend([c; 3]);
                }
            }
        }
        let mut out = vec![];
        for (i, c) in cards.iter().enumerate() {
            let in_deck = n.cards.get(i) == Some(c);
            let ty = self.overwrite_card_type(s, change.unwrap_or(*c));
            let Some(d) = detail(ty) else { continue };
            let mut card = self.card(s, ty, d);
            card.cardIndex = i as i64;
            card.critical = ty == 11;
            if in_deck {
                card.cardStrengthen = nth(&v.player().cardStrengthens, i as i64).unwrap_or(0);
            }
            out.push(card);
        }
        out
    }

    pub fn get_np_card(&self, s: Sid) -> Option<Card> {
        let v = &self.svts[s];
        if !v.isPlayer {
            return v.forcedNp.or(v.enemy().np).map(|t| Battle::td_card(Some(t), 0));
        }
        let td = self.current_np(s);
        Some(Battle::td_card(td, td.map_or(0, |t| at(&t.npGain.np, v.player().tdLv - 1))))
    }

    pub fn get_counter_card(&self, s: Sid) -> Option<Card> {
        let b = self.valid_buffs(s).into_iter().rev().find(|b| self.buffs[*b].vals.CounterId.is_some())?;
        let (v, vals) = (&self.svts[s], self.buffs[b].vals);
        let id = vals.CounterId.unwrap_or(0);
        let mut card = if vals.isUseTreasureDevice {
            let td = v.niceSvt.and_then(|n| n.noblePhantasms.iter().copied().find(|t| t.id == id)).or_else(|| load_td(id))?;
            if !v.isPlayer {
                return None;
            }
            Battle::td_card(Some(td), at(&td.npGain.np, vals.CounterLv.unwrap_or(1) - 1))
        } else if vals.isUseAttack {
            self.card(s, id, v.niceSvt?.cardDetails.iter().find(|d| d.0 == id)?.1)
        } else {
            return None;
        };
        card.counterVals = Some(vals);
        Some(card)
    }

    pub fn get_extra_card(&self, s: Sid) -> Option<Card> {
        let v = &self.svts[s];
        if !v.isPlayer {
            return None;
        }
        let ty = self.overwrite_card_type(s, EXTRA);
        let d = v.nice_svt().cardDetails.iter().find(|d| d.0 == ty)?.1;
        Some(self.card(s, ty, d))
    }

    /// `checkOverwriteSvtCardType`
    fn overwrite_card_type(&self, s: Sid, ty: i64) -> i64 {
        let Some(&b) = self.per_action(self.valid_iter(s, Order::PassiveFirst), BuffAction::overwriteSvtCardType).last() else { return ty };
        let traits = self.get_traits(s, &card_info(ty, None).individuality);
        if self.buff_active_no_roll(b, &traits, BuffCheck { no_battle: true, ..Default::default() }) { self.buffs[b].param } else { ty }
    }

    fn np_gain(&self, s: Sid, ty: i64) -> i64 {
        if !self.svts[s].isPlayer {
            return 0;
        }
        let Some(t) = self.current_np(s) else { return 0 };
        let l = if is_arts(ty) {
            &t.npGain.arts
        } else if is_buster(ty) {
            &t.npGain.buster
        } else if is_quick(ty) {
            &t.npGain.quick
        } else if is_extra(ty) {
            &t.npGain.extra
        } else {
            return 0;
        };
        at(l, self.svts[s].player().tdLv - 1)
    }

    // ------------------------------------------------------------ traits

    /// `getTraits(addTraits: add)`
    pub fn get_traits(&self, s: Sid, add: &[i64]) -> Vec<i64> {
        self.traits_of(s, add, true)
    }
    pub fn traits_of(&self, s: Sid, add: &[i64], np: bool) -> Vec<i64> {
        let mut all = self.svts[s].basic_traits();
        all.extend(add);
        let mut remove = vec![];
        for b in self.valid_iter(s, Order::PassiveFirst) {
            let x = &self.buffs[b];
            match x.buff.ty {
                BuffType::addIndividuality => all.push(x.param),
                BuffType::subIndividuality => remove.push(x.param),
                _ => {}
            }
        }
        let (logical, base) = (self.logical_class_id(s), self.svts[s].base_class_id());
        if logical != base {
            let is_servant = all.contains(&TRAIT_SERVANT);
            let ids = |c: i64| {
                game().classInfo.get(&c).map(|i| {
                    let mut l = vec![i.individuality];
                    if is_servant {
                        l.extend(&i.relationSvtIndividuality);
                    }
                    l
                })
            };
            if let Some(l) = ids(base) {
                all.retain(|t| !l.contains(t));
            }
            all.extend(ids(logical).into_iter().flatten());
        }
        if np {
            if let Some(t) = self.current_np(s) {
                all.extend(t.np_effect_indiv());
            }
        }
        if !remove.is_empty() {
            all.retain(|t| !remove.contains(t));
        }
        all
    }

    /// `getBuffTraits`
    pub fn buff_traits(&self, s: Sid, active_only: bool, ignore_unreleasable: bool, include_ignored: bool) -> Vec<i64> {
        let mut r = vec![];
        for b in self.buffs_with_traits(s, &[], active_only, ignore_unreleasable, include_ignored) {
            r.extend(&self.buffs[b].buff.vals);
            r.extend(self.buffs[b].vals.get_add_individuality());
        }
        r
    }
    pub fn buffs_with_traits(&self, s: Sid, traits: &[i64], active_only: bool, ignore_unreleasable: bool, include_ignored: bool) -> Vec<Bid> {
        let l = &self.svts[s].buffs;
        let (passive, code): (&[Bid], &[Bid]) = if active_only { (&[], &[]) } else { (&l.passive, &l.commandCode) };
        self.acting(passive)
            .chain(self.acting(&l.active))
            .chain(self.acting(code))
            .filter(|b| {
                let x = &self.buffs[*b];
                !(x.vals.isIgnoreIndividuality && !include_ignored)
                    && !(ignore_unreleasable && x.irremovable())
                    && (traits.is_empty() || indiv::check_partial(Some(&x.traits()), Some(traits)))
            })
            .collect()
    }
    /// `countBuffWithTrait(..) + countTrait(..)` use these two.
    pub fn count_trait(&self, s: Sid, traits: &[i64]) -> i64 {
        indiv::count_any(&self.get_traits(s, &[]), traits)
    }

    /// `fetchSelfTraits`
    fn self_traits(&self, a: BuffAction, b: Bid, s: Sid, card: Option<&Card>, defend: bool, add: Option<&[i64]>) -> Vec<i64> {
        let active_only = self.buffs[b].buff.script.IndvAddBuffPassive != Some(1);
        let mut extra = vec![];
        let of_card = || card.map(|c| c.traits()).unwrap_or_default();
        match self_group(a) {
            SelfTraits::Buffs => extra = self.buff_traits(s, active_only, false, false),
            SelfTraits::CardBuffs => {
                extra = of_card();
                add_all(&mut extra, self.buff_traits(s, active_only, false, false));
            }
            SelfTraits::Card => extra = of_card(),
            SelfTraits::CardIfAttack if !defend => extra = of_card(),
            SelfTraits::CardIfAttack => {}
            SelfTraits::Add => extra.extend(add.unwrap_or(&[])),
            SelfTraits::Np => extra = self.current_np(s).map(|t| t.get_individuality()).unwrap_or_default(),
            SelfTraits::Other => extra = self.buff_traits(s, false, false, false),
        }
        self.get_traits(s, &extra)
    }

    /// `fetchOpponentTraits`; `defend` is `isAttack: false` as given to this function.
    #[allow(clippy::too_many_arguments)]
    fn opp_traits(
        &self,
        a: BuffAction,
        b: Bid,
        opp: Option<Sid>,
        me: Option<Sid>,
        card: Option<&Card>,
        defend: bool,
        add: Option<&[i64]>,
    ) -> Option<Vec<i64>> {
        let x = &self.buffs[b];
        let active_only = x.buff.script.IndvAddBuffPassive != Some(1);
        let of_card = || card.map(|c| c.traits());
        let mut r = match opp_group(a) {
            OppTraits::Buffs => opp.map(|o| self.get_traits(o, &self.buff_traits(o, active_only, false, false))),
            OppTraits::BuffsOnly => opp.map(|o| self.buff_traits(o, false, false, false)),
            OppTraits::ActiveOnly => opp.map(|o| self.buff_traits(o, true, x.vals.isIgnoreIndivUnreleaseable, false)),
            OppTraits::EventPoint => opp.map(|o| self.buff_traits(o, true, false, false)),
            OppTraits::Add => opp.map(|o| self.get_traits(o, add.unwrap_or(&[]))).or_else(|| add.map(|a| a.to_vec())),
            OppTraits::CardBuffs => opp
                .map(|o| {
                    let mut extra = of_card().unwrap_or_default();
                    add_all(&mut extra, self.buff_traits(o, active_only, false, false));
                    self.get_traits(o, &extra)
                })
                .or_else(of_card),
            OppTraits::CardIfAttack => opp.map(|o| {
                let extra = if defend { None } else { of_card() };
                self.get_traits(o, &extra.unwrap_or_default())
            }),
            OppTraits::Empty => Some(vec![]),
            OppTraits::Other => Some(opp.map(|o| self.get_traits(o, &self.buff_traits(o, false, false, false))).unwrap_or_default()),
        };
        if let (Some(m), Some(o)) = (me, opp) {
            if self.svts[m].lastHitBy.is_some_and(|h| self.svts[h].uniqueId == self.svts[o].uniqueId) {
                r.get_or_insert_with(Vec::new).push(game().consts.lastAttackToSelfIndividuality);
            }
        }
        r
    }

    // ------------------------------------------------------------ shifts and transforms

    pub fn has_next_shift(&self, s: Sid) -> bool {
        self.enemy_shift(s, self.svts[s].shiftDeckIndex + 1).is_some()
    }
    fn enemy_shift(&self, s: Sid, to: i64) -> Option<&'static Enemy> {
        let v = &self.svts[s];
        if v.isPlayer {
            None
        } else if to == -1 {
            v.baseEnemy
        } else {
            let id = nth(&v.shiftNpcIds, to)?;
            self.deck_enemy(DeckType::shift, id)
        }
    }
    /// First enemy of a deck with that npc id.
    pub fn deck_enemy(&self, deck: DeckType, npc: i64) -> Option<&'static Enemy> {
        self.enemy_deck(deck).find(|e| e.npcId == npc)
    }

    fn become_enemy(&mut self, s: Sid, e: &'static Enemy) {
        self.svts[s].niceEnemy = Some(e);
        self.load_ai(s);
        self.svts[s].baseAtk = e.atk;
        self.svts[s]._maxHp = e.hp;
        self.svts[s].hp = self.max_hp(s);
        self.svts[s].level = e.lv;
        self.clear_passive(s);
    }
    fn clear_passive(&mut self, s: Sid) {
        let (u, buffs) = (Some(self.svts[s].uniqueId), &self.buffs);
        self.svts[s].buffs.passive.retain(|b| buffs[*b].activatorUniqueId != u);
    }
    pub fn shift(&mut self, s: Sid) {
        self.svts[s].shiftDeckIndex += 1;
        if let Some(e) = self.enemy_shift(s, self.svts[s].shiftDeckIndex) {
            self.become_enemy(s, e);
        }
    }
    pub fn skill_shift(&mut self, s: Sid, e: &'static Enemy) {
        self.svts[s].shiftDeckIndex += 1;
        self.become_enemy(s, e);
    }
    pub fn change_servant(&mut self, s: Sid, e: &'static Enemy) {
        let v = &mut self.svts[s];
        v.niceEnemy = Some(e);
        v.baseAtk = e.atk;
        v._maxHp = e.hp;
        v.level = e.lv;
        self.clear_passive(s);
        self.load_ai(s);
        self.init_actor_skills(&[s]);
    }

    fn set_skills(&mut self, s: Sid, mut l: Vec<SkillInfo>) {
        for k in &mut l {
            self.nextOid += 1;
            k.oid = self.nextOid;
        }
        self.svts[s].skills = l;
    }

    fn redo_class_passives(&mut self, s: Sid, passives: Vec<&'static Skill>) {
        let u = Some(self.svts[s].uniqueId);
        for a in self.nonnull_all_actors() {
            let buffs = &self.buffs;
            self.svts[a].buffs.passive.retain(|b| {
                !(buffs[*b].skillInfoType == Some(SkillInfoType::svtClassPassive) && buffs[*b].activatorUniqueId == u)
            });
        }
        for p in passives {
            self.use_loose(Some(p), SkillInfoType::svtClassPassive, 0, Use { activator: Some(s), isTransform: true, ..Use::default() });
        }
    }

    pub fn transform_ally(&mut self, s: Sid, t: &'static Servant, v: &DataVals) {
        let id = some(v.Value, "Value");
        self.svts[s].niceSvt = Some(t);
        let limit = v.SetLimitCount;
        if let (Some(l), false) = (limit, v.isUseUserSpecifiedLimitCount) {
            self.svts[s].playerLimitCount = l;
        }
        let hides = game().limit_hides(id, limit);
        let p = self.svts[s].player.clone().unwrap();
        let mut infos = vec![];
        for num in 1..=3 {
            let hidden: Vec<i64> = hides.iter().filter_map(|h| h.activeSkills.get(&num)).flatten().copied().collect();
            let l: Vec<&'static NiceSkill> =
                t.groupedActiveSkills.get(&num).into_iter().flatten().copied().filter(|k| !hidden.contains(&k.id)).collect();
            let old = self.svts[s].skills.iter().find(|k| k.skillNum == num);
            let old_id = old.and_then(|o| o.skill()).map(|k| k.id);
            let old_status = old.and_then(|o| o.strength_status());
            let base = l
                .iter()
                .find(|k| Some(k.id) == old_id)
                .or_else(|| l.iter().rev().find(|k| Some(k.svt.strengthStatus) == old_status))
                // Chaldea compares a skill's priority with itself, so the last one wins.
                .or(l.last())
                .copied();
            let mut info = SkillInfo::nice(base, SkillInfoType::svtSelf, num, nth(&p.skillLvs, num - 1).unwrap_or(1));
            if let Some(o) = old {
                info.chargeTurn = o.chargeTurn;
            }
            infos.push(info);
        }
        self.set_skills(s, infos);

        let cur = self.svts[s].playerTd;
        let hidden: Vec<i64> = hides.iter().flat_map(|h| &h.tds).copied().collect();
        let tds: Vec<&'static Td> = t
            .groupedNoblePhantasms
            .get(&cur.map_or(1, |c| c.svt.num))
            .into_iter()
            .flatten()
            .copied()
            .filter(|t| !hidden.contains(&t.id))
            .collect();
        self.svts[s].playerTd = tds
            .iter()
            .copied()
            .find(|t| Some(t.id) == cur.map(|c| c.id))
            .or_else(|| tds.iter().copied().rev().find(|t| Some(t.svt.strengthStatus) == cur.map(|c| c.svt.strengthStatus)))
            .or_else(|| tds.iter().copied().reduce(|a, b| if a.svt.priority <= b.svt.priority { b } else { a }));

        if self.svts[s].svtId == 600700 {
            return;
        }
        let grand = if self.svts[s].isGrandSvt { 1000 } else { 0 };
        let (atk, hp) = game().growth(t.growthCurve, (t.atkBase, t.atkMax), (t.hpBase, t.hpMax));
        let equips: i64 = self.svts[s].equips.iter().flatten().map(Equip::hp).sum();
        self.svts[s].baseAtk = nth(&atk, p.lv - 1).unwrap_or(0) + p.atkFou + grand;
        self.svts[s]._maxHp = nth(&hp, p.lv - 1).unwrap_or(0) + p.hpFou + grand + equips;
        self.set_hp(s, self.svts[s].hp);
        let passives = self.player_class_passives(s, t);
        self.redo_class_passives(s, passives);
    }

    pub fn transform_enemy(&mut self, s: Sid, e: &'static Enemy) {
        self.svts[s].niceEnemy = Some(e);
        self.set_skills(s, Svt::enemy_skills(e));
        if self.svts[s].svtId == 600700 {
            return;
        }
        self.svts[s].baseAtk = e.atk;
        self.svts[s]._maxHp = e.hp;
        self.set_hp(s, self.svts[s].hp);
        self.redo_class_passives(s, e.classPassive.clone());
    }

    // ------------------------------------------------------------ what a servant can do

    pub fn is_alive(&self, s: Sid, f: Option<&BaseFunc>) -> bool {
        if self.svts[s].hp > 0 || self.has_next_shift(s) {
            return true;
        }
        let add = f.map(|f| f.func_individuality());
        self.has_no_roll(s, BuffAction::guts, Ask { add: add.as_deref(), ..Ask::default() })
    }
    pub fn is_np_sealed(&self, s: Sid) -> bool {
        self.has_no_roll(s, BuffAction::donotNoble, Ask::default()) || {
            let card = self.get_np_card(s);
            self.has_no_roll(s, BuffAction::donotNobleCondMismatch, Ask { card: card.as_ref(), ..Ask::default() })
        }
    }
    pub fn is_skill_sealed(&self, s: Sid, i: i64) -> bool {
        self.skill_info(s, i).is_some() && self.has_no_roll(s, BuffAction::donotSkill, Ask::default())
    }
    pub fn skill_info(&self, s: Sid, i: i64) -> Option<&SkillInfo> {
        self.svts[s].skills.get(usize::try_from(i).ok()?)
    }
    pub fn is_skill_cond_failed(&self, s: Sid, i: i64) -> bool {
        let Some(k) = self.skill_info(s, i) else { return false };
        !self.can_attack(s) || k.skill().is_none() || !self.check_skill_script(Some(s), k.script, k.skill_lv())
    }
    pub fn can_use_skill_ignore_cooldown(&self, s: Sid, i: i64) -> bool {
        self.skill_info(s, i).is_some() && !self.is_skill_sealed(s, i) && !self.is_skill_cond_failed(s, i)
    }
    pub fn can_order_change(&self, s: Sid) -> bool {
        !self.has_no_roll(s, BuffAction::donotReplace, Ask::default())
    }
    pub fn can_attack(&self, s: Sid) -> bool {
        self.svts[s].hp > 0 && !self.has_no_roll(s, BuffAction::donotAct, Ask::default())
    }
    pub fn can_command_card(&self, s: Sid, card: &Card) -> bool {
        self.can_attack(s) && !self.has_no_roll(s, BuffAction::donotActCommandtype, Ask { card: Some(card), ..Ask::default() })
    }
    pub fn can_np(&self, s: Sid) -> bool {
        let Some(card) = self.get_np_card(s) else { return false };
        (self.svts[s].is_np_full() || self.svts[s].forcedNp.is_some()) && self.can_attack(s) && self.can_command_card(s, &card) && !self.is_np_sealed(s)
    }
    pub fn can_select_np(&self, s: Sid) -> bool {
        self.can_np(s)
            && self.current_np(s).is_some_and(|t| {
                !t.functions.is_empty()
                    && (!self.svts[s].isPlayer || self.check_skill_script(Some(s), t.script, self.svts[s].td_lv()))
            })
    }

    /// `getCurrentNP`
    pub fn current_np(&self, s: Sid) -> Option<&'static Td> {
        if self.svts[s].forcedNp.is_some() {
            return self.svts[s].forcedNp;
        }
        let l = &self.svts[s].buffs;
        let info = game().action(BuffAction::tdTypeChange);
        let change = self
            .acting(&l.passive)
            .chain(self.acting(&l.active))
            .chain(self.acting(&l.commandCode))
            .rev()
            .filter(|b| {
                let t = self.buffs[*b].buff.ty;
                info.is_some_and(|i| i.plusTypes.contains(&t) || i.minusTypes.contains(&t))
            })
            .find_map(|b| self.buffs[b].tdTypeChange);
        if change.is_some() {
            return change;
        }
        let td = self.svts[s].base_td();
        let by_point = td.and_then(|t| t.script).and_then(|s| s.tdChangeByBattlePoint.as_ref()).and_then(|l| l.first());
        if let Some((point, phase, np)) = by_point {
            if *phase <= self.battle_point_phase(s, *point) {
                let n = self.svts[s].niceSvt.and_then(|n| n.noblePhantasms.iter().copied().find(|t| t.id == *np));
                return n.or(td);
            }
        }
        td
    }

    // ------------------------------------------------------------ skills and NP

    pub fn activate_skill(&mut self, s: Sid, i: i64) -> bool {
        if self.skill_info(s, i).is_none_or(|k| k.chargeTurn > 0) {
            return false;
        }
        let i = i as usize;
        if !self.use_slot(Slot::Svt(s, i), Use { activator: Some(s), ..Use::default() }) {
            return false;
        }
        let all = self.all_buffs(s, Order::ActiveFirst);
        if self.svts[s].skills.get(i).is_some() {
            let mut shorten = 0;
            for b in self.per_action(all, BuffAction::shortenSkillAfterUseSkill) {
                let x = &mut self.buffs[b];
                if let Some(l) = &mut x.shortenMaxCountEachSkill {
                    let Some(n) = l.get_mut(i) else { throw(format!("ShortenMaxCountEachSkill has no entry {i}")) };
                    if *n <= 0 {
                        continue;
                    }
                    *n -= 1;
                }
                shorten += x.param;
                self.set_used(b, s, true);
            }
            self.svts[s].skills[i].shorten(shorten);
        }
        true
    }

    pub fn activate_command_code(&mut self, s: Sid, card: i64) {
        let Ok(c) = usize::try_from(card) else { return };
        for i in 0..self.svts[s].commandCodeSkills.get(c).map_or(0, |l| l.len()) {
            if self.svts[s].commandCodeSkills[c][i].chargeTurn <= 0 {
                self.use_slot(Slot::Code(s, c, i), Use { activator: Some(s), ..Use::default() });
            }
        }
    }

    pub fn activate_np(&mut self, s: Sid, card: &Card, extra: i64) {
        let Some(td) = self.current_np(s) else { return };
        let is_player = self.svts[s].isPlayer;
        let base = if is_player { self.svts[s].np / game().consts.fullTdPoint } else { 1 };
        let mut up = self.get_buff_value(s, BuffAction::chagetd, Ask::default());
        if is_player {
            up += extra;
        }
        let oc = (base + up).clamp(1, 5);
        let state = Act { overchargeState: Some(oc - 1), ..Act::default() };
        self.activate_buff(s, BuffAction::functionTreasureDeviceBefore, state);

        let v = &mut self.svts[s];
        let consumed = if is_player { v.np } else { v.npLineCount };
        v.np = 0;
        v.npLineCount = 0;
        v.usedNpThisTurn = true;
        let functions = self.update_np_functions(s, td);
        let (ally, enemy) = (self.targeted_ally(Some(s), true), self.targeted_enemy(Some(s), true));
        let lv = self.svts[s].td_lv();
        self.execute_functions(
            functions.as_deref().unwrap_or(&td.functions),
            lv,
            Exec {
                activator: Some(s),
                targetedAlly: ally,
                targetedEnemy: enemy,
                card: Some(card),
                overchargeLvl: oc,
                script: td.script,
                ..Exec::default()
            },
        );
        self.activate_buff(s, BuffAction::functionTreasureDeviceAfter, state);
        self.activate_buff(s, BuffAction::functionTreasureDeviceAfterMainOnly, state);
        for t in self.nonnull_actors() {
            let act = Act { opponent: Some(s), consumedNp: Some(consumed), ..Act::default() };
            self.activate_buff(t, BuffAction::functionTreasureDevicePostAfter, act);
            self.activate_buff(t, BuffAction::functionedFunction, Act { received: true, ..Act::default() });
        }
    }

    /// `updateNpFunctions`; `None` when nothing is replaced.
    fn update_np_functions(&mut self, s: Sid, td: &'static Td) -> Option<Vec<Func>> {
        let mut out: Option<Vec<Func>> = None;
        let all = self.all_buffs(s, Order::ActiveFirst);
        for b in self.per_action(all, BuffAction::functionNpattack) {
            let (i, v) = (self.buffs[b].param, self.buffs[b].vals);
            if i < 0 || i >= td.functions.len() as i64 {
                continue;
            }
            let (Some(id), Some(lv)) = (v.SkillID, v.SkillLV) else { continue };
            let traits = self.get_traits(s, &td.get_individuality());
            if !self.buff_active(b, &traits, BuffCheck::default()) {
                continue;
            }
            let Some(f) = self.load_skill(id).and_then(|k| k.functions.first()) else { continue };
            let Some(val) = nth(f.first(), lv - 1) else { continue };
            let svals = std::array::from_fn(|_| Some(vec![val; 5]));
            out.get_or_insert_with(|| td.functions.clone())[i as usize] = Func { base: f.base, svals };
            self.set_used(b, s, true);
        }
        out
    }

    // ------------------------------------------------------------ buff values

    /// `getAllBuffs`
    pub fn all_buffs(&self, s: Sid, order: Order) -> Vec<Bid> {
        self.all_iter(s, order).collect()
    }
    fn all_iter(&self, s: Sid, order: Order) -> impl Iterator<Item = Bid> + '_ {
        self.valid_iter(s, order).chain(self.field_buffs(self.svts[s].isPlayer))
    }

    /// `getMultiAttackBuffValue`
    pub fn multi_attack(&mut self, s: Sid, card: &Card, opp: Sid) -> Option<i64> {
        let a = BuffAction::multiattack;
        let i = game().action(a)?;
        for b in self.per_action(self.all_iter(s, Order::ActiveFirst), a) {
            let (mine, theirs) = (self.get_traits(s, &card.traits()), self.get_traits(opp, &[]));
            if self.buff_active(b, &mine, BuffCheck { opponent: Some(&theirs), ..Default::default() }) {
                self.set_used(b, s, true);
                let v = self.buff_value(b, s, Some(opp), true);
                return Some(if i.plusTypes.contains(&self.buffs[b].buff.ty) { v } else { -v });
            }
        }
        None
    }

    pub fn get_buff_value(&mut self, s: Sid, a: BuffAction, mut q: Ask) -> i64 {
        let Some(i) = game().action(a) else { return 0 };
        let mut sum = Sum::default();
        for b in self.per_action(self.all_iter(s, Order::ActiveFirst), a) {
            let mine = self.self_traits(a, b, s, q.card, q.defend, q.add);
            let theirs = match q.oppTraits {
                Some(t) => Some(t.to_vec()),
                None => self.opp_traits(a, b, q.opponent, Some(s), q.card, !q.defend, q.add),
            };
            if !self.buff_active(b, &mine, BuffCheck { opponent: theirs.as_deref(), ..Default::default() }) {
                continue;
            }
            let buff = self.buffs[b].buff;
            if q.skipDamage && game().strs.notReduceCountWithNoDamageBuff.contains(&buff.ty.value()) {
                continue;
            }
            self.set_used(b, s, true);
            let mut v = self.scaled_value(s, i, b, q.opponent);
            if i.plusTypes.contains(&buff.ty) {
                if let (Some(g), Some(h)) = (self.buffs[b].vals.ApplyHighestValueInFieldGroup, q.highest.as_deref_mut()) {
                    let e = h.entry(g).or_insert(0);
                    let cur = *e;
                    *e = cur.max(v);
                    v = (v - cur).max(0);
                }
            }
            sum.add(i, buff, v);
        }
        sum.cap(i)
    }

    /// The value of one buff after `plusAction` and `buffRate`.
    fn scaled_value(&mut self, s: Sid, i: &ActionInfo, b: Bid, opp: Option<Sid>) -> i64 {
        let mut v = self.buff_value(b, s, opp, true);
        let traits = self.buffs[b].traits();
        if v > 0 && i.plusAction != BuffAction::none {
            let e = self.buff_value_fixed(s, i.plusAction, &traits, None, opp);
            v = to_int(v as f64 * to_mod(e));
        }
        let rate = self.buff_rate(s, &traits, opp);
        to_int(v as f64 * to_mod(rate))
    }

    /// `getBuffValueFixedTraits`
    pub fn buff_value_fixed(&mut self, s: Sid, a: BuffAction, mine: &[i64], theirs: Option<&[i64]>, opp: Option<Sid>) -> i64 {
        let Some(i) = game().action(a) else { return 0 };
        let mut sum = Sum::default();
        for b in self.per_action(self.all_iter(s, Order::ActiveFirst), a) {
            if self.buff_active(b, mine, BuffCheck { opponent: theirs, ..Default::default() }) {
                self.set_used(b, s, true);
                let v = self.scaled_value(s, i, b, opp);
                sum.add(i, self.buffs[b].buff, v);
            }
        }
        sum.cap(i)
    }

    /// `getBuffRateValue`
    fn buff_rate(&mut self, s: Sid, traits: &[i64], opp: Option<Sid>) -> i64 {
        let a = BuffAction::buffRate;
        let Some(i) = game().action(a) else { return 0 };
        let mut sum = Sum::default();
        for b in self.per_action(self.all_iter(s, Order::ActiveFirst), a) {
            if self.buff_active(b, traits, BuffCheck::default()) {
                self.set_used(b, s, true);
                sum.add(i, self.buffs[b].buff, self.buff_value(b, s, opp, true));
            }
        }
        sum.cap(i)
    }

    /// `getBuffValueForTurnEndHpReduce`
    fn turn_end_hp_reduce(&mut self, s: Sid, for_heal: bool) -> i64 {
        use BuffAction::*;
        let Some(i) = game().action(turnendHpReduce) else { return 0 };
        let (mut fixed, mut preventable) = (0, 0);
        let mut sum = Sum::default();
        let all = self.all_buffs(s, Order::ActiveFirst);
        let prevent = self.per_action(all.iter().copied(), preventDeathByDamage);
        let regain = self.per_action(all.iter().copied(), turnendHpReduceToRegain);
        let mut prevented = vec![];
        for b in self.per_action(all, turnendHpReduce) {
            let traits = self.buffs[b].traits();
            let mut convert = false;
            for &r in &regain {
                if self.buff_active(r, &traits, BuffCheck::default()) {
                    convert = true;
                    self.set_used(r, s, true);
                    break;
                }
            }
            if convert != for_heal {
                continue;
            }
            self.set_used(b, s, true);
            let rate = self.buff_value_fixed(s, funcHpReduce, &traits, None, None);
            let add = self.buff_value_fixed(s, funcHpReduceValue, &traits, None, None);
            let v = to_int(to_mod(rate) * self.buff_value(b, s, None, false) as f64);
            let v = (v + add).max(0);
            let v = to_int(v as f64 * to_mod(self.buff_rate(s, &traits, None)));
            let c = BuffCheck { opponent: Some(&traits), no_battle: true, ..Default::default() };
            match prevent.iter().find(|p| self.buff_active_no_roll(**p, &[], c)) {
                Some(p) => {
                    prevented.push(*p);
                    preventable += v;
                }
                None => fixed += v,
            }
            sum.rates(self.buffs[b].buff);
        }
        sum.total = preventable + fixed;
        let hp = self.svts[s].hp;
        if !for_heal && hp <= sum.total && hp > fixed && preventable > 0 {
            sum.total = hp - 1;
            for p in prevented {
                self.set_used(p, s, true);
            }
        }
        sum.cap(i)
    }

    /// `hasBuffNoProbabilityCheck`
    pub fn has_no_roll(&self, s: Sid, a: BuffAction, q: Ask) -> bool {
        for b in self.per_action(self.valid_iter(s, Order::PassiveFirst), a) {
            let mine = self.self_traits(a, b, s, q.card, false, q.add);
            let theirs = self.opp_traits(a, b, q.opponent, Some(s), q.card, false, q.add);
            if self.buff_active_no_roll(b, &mine, BuffCheck { opponent: theirs.as_deref(), no_battle: true, ..Default::default() }) {
                self.set_used(b, s, false);
                return true;
            }
        }
        false
    }

    pub fn has_buff(&mut self, s: Sid, a: BuffAction, q: Ask) -> bool {
        self.get_buff(s, a, q, true).is_some()
    }

    pub fn get_buff(&mut self, s: Sid, a: BuffAction, q: Ask, use_buff: bool) -> Option<Bid> {
        for b in self.per_action(self.all_iter(s, Order::ActiveFirst), a) {
            let mine = self.self_traits(a, b, s, q.card, false, q.add);
            let theirs = self.opp_traits(a, b, q.opponent, Some(s), q.card, false, q.add);
            if self.buff_active(b, &mine, BuffCheck { opponent: theirs.as_deref(), ..Default::default() }) {
                if use_buff {
                    self.set_used(b, s, true);
                }
                return Some(b);
            }
        }
        None
    }

    pub fn get_buff_convert(&mut self, s: Sid, buff: &'static Buff, activator: Option<Sid>) -> Option<Bid> {
        let a = BuffAction::buffConvert;
        self.per_action(self.all_iter(s, Order::ActiveFirst), a).into_iter().find(|&b| {
            let mine = self.self_traits(a, b, s, None, false, None);
            let theirs = self.opp_traits(a, b, activator, None, None, false, None);
            self.buff_active(b, &mine, BuffCheck { opponent: theirs.as_deref(), buffToCheck: Some(buff), ..Default::default() })
        })
    }

    pub fn apply_change_buff_use_rate(&mut self, s: Sid, target: Bid, opp: Option<&[i64]>) -> i64 {
        let a = BuffAction::overwriteBuffUseRate;
        let mut rate = self.buffs[target].vals.UseRate.unwrap();
        let add = self.buffs[target].traits();
        for b in self.per_action(self.all_iter(s, Order::ActiveFirst), a) {
            let mine = self.self_traits(a, b, s, None, false, Some(&add));
            if self.buff_active(b, &mine, BuffCheck { opponent: opp, ..Default::default() }) {
                self.set_used(b, s, false);
                rate = self.buff_value(b, s, None, false);
                break;
            }
        }
        rate + self.get_buff_value(s, BuffAction::changeBuffUseRate, Ask { oppTraits: opp, add: Some(&add), ..Ask::default() })
    }

    // ------------------------------------------------------------ buffs that act

    pub fn activate_buff(&mut self, s: Sid, a: BuffAction, q: Act) -> bool {
        self.activate_buffs(s, &[a], q)
    }

    pub fn activate_buffs(&mut self, s: Sid, actions: &[BuffAction], q: Act) -> bool {
        let mut activated = false;
        let all = self.all_buffs(s, q.order);
        for &a in actions {
            for b in self.per_action(all.iter().copied(), a) {
                let mine = self.self_traits(a, b, s, q.card, false, None);
                let theirs = self.opp_traits(a, b, q.opponent, None, q.card, false, None);
                let flag = match q.opponent {
                    None => 0,
                    Some(o) if o == s => 1,
                    Some(o) if self.svts[o].isPlayer != self.svts[s].isPlayer => 16 + 4,
                    Some(_) => 8 + 2,
                };
                let received = q.received.then(|| self.svts[s].receivedFunctionsList.clone());
                let triggered = self.svts[s].triggeredSkillIds.clone();
                let c = BuffCheck {
                    opponent: theirs.as_deref(),
                    skillInfoType: q.skill.map(|k| k.0),
                    received: received.as_deref(),
                    triggeredSkillIds: Some(&triggered),
                    actorTargetFlag: Some(flag),
                    ..Default::default()
                };
                if !self.buff_active(b, &mine, c) {
                    continue;
                }
                let id = self.buffs[b].param;
                let skill = if self.buffs[b].buff.ty == BuffType::classboardCommandSpellAfterFunction {
                    let Some(k) = board::command_spell(id) else { continue };
                    k
                } else {
                    let Some(k) = self.load_skill(id) else { continue };
                    self.svts[s].triggeredSkillIds.push(id);
                    k
                };
                let ally = self.targeted_ally(Some(s), true);
                let ignore = q.skill.and_then(|k| k.1).and_then(|k| k.IgnoreBattlePointUp.as_deref());
                self.execute_functions(
                    &skill.functions,
                    clamp(self.buffs[b].additionalParam, 1, skill.max_lv()),
                    Exec {
                        activator: Some(s),
                        targetedAlly: ally,
                        targetedEnemy: q.opponent,
                        overchargeState: q.overchargeState,
                        ignoreBattlePoints: ignore,
                        script: skill.script,
                        skillType: Some(skill.ty),
                        consumedNp: q.consumedNp,
                        ..Exec::default()
                    },
                );
                self.set_used(b, s, true);
                activated = true;
            }
            self.check_actor_status();
        }
        activated
    }

    fn activate_delay(&mut self, s: Sid, buffs: Vec<Bid>) {
        let due: Vec<Bid> = buffs.into_iter().filter(|b| self.buffs[*b].logicTurn == 0).collect();
        let traits = self.get_traits(s, &[]);
        for b in due {
            if !self.buff_active(b, &traits, BuffCheck::default()) {
                continue;
            }
            let Some(k) = self.load_skill(self.buffs[b].param) else { continue };
            let (ally, enemy) = (self.targeted_ally(Some(s), true), self.targeted_enemy(Some(s), true));
            self.execute_functions(
                &k.functions,
                clamp(self.buffs[b].additionalParam, 1, k.max_lv()),
                Exec {
                    activator: Some(s),
                    targetedAlly: ally,
                    targetedEnemy: enemy,
                    script: k.script,
                    skillType: Some(k.ty),
                    ..Exec::default()
                },
            );
            self.set_used(b, s, true);
        }
        self.check_actor_status();
    }

    /// `getClassRelation`
    pub fn overwrite_relation(&mut self, s: Sid, mut relation: i64, opp: Sid, card: &Card, is_def: bool) -> i64 {
        let l = self.per_action(self.all_iter(s, Order::ActiveFirst), BuffAction::overwriteClassRelation);
        for b in l.into_iter().rev() {
            let (mine, theirs) = (self.get_traits(s, &card.traits()), self.get_traits(opp, &[]));
            if !self.buff_active(b, &mine, BuffCheck { opponent: Some(&theirs), ..Default::default() }) {
                continue;
            }
            self.set_used(b, s, true);
            let Some((atk, def)) = &self.buffs[b].buff.script.relation else { throw("relationId is null") };
            let ids = |t: Sid| {
                let (v, cur) = (&self.svts[t], self.logical_class_id(t));
                (cur, if v.isGrandSvt && cur == v.base_class_id() { v.original_class_id() } else { cur })
            };
            let (o, m) = (ids(opp), ids(s));
            let (side, outer, inner) = if is_def { (def, o, m) } else { (atk, m, o) };
            let row = side.get(&outer.0).or_else(|| side.get(&outer.1));
            if let Some((v, ty)) = row.and_then(|r| r.get(&inner.0).or_else(|| r.get(&inner.1))) {
                relation = match ty {
                    ClassRelationOverwriteType::overwriteForce => *v,
                    ClassRelationOverwriteType::overwriteMoreThanTarget => relation.min(*v),
                    ClassRelationOverwriteType::overwriteLessThanTarget => relation.max(*v),
                };
            }
        }
        relation
    }

    pub fn is_buff_stackable(&self, s: Sid, group: i64) -> bool {
        self.valid_buffs(s).into_iter().all(|b| self.buffs[b].can_stack(group))
    }

    pub fn remove_buffs_of_type(&mut self, s: Sid, ty: BuffType) {
        let buffs = &self.buffs;
        self.svts[s].buffs.active.retain(|b| !(buffs[*b].check_act() && buffs[*b].buff.ty == ty));
    }

    pub fn update_act_state(&mut self, s: Sid) {
        let g = game();
        let (mut indiv, mut other) = (vec![], vec![]);
        let mut before: Vec<(i64, bool)> = vec![];
        for b in self.svts[s].buffs.all() {
            let x = &self.buffs[b];
            if g.check_plus(BuffAction::individualityAdd, x.buff.ty) || g.check_plus(BuffAction::individualitySub, x.buff.ty) {
                indiv.push(b);
            } else {
                before.push((x.addOrder, x.check_act()));
                other.push(b);
            }
        }
        for b in indiv {
            self.update_buff_act_state(b, s);
        }
        let mut changed = vec![];
        let mut rank_ups = 0;
        for b in other {
            self.update_buff_act_state(b, s);
            let x = &self.buffs[b];
            let act = x.check_act();
            if before.iter().rfind(|p| p.0 == x.addOrder).unwrap().1 != act {
                changed.push(b);
            }
            if act && g.check_plus(BuffAction::skillRankChange, x.buff.ty) {
                rank_ups += 1;
            }
        }
        self.lose_base_hp(s, &changed, false);
        for k in &mut self.svts[s].skills {
            k.set_rank_up(rank_ups);
        }
        self.refresh_battle_point_max(s);
    }

    pub fn use_buff_once(&mut self, s: Sid) {
        for b in self.svts[s].buffs.all() {
            if self.buffs[b].isUsed.get() {
                self.buffs[b].use_once();
            }
        }
        self.check_used_buff(s);
        let keep = self.svts[s].buffs.commandCode.iter().copied().filter(|b| !self.check_buff_clear(*b)).collect();
        self.svts[s].buffs.commandCode = keep;
    }

    // ------------------------------------------------------------ turn events

    pub fn enter_field(&mut self, s: Sid) {
        self.activate_buff(s, BuffAction::functionEntry, Act::default());
    }

    fn clear_reduced_hp(&mut self) {
        for a in self.nonnull_actors() {
            self.svts[a].reducedHp = 0;
        }
    }

    pub fn death(&mut self, s: Sid) {
        if self.activate_buff(s, BuffAction::functionDead, Act::default()) {
            self.clear_reduced_hp();
        }
        let (u, buffs) = (Some(self.svts[s].uniqueId), &self.buffs);
        self.fieldBuffs.retain(|b| !(buffs[*b].vals.isRemoveFieldBuffActorDeath && buffs[*b].activatorUniqueId == u));
        if self.svts[s].isPlayer {
            self.refill_card_deck();
            for a in self.nonnull_players() {
                self.remove_buffs_of_type(a, BuffType::fixCommandcard);
            }
        }
    }

    pub fn start_of_my_turn(&mut self, s: Sid) {
        self.activate_buff(s, BuffAction::functionSelfturnstart, Act::default());
    }

    fn of_type(&self, l: Vec<Bid>, ty: BuffType) -> Vec<Bid> {
        l.into_iter().filter(|b| self.buffs[*b].buff.ty == ty).collect()
    }

    fn check_turn_end_death(&mut self, s: Sid) {
        if self.svts[s].hp <= 0 {
            if self.has_next_shift(s) {
                self.svts[s].hp = 1;
            } else if !self.activate_guts(s) {
                self.svts[s].reset_last_hits();
            }
        }
    }

    pub fn end_of_my_turn(&mut self, s: Sid) {
        use BuffAction::*;
        self.buffs_turn_progress(s);
        let last = self.of_type(self.all_buffs(s, Order::ActiveFirst), BuffType::lastSelfturnprogressFunction);
        self.activate_delay(s, last);
        self.check_turn_end_death(s);

        if self.svts[s].isPlayer {
            for i in 0..self.svts[s].skills.len() {
                // `canSkillCoolDown`
                if self.svts[s].skills[i].skill().is_some() && self.can_attack(s) && !self.is_skill_sealed(s, i as i64) {
                    self.svts[s].skills[i].turn_end();
                }
            }
            self.svts[s].commandCodeSkills.iter_mut().flatten().for_each(SkillInfo::turn_end);
        } else if !self.svts[s].usedNpThisTurn && !self.is_np_sealed(s) && self.svts[s].enemy().chargeTurn > 0 {
            let n = self.get_buff_value(s, turnvalNp, Ask::default());
            self.svts[s].change_np_line(1 + n);
        }
        self.svts[s].usedNpThisTurn = false;

        let hp = self.svts[s].hp;
        let heal = self.get_buff_value(s, turnendHpRegain, Ask::default()) + self.turn_end_hp_reduce(s, true);
        if heal != 0 {
            let eff = self.get_buff_value(s, gainHp, Ask::default());
            self.heal(s, to_int(heal as f64 * to_mod(eff)));
            self.proc_accumulation(s, hp);
        }
        let mut lose = self.turn_end_hp_reduce(s, false);
        if lose != 0 {
            if lose > hp && self.is_wave_cleared() {
                lose = hp - 1;
            }
            self.svts[s].loss_hp(lose, true);
            self.svts[s].actionHistory.push(Hit { from: -1 });
        }
        self.check_turn_end_death(s);

        let star = self.get_buff_value(s, turnendStar, Ask::default());
        if star != 0 {
            self.change_star(star as f64);
        }
        if self.svts[s].isPlayer {
            let n = self.get_buff_value(s, turnendNp, Ask::default());
            if n != 0 {
                self.svts[s].change_np(n);
            }
        }
        let delayed = self.of_type(self.all_buffs(s, Order::ActiveFirst), BuffType::delayFunction);
        self.activate_buff(s, functionSelfturnend, Act::default());
        self.check_turn_end_death(s);
        self.activate_delay(s, delayed);
        self.buffs_self_turn_pass(s);
        self.check_actor_status();
    }

    pub fn end_of_your_turn(&mut self, s: Sid) {
        self.svts[s].reducedHp = 0;
        self.svts[s].attacked = false;
        self.buffs_turn_progress(s);
        let delayed = self.of_type(self.all_buffs(s, Order::ActiveFirst), BuffType::delayFunction);
        self.activate_delay(s, delayed);
        self.activate_buff(s, BuffAction::functionReflection, Act::default());
        self.svts[s].accumulationDamage = 0;
        self.check_actor_status();
    }

    pub fn activate_guts(&mut self, s: Sid) -> bool {
        use BuffAction::*;
        if self.svts[s].noBuffs {
            return false;
        }
        let action = if self.has_next_shift(s) { shiftGuts } else { guts };
        let mut found: Option<Bid> = None;
        for b in self.per_action(self.all_iter(s, Order::ActiveFirst), action) {
            if self.buffs[b].count == 0 {
                continue;
            }
            let v = &self.svts[s];
            let add = v.lastHitByFunc.map(|f| f.func_individuality());
            let theirs = self.opp_traits(guts, b, v.lastHitBy, None, None, false, add.as_deref());
            if self.buff_active(b, &[], BuffCheck { opponent: theirs.as_deref(), ..Default::default() })
                && found.is_none_or(|f| self.buffs[f].irremovable() && !self.buffs[b].irremovable())
            {
                found = Some(b);
            }
        }
        let Some(b) = found else {
            self.svts[s].reset_last_hits();
            return false;
        };
        let by = Act { opponent: self.svts[s].lastHitBy, ..Act::default() };
        self.activate_buff(s, functionGutsBefore, by);
        for a in self.nonnull_actors() {
            self.activate_buff(a, functionMultiGutsBefore, Act { opponent: Some(s), ..Act::default() });
        }
        self.set_used(b, s, true);
        let v = self.buff_value(b, s, None, false);
        let ratio = matches!(self.buffs[b].buff.ty, BuffType::gutsRatio | BuffType::shiftGutsRatio);
        let base = if ratio { (to_mod(v) * self.max_hp(s) as f64).floor() as i64 } else { v };
        let modifier = to_mod(self.get_buff_value(s, gutsHp, Ask::default()));
        let max = self.max_hp(s);
        self.svts[s].hp = clamp(to_int(base as f64 * modifier), 1, max);
        self.svts[s].reducedHp = 0;
        self.proc_accumulation(s, 1);
        let by = Act { opponent: self.svts[s].lastHitBy, ..Act::default() };
        if self.activate_buff(s, functionGuts, by) {
            self.clear_reduced_hp();
        }
        true
    }
}
