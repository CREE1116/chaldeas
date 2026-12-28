//! Port of app/battle/models/ai.dart.
use crate::battle::*;
use crate::card::Chain;
use crate::enums::*;
use crate::exec::check_releases;
use crate::gamedata::*;
use crate::indiv;
use crate::quest::AllyAi;
use crate::setup::Support;
use crate::skill::*;
use crate::svt::Ask;
use crate::valsrc::Obj;

const GRAND_DUEL_ASSASSIN_WAR: i64 = 8405;
const GRAND_DUEL_ASSASSIN_AI: i64 = 94150530;
/// Groups that lead to each other must end somewhere.
const MAX_THOUGHTS: usize = 16;

/// `NiceAi` together with its `aiAct`.
#[derive(Clone, Debug)]
pub struct Ai {
    pub id: i64,
    pub idx: i64,
    pub actNum: NiceAiActNum,
    /// `actNumInt`: the value of `actNum`, or above 0 the number of the act since the enemy appeared.
    pub nth: i64,
    pub priority: i64,
    pub probability: i64,
    /// `avals[0]`: the group of AIs to think with from then on, 0 for the same.
    pub next: i64,
    pub cond: NiceAiCond,
    pub condNegative: bool,
    pub vals: Vec<i64>,
    pub timing: Option<i64>,
    pub act: NiceAiActType,
    pub target: NiceAiActTarget,
    pub targetIndividuality: Vec<i64>,
    pub skill: Option<&'static NiceSkill>,
    pub skillLv: Option<i64>,
    /// `aiAct.noblePhantasm`
    pub np: Option<&'static Td>,
}

/// `NiceAiCollection`
#[derive(Debug)]
pub struct AiSet {
    /// `mainAis` in `sortedAis` order, all that the app uses.
    pub main: Vec<Ai>,
    /// These and the groups they lead to.
    pub all: Vec<Ai>,
    /// Those of `all` that end the battle, and those that lead to a group which then ends it whatever
    /// happens (with the act of that one); the number is how many turns later.
    pub ends: Vec<(Ai, i64)>,
}

pub fn parse_collection(o: &Obj) -> AiSet {
    let main = parse_list(o, "mainAis");
    let mut all = main.clone();
    for a in parse_list(o, "relatedAis") {
        if !all.iter().any(|b| (a.id, a.idx) == (b.id, b.idx)) {
            all.push(a);
        }
    }
    use NiceAiActType::*;
    let is_end = |a: &&Ai| matches!(a.act, battleEnd | allBattleEnd | battleEndNotRelatedSurvivalStatus | battleEndNotRelatedSurvivalStatusInstantly | loseEnd);
    let mut ends: Vec<(Ai, i64)> = all.iter().filter(is_end).map(|a| (a.clone(), 0)).collect();
    for a in all.iter().filter(|a| a.next != 0 && a.next != a.id && !is_end(a)) {
        if let Some(e) = all.iter().filter(is_end).find(|e| e.id == a.next && e.cond == NiceAiCond::none && !e.condNegative && e.nth != NiceAiActNum::reactionDead.value()) {
            // In a field the times of a turn are 2 to 6: what is not still to come this turn comes in the next.
            let again = e.timing < a.timing || e.timing == a.timing && a.act != changeThinking;
            ends.push((Ai { act: e.act, ..a.clone() }, (a.timing.is_some() && again) as i64));
        }
    }
    AiSet { main, all, ends }
}

fn parse_list(o: &Obj, key: &str) -> Vec<Ai> {
    let mut l: Vec<_> = objs(o, key)
        .map(|a| {
            let act = opt_obj(a, "aiAct").unwrap_or(a);
            let ai = Ai {
                id: int_or(a, "id", 0),
                idx: int_or(a, "idx", 0),
                nth: int_or(a, "actNumInt", 0),
                priority: int_or(a, "priority", 0),
                probability: int_or(a, "probability", 0),
                next: l_or(a, "avals").first().copied().unwrap_or(0),
                actNum: text(a, "actNum").and_then(NiceAiActNum::from_name).unwrap_or(NiceAiActNum::unknown),
                cond: text(a, "cond").and_then(NiceAiCond::from_name).unwrap_or(NiceAiCond::none),
                condNegative: a.get("condNegative").and_then(|v| v.as_bool()).unwrap_or(false),
                vals: l_or(a, "vals"),
                timing: int(a, "timing"),
                act: text(act, "type").and_then(NiceAiActType::from_name).unwrap_or(NiceAiActType::none),
                target: text(act, "target").and_then(NiceAiActTarget::from_name).unwrap_or(NiceAiActTarget::none),
                targetIndividuality: traits(act.get("targetIndividuality")).unwrap_or_default(),
                skill: opt_obj(act, "skill").map(NiceSkill::leak),
                skillLv: int(act, "skillLv"),
                np: opt_obj(act, "noblePhantasm").map(Td::leak),
            };
            ([-int_or(a, "priority", 0), -int_or(a, "probability", 0), int_or(a, "idx", 0)], ai)
        })
        .collect();
    l.sort_by_key(|x| x.0);
    l.into_iter().map(|x| x.1).collect()
}

fn only_one_skill(l: &[Ai]) -> bool {
    l.iter().filter(|a| a.act == NiceAiActType::skillId && a.skill.is_some()).count() == 1
}

fn plain_skill(a: &Ai) -> bool {
    a.act == NiceAiActType::skillId && a.target == NiceAiActTarget::random && a.targetIndividuality.is_empty()
}

/// `SvtAiManager`
#[derive(Clone, Debug, Default)]
pub struct SvtAi {
    pub aiId: i64,
    pub ais: Option<&'static AiSet>,
    /// `usedAiReactionTurnStart`
    pub used: Vec<i64>,
    /// The group of AIs the enemy thinks with now.
    pub thinking: i64,
    /// Acts of this turn.
    pub acts: i64,
    /// Acts since it appeared.
    pub total: i64,
    /// `totalTurnCount` of its first turn.
    pub since: i64,
}

/// Who thinks: an enemy, or one of the AIs of the field.
#[derive(Clone, Copy, Debug)]
enum Who {
    Svt(Sid),
    Field(usize),
}

/// What the players did this turn, as far as AI conditions ask for it.
#[derive(Clone, Debug, Default)]
pub struct Done {
    /// Skills of servants.
    pub skills: i64,
    /// Numbers (from 1) of the mystic code skills.
    pub master: Vec<i64>,
    pub nps: i64,
    /// Ids of every skill used, by anyone.
    pub ids: Vec<i64>,
    pub chain: Chain,
}

impl SvtAi {
    pub fn new(aiId: i64) -> SvtAi {
        SvtAi { aiId, ..SvtAi::default() }
    }
}

fn collection(field: bool, id: i64) -> &'static AiSet {
    game().ai(field, id).unwrap_or_else(|| {
        let kind = if field { "field" } else { "svt" };
        throw(format!("{kind} AI {id} is not loaded: add it with add_ai, or turn simulateAi off"))
    })
}

impl Battle {
    fn is_final_chapter_raid(&self) -> bool {
        (4000801..=4000848).contains(&self.quest.id)
    }

    // ------------------------------------------------------------ field AI

    /// `FieldAiManager.fetchAiData`
    pub fn fetch_field_ai(&mut self) {
        let ids = self.stage.map_or(&[][..], |s| &s.fieldAis);
        // Outside of scripts a missing AI is one that does nothing; `missing` names it.
        let get = |id: &i64| if self.scripted { Some(collection(true, *id)) } else { game().ai(true, *id) };
        let new = |c: &'static AiSet| SvtAi { ais: Some(c), thinking: c.main.first().map_or(0, |a| a.id), ..SvtAi::default() };
        self.fieldAi = ids.iter().filter_map(get).map(new).collect();
    }

    pub fn field_ai_act(&mut self, timing: AiTiming) {
        if !self.scripted {
            return self.field_react(timing.value());
        }
        for l in self.fieldAi.iter().filter_map(|f| f.ais).map(|c| &c.main[..]).collect::<Vec<_>>() {
            if !only_one_skill(l) {
                continue;
            }
            for a in l {
                if a.timing != Some(timing.value()) {
                    continue;
                }
                let ok = match a.cond {
                    NiceAiCond::none => true,
                    NiceAiCond::turn => a.vals.first() == Some(&1),
                    NiceAiCond::commonReleaseId => allowed_common_release(&a.vals),
                    _ => false,
                };
                if ok && a.act == NiceAiActType::skillId && a.target == NiceAiActTarget::random {
                    let Some(k) = a.skill else { continue };
                    self.use_loose(Some(k.base), SkillInfoType::fieldAi, a.skillLv.unwrap_or(1), Use::default());
                    break;
                }
            }
        }
    }

    pub fn final_chapter_raid_opening(&mut self) {
        if !self.options.simulateAi || !self.is_final_chapter_raid() {
            return;
        }
        let Some(n) = self.delegate.finalChapterRaidClearCount.take().filter(|n| (1..=7).contains(n)) else { return };
        let k = self.load_skill(94152200 + n);
        self.use_loose(k, SkillInfoType::fieldAi, 1, Use::default());
    }

    // ------------------------------------------------------------ servant AI

    pub fn fetch_svt_ai(&mut self, s: Sid) {
        let id = self.svts[s].ai.aiId;
        // Orochi's AI, see the original
        let id = if self.is_final_chapter_raid() && id == 404350 { 404480 } else { id };
        if id != 0 {
            let set = if self.scripted { Some(collection(false, id)) } else { game().ai(false, id) };
            let ai = &mut self.svts[s].ai;
            ai.ais = set;
            ai.thinking = set.and_then(|c| c.main.first()).map_or(0, |a| a.id);
        }
    }

    /// Some servants of the players have an AI of their own: the story lets them do things.
    pub fn allot_ally_ai(&mut self) {
        if self.scripted || !self.options.simulateAi {
            return;
        }
        let Some(stage) = self.stage.filter(|s| !s.allyAis.is_empty()) else { return };
        for s in self.nonnull_all_actors().into_iter().filter(|s| self.svts[*s].isPlayer).collect::<Vec<_>>() {
            let (traits, kind) = (self.get_traits(s, &[]), self.svts[s].player.as_ref().map_or(Support::none, |p| p.support));
            let fits = |a: &&AllyAi| traits.contains(&a.individuality) && (a.kinds.is_empty() || a.kinds.contains(&kind));
            let id = stage.allyAis.iter().find(fits).map_or(0, |a| a.aiId);
            if id != self.svts[s].ai.aiId {
                self.svts[s].ai = SvtAi { since: self.totalTurnCount + 1, ..SvtAi::new(id) };
                self.fetch_svt_ai(s);
            }
        }
    }

    fn use_ai_skill(&mut self, s: Sid, a: &Ai, preferredEnemy: Option<Sid>) {
        let u = Use { activator: Some(s), to_enemy_side: true, preferredEnemy, ..Use::default() };
        self.use_loose(a.skill.map(|k| k.base), SkillInfoType::svtAi, a.skillLv.unwrap_or(1), u);
    }

    pub fn ai_wave_start(&mut self, s: Sid) {
        if !self.scripted {
            return self.react_one(s, NiceAiActNum::reactionWavestart.value());
        }
        let Some(l) = self.svts[s].ai.ais.map(|c| &c.main[..]) else { return };
        let raid = self.is_final_chapter_raid();
        if !only_one_skill(l) && !raid {
            return;
        }
        for a in l {
            if a.actNum != NiceAiActNum::reactionWavestart {
                continue;
            }
            if raid {
                if !self.ai_cond(a, s, None) {
                    continue;
                }
                if a.act == NiceAiActType::none {
                    break;
                }
            } else if a.cond != NiceAiCond::none {
                continue;
            }
            if plain_skill(a) && a.skill.is_some() {
                self.use_ai_skill(s, a, None);
                break;
            }
        }
    }

    pub fn ai_after_turn_player_end(&mut self, s: Sid) {
        if !self.scripted {
            return self.react_one(s, NiceAiActNum::afterTurnPlayerEnd.value());
        }
        let Some(l) = self.svts[s].ai.ais.map(|c| &c.main[..]).filter(|l| only_one_skill(l)) else { return };
        let fits = |a: &&Ai| a.actNum == NiceAiActNum::afterTurnPlayerEnd && a.cond == NiceAiCond::none && plain_skill(a);
        if let Some(a) = l.iter().filter(fits).find(|a| a.skill.is_some()) {
            self.use_ai_skill(s, a, None);
        }
    }

    pub fn ai_turn_start(&mut self, s: Sid) {
        if !self.scripted {
            return self.react_one(s, NiceAiActNum::reactionTurnstart.value());
        }
        let Some(l) = self.svts[s].ai.ais.map(|c| &c.main[..]).filter(|l| only_one_skill(l)) else { return };
        let fits = |a: &&Ai| a.actNum == NiceAiActNum::reactionTurnstart && a.cond == NiceAiCond::none && plain_skill(a);
        let used = &self.svts[s].ai.used;
        if let Some(a) = l.iter().filter(|a| !used.contains(&a.id)).filter(fits).find(|a| a.skill.is_some()) {
            self.use_ai_skill(s, a, None);
            self.svts[s].ai.used.push(a.id);
        }
    }

    pub fn ai_player_action_start(&mut self, s: Sid) {
        let v = &self.svts[s].ai;
        let Some(l) = v.ais.map(|c| &c.main[..]) else { return };
        if self.quest.warId != GRAND_DUEL_ASSASSIN_WAR || v.aiId != GRAND_DUEL_ASSASSIN_AI {
            if !self.scripted {
                self.react_one(s, NiceAiActNum::reactionPlayeractionstart.value());
            }
            return;
        }
        let target = nth(&self.onFieldAllies, (self.turnCount - 1).rem_euclid(3)).flatten();
        let fits = |a: &&Ai| a.actNum == NiceAiActNum::reactionPlayeractionstart && self.ai_cond(a, s, target);
        if let Some(a) = l.iter().find(fits).filter(|a| a.act == NiceAiActType::skillId && a.skill.is_some()) {
            self.use_ai_skill(s, a, target);
        }
    }

    // ------------------------------------------------------------ thinking
    //
    // The app only shows this data. How it is used here follows from the data itself: of the AIs of
    // the current group that fit the moment and whose condition holds, those of the highest priority
    // are drawn by `probability`; the act is done and `avals[0]` names the next group.

    fn mind(&self, w: Who) -> &SvtAi {
        match w {
            Who::Svt(s) => &self.svts[s].ai,
            Who::Field(i) => &self.fieldAi[i],
        }
    }

    fn choose_ai(&self, w: Who, now: impl Fn(&Ai) -> bool) -> Option<&'static Ai> {
        let ai = self.mind(w);
        let fits = |a: &&Ai| a.id == ai.thinking && now(a) && self.can_do(w, a) && self.ai_holds(a, w);
        let l: Vec<&'static Ai> = ai.ais?.all.iter().filter(fits).collect();
        let top = l.iter().map(|a| a.priority).max()?;
        let l: Vec<_> = l.into_iter().filter(|a| a.priority == top).collect();
        let weights: Vec<i64> = l.iter().map(|a| a.probability).collect();
        self.dice.weighted(&weights).map(|i| l[i])
    }

    fn can_do(&self, w: Who, a: &Ai) -> bool {
        let skill = |i: i64| {
            let Who::Svt(s) = w else { return false };
            self.can_use_now(s, i)
        };
        match a.act {
            NiceAiActType::skill1 => skill(0),
            NiceAiActType::skill2 => skill(1),
            NiceAiActType::skill3 => skill(2),
            NiceAiActType::skillRandom => (0..3).any(skill),
            NiceAiActType::skillId | NiceAiActType::skillIdCheckbuff => a.skill.is_some(),
            NiceAiActType::changeThinking => a.next != 0,
            _ => true,
        }
    }

    /// Let everyone with an AI react to something that happened, given as its `NiceAiActNum`.
    pub fn react(&mut self, to: i64) {
        for s in self.nonnull_actors() {
            if self.svts[s].ai.ais.is_some_and(|c| c.all.iter().any(|a| a.nth == to)) {
                self.with_action(|b| b.react_one(s, to));
            }
        }
    }

    pub fn react_one(&mut self, s: Sid, to: i64) {
        self.think(Who::Svt(s), |a| a.nth == to);
    }

    /// Let the AIs of the field act at one of the `AiTiming`s.
    pub fn field_react(&mut self, timing: i64) {
        for i in 0..self.fieldAi.len() {
            self.think(Who::Field(i), |a| a.timing == Some(timing));
        }
    }

    fn think(&mut self, w: Who, now: impl Fn(&Ai) -> bool) {
        for _ in 0..MAX_THOUGHTS {
            if self.ended.is_some() {
                return;
            }
            let Some(a) = self.choose_ai(w, &now) else { return };
            self.think_on(w, a);
            if a.act != NiceAiActType::changeThinking {
                return self.perform(w, a, false);
            }
        }
    }

    fn think_on(&mut self, w: Who, a: &Ai) {
        if a.next != 0 {
            match w {
                Who::Svt(s) => self.svts[s].ai.thinking = a.next,
                Who::Field(i) => self.fieldAi[i].thinking = a.next,
            }
        }
    }

    /// One action of an enemy in its turn.
    pub fn enemy_act(&mut self, s: Sid) {
        let w = Who::Svt(s);
        let np = self.peek(|b| b.can_np(s));
        let count = self.svts[s].ai.total + 1;
        for _ in 0..MAX_THOUGHTS {
            let now = |a: &Ai| match a.nth {
                -1 | 0 => true,
                -9 => np,
                n => n == count,
            };
            let Some(a) = self.choose_ai(w, now) else { break };
            self.think_on(w, a);
            if a.act != NiceAiActType::changeThinking {
                // `usenpTarget` only says who the noble phantasm is aimed at.
                let to = if np && a.act.name().starts_with("attack") { self.choose_ai(w, |a| a.nth == -11) } else { None };
                return self.perform(w, to.unwrap_or(a), np);
            }
        }
        // No AI (not loaded, or none fits): a plain attack.
        self.aimed(w, NiceAiActTarget::random, &[], |b| b.enemy_hits(s, None, false, np));
    }

    fn perform(&mut self, w: Who, a: &'static Ai, np: bool) {
        use NiceAiActType::*;
        match a.act {
            battleEnd | allBattleEnd => {
                let standing = self.nonnull_players().iter().any(|p| self.svts[*p].hp > 0) || !self.nonnull_backup(true).is_empty();
                self.ended = Some(standing);
            }
            battleEndNotRelatedSurvivalStatus | battleEndNotRelatedSurvivalStatusInstantly => self.ended = Some(true),
            loseEnd => self.ended = Some(false),
            _ => self.aimed(w, a.target, &a.targetIndividuality, |b| match w {
                Who::Svt(s) => b.svt_act(s, a, np),
                Who::Field(_) => {
                    // Its conditions are asked from the enemies' side, its skills are used from the players'.
                    b.use_loose(a.skill.map(|k| k.base), SkillInfoType::fieldAi, a.skillLv.unwrap_or(1), Use::default());
                    b.check_actor_status();
                }
            }),
        }
    }

    fn svt_act(&mut self, s: Sid, a: &'static Ai, np: bool) {
        use NiceAiActType::*;
        let skill = match a.act {
            skill1 => Some(0),
            skill2 => Some(1),
            skill3 => Some(2),
            skillRandom => {
                let l: Vec<i64> = (0..3).filter(|i| self.can_use_now(s, *i)).collect();
                nth(&l, self.dice.roll(l.len() as i64))
            }
            _ => None,
        };
        if let Some(i) = skill {
            return self.with_action(|b| {
                b.activate_skill(s, i);
            });
        }
        match a.act {
            attack => self.enemy_hits(s, None, false, np),
            attackA => self.enemy_hits(s, Some(crate::card::ARTS), false, np),
            attackB => self.enemy_hits(s, Some(crate::card::BUSTER), false, np),
            attackQ => self.enemy_hits(s, Some(crate::card::QUICK), false, np),
            attackCritical => self.enemy_hits(s, None, true, np),
            attackACritical => self.enemy_hits(s, Some(crate::card::ARTS), true, np),
            attackBCritical => self.enemy_hits(s, Some(crate::card::BUSTER), true, np),
            attackQCritical => self.enemy_hits(s, Some(crate::card::QUICK), true, np),
            noblePhantasm => {
                // shortcut: at the enemy's own level and without `noblePhantasmOc`; every one in the story asks for level 1 and 100%
                let Some(td) = a.np.or(self.svts[s].niceEnemy.and_then(|e| e.np)) else { return };
                let gauge = self.svts[s].npLineCount;
                self.svts[s].forcedNp = Some(td);
                if let Some(card) = self.get_np_card(s) {
                    self.play_enemy_card(s, card);
                }
                self.svts[s].forcedNp = None;
                if a.np.is_some() {
                    self.svts[s].npLineCount = gauge;
                }
            }
            skillId | skillIdCheckbuff => {
                let target = self.targeted_enemy(Some(s), false);
                self.with_action(|b| b.use_ai_skill(s, a, target));
            }
            _ => {}
        }
    }

    fn can_use_now(&self, s: Sid, i: i64) -> bool {
        self.skill_info(s, i).is_some_and(|k| k.chargeTurn <= 0) && self.peek(|b| b.can_use_skill_ignore_cooldown(s, i))
    }

    /// An attack; a full gauge turns it into the noble phantasm.
    fn enemy_hits(&mut self, s: Sid, ty: Option<i64>, critical: bool, np: bool) {
        use crate::card::{ARTS, BUSTER, QUICK, STRENGTH, WEAK};
        if np {
            if let Some(card) = self.get_np_card(s) {
                return self.play_enemy_card(s, card);
            }
        }
        let has = |c: i64| self.svts[s].niceSvt.is_some_and(|n| n.cardDetails.iter().any(|d| d.0 == c));
        let own: Vec<i64> = [ARTS, BUSTER, QUICK].into_iter().filter(|c| has(*c)).collect();
        let ty = ty.filter(|c| has(*c)).or_else(|| nth(&own, self.dice.roll(own.len() as i64))).unwrap_or(WEAK);
        let card = self.enemy_card(s, ty, false);
        let critical = critical || {
            let target = self.targeted_enemy(Some(s), false);
            let mut rate = self.svts[s].enemy().criticalRate as f64;
            let q = Ask { opponent: target, card: Some(&card), ..Ask::default() };
            rate *= to_mod(1000 + self.get_buff_value(s, BuffAction::criticalRate, q));
            if let Some(t) = target {
                let q = Ask { opponent: Some(s), card: Some(&card), defend: true, ..Ask::default() };
                rate *= to_mod(1000 + self.get_buff_value(t, BuffAction::criticalRateDamageTaken, q));
            }
            self.chance(to_int(rate))
        };
        let ty = if critical && ty == WEAK { STRENGTH } else { ty };
        let card = self.enemy_card(s, ty, critical);
        self.play_enemy_card(s, card);
    }

    /// Do something aimed at the right units on both sides (skills may need an ally), and give the
    /// player's own choice of targets back afterwards.
    fn aimed(&mut self, w: Who, by: NiceAiActTarget, want: &[i64], f: impl FnOnce(&mut Battle)) {
        let before = (self.playerTargetIndex, self.enemyTargetIndex);
        self.aim(w, by, want);
        f(self);
        (self.playerTargetIndex, self.enemyTargetIndex) = before;
        self.update_targeted_index();
    }

    fn aim(&mut self, w: Who, by: NiceAiActTarget, want: &[i64]) {
        let by_buff = matches!(by, NiceAiActTarget::individualityActive | NiceAiActTarget::buffActive);
        for side in [true, false] {
            let all = self.nonnull_side(side);
            let traits = |t: Sid| if by_buff { self.buff_traits(t, true, false, false) } else { self.get_traits(t, &[]) };
            let mut l: Vec<Sid> = all.iter().copied().filter(|t| want.is_empty() || indiv::check_partial(Some(&traits(*t)), Some(want))).collect();
            if l.is_empty() {
                l = all;
            }
            let hp = |t: &Sid| self.svts[*t].hp;
            let pick = match by {
                NiceAiActTarget::hpHigher => l.iter().copied().max_by_key(hp),
                NiceAiActTarget::hpLower => l.iter().copied().min_by_key(hp),
                NiceAiActTarget::npgaugeHigher => l.iter().copied().max_by_key(|t| self.svts[*t].np),
                NiceAiActTarget::npturnLower => l.iter().copied().min_by_key(|t| self.np_turns_left(*t)),
                NiceAiActTarget::front => l.first().copied(),
                NiceAiActTarget::center => l.iter().copied().find(|t| self.svts[*t].fieldIndex == 1),
                NiceAiActTarget::back => l.last().copied(),
                NiceAiActTarget::revenge => match w {
                    Who::Svt(s) => self.servant_data(self.svts[s].revenge_target(), true).filter(|t| l.contains(t)),
                    Who::Field(_) => None,
                },
                _ => None,
            };
            let pick = pick.or_else(|| {
                // Target focus: 1000 for everyone plus the buffs, as the limits of the `hate` action say.
                let weight = |t: &Sid| match w {
                    Who::Svt(s) if side != self.svts[s].isPlayer => self.get_buff_value(*t, BuffAction::hate, Ask { opponent: Some(s), ..Ask::default() }),
                    _ => 1,
                };
                let weights: Vec<i64> = l.iter().map(weight).collect();
                self.dice.weighted(&weights).map(|i| l[i])
            });
            let Some(i) = pick.map(|t| self.svts[t].fieldIndex) else { continue };
            if side {
                self.playerTargetIndex = i;
            } else {
                self.enemyTargetIndex = i;
            }
        }
    }

    fn np_turns_left(&self, s: Sid) -> i64 {
        let v = &self.svts[s];
        if v.isPlayer { 0 } else { v.enemy().chargeTurn - v.npLineCount }
    }

    /// Does the condition hold? One that is not known here never does.
    fn ai_holds(&self, a: &Ai, w: Who) -> bool {
        self.peek(|b| b.known_cond(a, w)).is_some_and(|r| r != a.condNegative)
    }

    fn known_cond(&self, a: &Ai, w: Who) -> Option<bool> {
        use NiceAiCond::*;
        let me = if let Who::Svt(s) = w { Some(s) } else { None };
        let mind = self.mind(w);
        // The app reads turn 0, before the first turn of a wave, as its first turn too.
        let now = self.turnCount.max(1);
        let v = &a.vals;
        let n = v.first().copied().unwrap_or(0);
        let with_backup = |side: bool| {
            let mut l = self.nonnull_side(side);
            l.extend(self.nonnull_backup(side));
            l
        };
        let name = a.cond.name();
        // `Pt` is the side of the one who asks, `Opponent` the other; the field asks for the enemies.
        let pt = me.is_some_and(|s| self.svts[s].isPlayer);
        let (pt_places, opponents) = if pt { (&self.onFieldAllies, &self.onFieldEnemies) } else { (&self.onFieldEnemies, &self.onFieldAllies) };
        // Most conditions are the same few questions about different units.
        let who = || {
            let all = name.ends_with("All") || name.contains("PtAll") || name.contains("OpponentAll");
            let own = !name.contains("Opponent");
            if name.contains("Self") {
                me.into_iter().collect()
            } else if all {
                with_backup(own == pt)
            } else {
                self.nonnull_side(own == pt)
            }
        };
        let compare = |x: i64, y: i64| {
            if name.contains("Higher") { x >= y } else if name.contains("Lower") { x <= y } else { x == y }
        };
        let traits_of = |s: Sid| indiv::check2(Some(&self.get_traits(s, &[])), Some(v), indiv::is_match, indiv::is_match);
        let buff_traits = |s: Sid, active: bool| indiv::check2(Some(&self.buff_traits(s, active, false, false)), Some(v), indiv::is_match, indiv::is_match);
        let has_buff = |s: Sid, active: bool| {
            let l = &self.svts[s].buffs;
            let old: &[Bid] = if active { &[] } else { &l.passive };
            l.active.iter().chain(old).any(|b| v.contains(&self.buffs[*b].buff.id))
        };
        let count_buffs = |l: Vec<Sid>| l.iter().map(|s| self.buffs_with_traits(*s, v.get(1..).unwrap_or(&[]), true, false, false).len() as i64).sum::<i64>();
        let at_place = |i: i64| nth(opponents, i).flatten();
        let traits_at = |l: &[Option<Sid>], i: i64| {
            let Some(s) = nth(l, i).flatten() else { return false };
            let (t, want) = (self.get_traits(s, &[]), v.get(1..).unwrap_or(&[]));
            compare(t.iter().filter(|t| want.contains(t)).count() as i64, n)
        };
        let traits_total = |l: Vec<Sid>| {
            let want = v.get(1..).unwrap_or(&[]);
            compare(l.into_iter().filter(|s| indiv::check_partial(Some(&self.get_traits(*s, &[])), Some(want))).count() as i64, n)
        };
        let ready = |l: &[SkillInfo]| l.iter().filter(|k| k.skill().is_some() && k.chargeTurn <= 0).count() as i64;
        let ready_skills = || self.nonnull_players().into_iter().map(|s| ready(&self.svts[s].skills)).sum::<i64>();
        let done = &self.done;
        let hp_rate = |s: Sid| self.svts[s].hp * 1000 / self.max_hp(s).max(1);
        Some(match a.cond {
            none => true,
            turn | turnHigher | turnLower | fieldturn => compare(now, n),
            turnMultiple | fieldturnMultiple => n > 0 && now % n == 0,
            charactorTurnHigher | charactorTurnLower => compare(self.totalTurnCount - mind.since + 1, n),
            totalTurnHigher | totalTurnLower | totalTurnEqual => compare(self.totalTurnCount, n),
            actcountThisturn => mind.acts == n,
            actcount => mind.total == n,
            actcountMultiple => n > 0 && mind.total > 0 && mind.total % n == 0,
            turnAndActcountThisturn => now == n && v.get(1) == Some(&mind.acts),
            commonReleaseId => allowed_common_release(v),
            hpHigher | hpLower => me.is_some_and(|s| compare(hp_rate(s), n)),
            checkPtHpHigher | checkPtHpLower | checkOpponentHpHigher | checkOpponentHpLower => who().into_iter().any(|s| compare(hp_rate(s), n)),
            starHigher | starLower => compare(self.criticalStars as i64, n),
            checkSelfIndividuality | checkPtIndividuality | checkOpponentIndividuality | checkPtAllIndividuality | checkOpponentAllIndividuality => {
                who().into_iter().any(traits_of)
            }
            checkSelfBuffIndividuality | checkPtBuffIndividuality | checkOpponentBuffIndividuality | checkPtAllBuffIndividuality
            | checkOpponentAllBuffIndividuality => who().into_iter().any(|s| buff_traits(s, true)),
            checkSelfBuffActiveAndPassiveIndividuality | checkPtBuffActiveAndPassiveIndividuality | checkOpponentBuffActiveAndPassiveIndividuality => {
                who().into_iter().any(|s| buff_traits(s, false))
            }
            checkSelfNotBuffIndividuality => me.is_some_and(|s| !buff_traits(s, true)),
            checkSelfBuff | checkPtBuff | checkOpponentBuff | checkPtAllBuff | checkOpponentAllBuff => who().into_iter().any(|s| has_buff(s, false)),
            checkSelfBuffActive | checkPtBuffActive | checkOpponentBuffActive | checkPtAllBuffActive | checkOpponentAllBuffActive => {
                who().into_iter().any(|s| has_buff(s, true))
            }
            checkSelfBuffcountIndividuality | checkPtBuffcountIndividuality => who().into_iter().any(|s| count_buffs(vec![s]) >= n),
            countHigherBuffIndividualitySumPt | countHigherBuffIndividualitySumPtAll | countHigherBuffIndividualitySumOpponent
            | countHigherBuffIndividualitySumOpponentAll | countHigherBuffIndividualitySumSelf | countLowerBuffIndividualitySumPt
            | countLowerBuffIndividualitySumPtAll | countLowerBuffIndividualitySumOpponent | countLowerBuffIndividualitySumOpponentAll
            | countLowerBuffIndividualitySumSelf | countEqualBuffIndividualitySumPt | countEqualBuffIndividualitySumPtAll
            | countEqualBuffIndividualitySumOpponent | countEqualBuffIndividualitySumOpponentAll | countEqualBuffIndividualitySumSelf => {
                compare(count_buffs(who()), n)
            }
            totalCountHigherIndividualityPt | totalCountHigherIndividualityPtAll | totalCountHigherIndividualityOpponent
            | totalCountHigherIndividualityOpponentAll | totalCountLowerIndividualityPt | totalCountLowerIndividualityPtAll
            | totalCountLowerIndividualityOpponent | totalCountLowerIndividualityOpponentAll | totalCountEqualIndividualityPt
            | totalCountEqualIndividualityPtAll | totalCountEqualIndividualityOpponent | totalCountEqualIndividualityOpponentAll => {
                traits_total(who())
            }
            totalCountHigherIndividualityAllField | totalCountLowerIndividualityAllField | totalCountEqualIndividualityAllField => {
                traits_total(self.nonnull_actors())
            }
            countHigherIndividualityPtFront | countLowerIndividualityPtFront | countEqualIndividualityPtFront => traits_at(pt_places, 0),
            countHigherIndividualityPtCenter | countLowerIndividualityPtCenter | countEqualIndividualityPtCenter => traits_at(pt_places, 1),
            countHigherIndividualityPtBack | countLowerIndividualityPtBack | countEqualIndividualityPtBack => traits_at(pt_places, 2),
            countHigherIndividualityOpponentFront | countLowerIndividualityOpponentFront | countEqualIndividualityOpponentFront => {
                traits_at(opponents, 0)
            }
            countHigherIndividualityOpponentCenter | countLowerIndividualityOpponentCenter | countEqualIndividualityOpponentCenter => {
                traits_at(opponents, 1)
            }
            countHigherIndividualityOpponentBack | countLowerIndividualityOpponentBack | countEqualIndividualityOpponentBack => {
                traits_at(opponents, 2)
            }
            ptFrontDeadEqual | ptCenterDeadEqual | ptBackDeadEqual => {
                let i = [ptFrontDeadEqual, ptCenterDeadEqual, ptBackDeadEqual].iter().position(|c| *c == a.cond).unwrap_or(0);
                pt_places.get(i).copied().flatten().is_none() as i64 == n
            }
            checkTargetPosition => at_place(n).is_some(),
            existIndividualityOpponentFront => at_place(0).is_some_and(traits_of),
            existIndividualityOpponentCenter => at_place(1).is_some_and(traits_of),
            existIndividualityOpponentBack => at_place(2).is_some_and(traits_of),
            checkSelfNpturn | checkSelfNpturnHigher | checkSelfNpturnLower => me.is_some_and(|s| compare(self.np_turns_left(s), n)),
            checkPtLowerNpturn | checkPtLowerTdturn => self.nonnull_side(pt).into_iter().any(|s| self.np_turns_left(s) <= n),
            checkOpponentHeightNpgauge => self.nonnull_side(!pt).into_iter().any(|s| self.svts[s].np >= n),
            countAlivePt | countAliveOpponent | countAlivePtAll | countAliveOpponentAll => who().len() as i64 == n,
            countPtRestHigher | countPtRestLower => compare(with_backup(pt).len() as i64, n),
            countOpponentRestHigher | countOpponentRestLower => compare(with_backup(!pt).len() as i64, n),
            checkSpace => self.onFieldEnemies.iter().filter(|e| e.is_none()).count() as i64 >= n,
            countHigherPlayerCommandSpell | countLowerPlayerCommandSpell | countEqualPlayerCommandSpell => compare(self.commandSpells, n),
            countPlayerNpHigher | countPlayerNpLower | countPlayerNpEqual => compare(done.nps, n),
            countPlayerSkillHigher | countPlayerSkillLower | countPlayerSkillEqual => compare(done.skills, n),
            countPlayerSkillHigherIncludeMasterSkill | countPlayerSkillLowerIncludeMasterSkill | countPlayerSkillEqualIncludeMasterSkill => {
                compare(done.skills + done.master.len() as i64, n)
            }
            countMasterSkillHigherThisTurn | countMasterSkillLowerThisTurn | countMasterSkillEqualThisTurn => compare(done.master.len() as i64, n),
            checkMasterSkillThisturn => done.master.len() as i64 >= n,
            checkUseMasterSkillIndexThisTurn => done.master.iter().any(|i| v.contains(i)),
            checkUseSkillThisturn => done.ids.iter().filter(|i| v.get(1..).is_some_and(|l| l.contains(i))).count() as i64 >= n,
            // The ids are those of `Chain`; a brave chain of one colour is that colour, a brave one and both.
            checkSelectChain => {
                let c = done.chain;
                let parts = [
                    (c.is_arts(), Chain::Arts),
                    (c.is_buster(), Chain::Buster),
                    (c.is_quick(), Chain::Quick),
                    (c.is_brave(), Chain::Brave),
                    (c.is_mighty(), Chain::Mighty),
                    (c.is_valid(), c),
                ];
                parts.iter().any(|(on, p)| *on && v.get(1..).is_some_and(|l| l.contains(&(*p as i64))))
            }
            countAvailablePlayerSkillHigher | countAvailablePlayerSkillLower | countAvailablePlayerSkillEqual => compare(ready_skills(), n),
            countAvailableMasterSkillHigher | countAvailableMasterSkillLower | countAvailableMasterSkillEqual => compare(ready(&self.masterSkills), n),
            countAvailablePlayerAndMasterSkillHigher | countAvailablePlayerAndMasterSkillLower | countAvailablePlayerAndMasterSkillEqual => {
                compare(ready_skills() + ready(&self.masterSkills), n)
            }
            _ => return None,
        })
    }

    // ------------------------------------------------------------ how the battle ends, for the observation

    /// The AIs that would end the battle now, as far as the present group of each says.
    fn ends_of<'a>(ai: &'a SvtAi, win: bool) -> impl Iterator<Item = &'static (Ai, i64)> + 'a {
        let l = ai.ais.map_or(&[][..], |c| &c.ends);
        l.iter().filter(move |(a, _)| a.id == ai.thinking && (a.act == NiceAiActType::loseEnd) != win)
    }

    /// An enemy whose death clears the wave or ends the battle, or a player's servant whose death loses it.
    pub fn is_key(&self, s: Sid) -> bool {
        use NiceAiCond::*;
        let v = &self.svts[s];
        if !v.isPlayer && (v.enemy().leader || Self::ends_of(&v.ai, true).any(|(a, _)| a.nth == NiceAiActNum::reactionDead.value() && a.cond == none)) {
            return true;
        }
        // The battle ends when nobody with some trait is there any more.
        let must_stay = |a: &Ai| {
            let side = if v.isPlayer { [checkOpponentIndividuality, checkOpponentAllIndividuality] } else { [checkPtIndividuality, checkPtAllIndividuality] };
            a.condNegative && side.contains(&a.cond)
        };
        let mut l = self.fieldAi.iter().flat_map(|f| Self::ends_of(f, !v.isPlayer)).filter(|(a, _)| must_stay(a)).peekable();
        l.peek().is_some() && {
            let t = self.get_traits(s, &[]);
            l.any(|(a, _)| indiv::check2(Some(&t), Some(&a.vals), indiv::is_match, indiv::is_match))
        }
    }

    /// How many bars of this enemy to break until its AI ends the battle; 0 when no break does.
    pub fn breaks_to_end(&self, s: Sid) -> i64 {
        let v = &self.svts[s];
        if v.isPlayer {
            return 0;
        }
        let ends = |npc: i64| {
            let set = self.deck_enemy(DeckType::shift, npc).and_then(|e| game().ai(false, e.aiId));
            set.is_some_and(|c| c.ends.iter().any(|(a, _)| a.act != NiceAiActType::loseEnd && a.cond == NiceAiCond::none && a.nth != NiceAiActNum::reactionDead.value() && c.main.iter().any(|m| m.id == a.id)))
        };
        let next = (v.shiftDeckIndex + 1).max(0) as usize;
        v.shiftNpcIds.iter().skip(next).position(|n| ends(*n)).map_or(0, |i| i as i64 + 1)
    }

    /// HP (of 1000) of this enemy at which its AI ends the battle, 0 for none.
    pub fn hp_to_end(&self, s: Sid) -> i64 {
        let l = Self::ends_of(&self.svts[s].ai, true).filter(|(a, _)| a.cond == NiceAiCond::hpLower && !a.condNegative);
        l.filter_map(|(a, _)| a.vals.first().copied()).max().unwrap_or(0)
    }

    /// The battle ends when so many enemies are left, reserve included; 0 when all have to go.
    pub fn enemies_to_end(&self) -> i64 {
        use NiceAiCond::*;
        let l = self.fieldAi.iter().flat_map(|f| Self::ends_of(f, true));
        let l = l.filter(|(a, _)| !a.condNegative && matches!(a.cond, countPtRestLower | countAlivePtAll));
        l.filter_map(|(a, _)| a.vals.first().copied()).max().unwrap_or(0)
    }

    /// The turn of this wave after which an AI ends the battle by itself, 0 for none.
    pub fn turn_to_survive(&self) -> i64 {
        use NiceAiCond::*;
        let now = self.turnCount.max(1);
        let when = |(a, late): &(Ai, i64), early: bool| {
            let n = match a.cond {
                none => now + early as i64,
                turnHigher | turn | fieldturn | charactorTurnHigher => a.vals.first().copied().unwrap_or(0),
                _ => return None,
            };
            // At the start of turn n is after turn n - 1; an exact turn that has passed never comes.
            let n = n - early as i64;
            (!a.condNegative && (n >= now || matches!(a.cond, turnHigher | charactorTurnHigher))).then_some(n.max(now) + late)
        };
        let field = self.fieldAi.iter().flat_map(|f| Self::ends_of(f, true)).filter(|(a, _)| !matches!(a.timing, Some(-6 | 1 | 9)));
        let field = field.filter_map(|a| when(a, matches!(a.0.timing, Some(2 | 3))));
        let own = self.nonnull_enemies();
        let own = own.iter().flat_map(|s| Self::ends_of(&self.svts[*s].ai, true)).filter(|(a, _)| a.cond != none);
        let own = own.filter_map(|a| when(a, a.0.nth == NiceAiActNum::reactionTurnstart.value()));
        field.chain(own).min().unwrap_or(0)
    }

    /// Whether some AI here can end the battle in a way the other numbers do not tell now.
    pub fn ends_otherwise(&self) -> bool {
        let l = self.nonnull_enemies();
        let mut ais = self.fieldAi.iter().chain(l.iter().map(|s| &self.svts[*s].ai)).filter_map(|a| a.ais);
        ais.any(|c| c.ends.iter().any(|(a, _)| a.act != NiceAiActType::loseEnd))
            && self.turn_to_survive() == 0
            && self.enemies_to_end() == 0
            && !l.iter().any(|s| self.is_key(*s) || self.breaks_to_end(*s) > 0 || self.hp_to_end(*s) > 0)
    }

    /// What this quest asks for and the engine does not have: such an enemy still fights, but not
    /// quite like in the game.
    pub fn missing(&self) -> Vec<String> {
        use NiceAiActType as A;
        // `NiceAiActNum` values, and the `AiTiming` values of the field.
        const MOMENTS: [i64; 21] = [0, -1, -3, -4, -5, -6, -7, -8, -9, -10, -11, -12, -13, -16, -17, -19, -401, -402, -501, -502, -1901];
        let mut r = std::collections::BTreeSet::new();
        let me = self.nonnull_enemies().first().map(|s| Who::Svt(*s));
        let mut ai = |field: bool, id: i64| {
            let kind = if field { "ai_field" } else { "ai_svt" };
            let Some(set) = game().ai(field, id) else {
                r.insert(format!("{kind} {id}"));
                return;
            };
            for a in &set.all {
                if me.is_some_and(|w| self.peek(|b| guard(|| b.known_cond(a, w))).is_ok_and(|c| c.is_none())) {
                    r.insert(format!("condition {} of {kind} {id}", a.cond.name()));
                }
                if field && !matches!(a.timing, Some(-6 | 1..=6 | 9)) {
                    r.insert(format!("timing {:?} of {kind} {id}", a.timing));
                }
                if !field && a.nth <= 0 && a.nth != -1902 && !MOMENTS.contains(&a.nth) {
                    r.insert(format!("moment {} ({}) of {kind} {id}", a.actNum.name(), a.nth));
                }
                // The dead cannot attack here.
                if matches!(a.act, A::resurrection | A::battleScript | A::gimmickSkill | A::random) || a.act == A::noblePhantasm && a.nth == -6 {
                    r.insert(format!("act {} of {kind} {id}", a.act.name()));
                }
                for f in a.skill.iter().flat_map(|k| &k.base.functions) {
                    if matches!(f.funcType, FuncType::movePosition) {
                        r.insert(format!("function {} of {kind} {id}", f.funcType.name()));
                    }
                }
            }
        };
        let decks = || self.quest.stages.iter().flat_map(|s| s.decks.values().flatten());
        decks().filter(|e| e.aiId != 0).for_each(|e| ai(false, e.aiId));
        self.quest.stages.iter().flat_map(|s| &s.fieldAis).for_each(|id| ai(true, *id));
        self.quest.stages.iter().flat_map(|s| &s.allyAis).for_each(|a| ai(false, a.aiId));
        r.extend(decks().filter(|e| game().servant(e.svt.id).is_none()).map(|e| format!("svt_nice {}", e.svt.id)));
        r.into_iter().collect()
    }

    /// `AiCondEvaluator.evaluate`
    fn ai_cond(&self, a: &Ai, actor: Sid, target: Option<Sid>) -> bool {
        let check = |t: Option<Vec<i64>>| indiv::check2(t.as_deref(), Some(&a.vals), indiv::is_match, indiv::is_match);
        let opponent = |i: i64| {
            let t = target.or_else(|| nth(&self.onFieldAllies, i).flatten());
            check(t.map(|t| self.get_traits(t, &[])))
        };
        use NiceAiCond::*;
        let r = match a.cond {
            none => true,
            turn => a.vals.first() == Some(&self.turnCount),
            commonReleaseId => allowed_common_release(&a.vals),
            checkSelfIndividuality => check(Some(self.get_traits(actor, &[]))),
            checkSelfBuffIndividuality | checkSelfBuffActiveAndPassiveIndividuality => {
                check(Some(self.buff_traits(actor, false, false, false)))
            }
            existIndividualityOpponentFront => opponent(0),
            existIndividualityOpponentCenter => opponent(1),
            existIndividualityOpponentBack => opponent(2),
            _ => false,
        };
        r != a.condNegative
    }
}

/// `isAllowedCommonRelease`
fn allowed_common_release(vals: &[i64]) -> bool {
    let Some(id) = vals.first() else { return true };
    let Some(l) = game().common_release(*id) else {
        throw(format!("common release {id} is not loaded: add it with add_common_release"))
    };
    check_releases(l, |r| matches!(r.condType.as_str(), "questClear" | "questClearPhase").then_some(true)) != Some(false)
}
