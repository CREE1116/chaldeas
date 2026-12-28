//! Port of app/battle/models/battle.dart.
use crate::ai::{Done, SvtAi};
use crate::card::*;
use crate::damage::Hits;
use crate::enums::*;
use crate::exec::{Exec, Results};
use crate::gamedata::*;
use crate::quest::{Enemy, Quest, Stage};
use crate::setup::{Options, Team};
use crate::skill::*;
use crate::vals::DataVals;
use crate::valsrc::{as_int, Obj};
use serde_json::{json, Value};
use std::cell::Cell;
use crate::fast::HashMap;
use std::collections::{BTreeSet, VecDeque};
use std::panic::{catch_unwind, panic_any, AssertUnwindSafe};
use std::sync::{Arc, LazyLock, Once};

pub use crate::buff::{BuffCheck, BuffData};
pub use crate::svt::{Act, Svt, CANT_BE_SACRIFICED};
use crate::svt::{Ask, Order};

/// Index into `Battle.svts` / `Battle.buffs`; stands for a Dart object reference.
pub type Sid = usize;
pub type Bid = usize;

const STAR_MAX: f64 = 99.0;
const STARS_USED: f64 = 50.0;
const STARS_PER_CARD: i64 = 10;
const ON_FIELD: usize = 3;
const MAX_COMMAND_SPELLS: i64 = 3;
const HAND: usize = 5;
/// Actions the enemy side has in one turn when the stage does not say (`enemyActCount`).
const ENEMY_ACTS: i64 = 3;

// ---------------------------------------------------------------- errors

/// Where Dart throws, the port unwinds with this; [`guard`] turns it into an `Err`.
pub struct BattleError(pub String);

pub fn throw(msg: impl Into<String>) -> ! {
    panic_any(BattleError(msg.into()))
}

thread_local!(static GUARDED: Cell<bool> = const { Cell::new(false) });

/// Run code that may [`throw`].
pub fn guard<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let old = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |i| {
            if !GUARDED.get() {
                old(i)
            }
        }));
    });
    let before = GUARDED.replace(true);
    let r = catch_unwind(AssertUnwindSafe(f));
    GUARDED.set(before);
    r.map_err(|e| match e.downcast::<BattleError>() {
        Ok(b) => b.0,
        Err(e) => {
            let s = e.downcast_ref::<String>().map(|s| s.as_str()).or_else(|| e.downcast_ref::<&str>().copied());
            format!("internal error: {}", s.unwrap_or("panic"))
        }
    })
}

// ---------------------------------------------------------------- Dart number and list rules

/// `num.clamp`, which throws when the limits are swapped.
pub fn clamp(v: i64, lo: i64, hi: i64) -> i64 {
    if lo > hi {
        throw(format!("clamp({lo}, {hi})"));
    }
    v.clamp(lo, hi)
}
/// Dart's `!`
pub fn some<T>(x: Option<T>, name: &str) -> T {
    x.unwrap_or_else(|| throw(format!("{name} is null")))
}
pub fn to_int(v: f64) -> i64 {
    if !v.is_finite() {
        throw(format!("toInt() of {v}"));
    }
    v as i64
}
/// `toModifier`
pub fn to_mod(v: i64) -> f64 {
    0.001 * v as f64
}
pub fn at(l: &[i64], i: i64) -> i64 {
    nth(l, i).unwrap_or_else(|| throw(format!("index {i} of a list of {}", l.len())))
}
pub fn at_ref<T: Clone>(l: &[T], i: usize) -> T {
    l.get(i).cloned().unwrap_or_else(|| throw(format!("index {i} of a list of {}", l.len())))
}
pub fn nth<T: Clone>(l: &[T], i: i64) -> Option<T> {
    l.get(usize::try_from(i).ok()?).cloned()
}
/// `List.sort`; stable, as Dart's is for the short lists of a battle.
pub fn dart_sort<T>(l: &mut [T], f: impl FnMut(&T, &T) -> std::cmp::Ordering) {
    l.sort_by(f)
}
pub fn card_info(card: i64, pos: Option<i64>) -> &'static CardInfo {
    game().card_info(card, pos).unwrap_or_else(|e| throw(e))
}
/// The app fetches a full `NiceTd` online; here it must have been added.
pub fn load_td(id: i64) -> Option<&'static Td> {
    Some(game().added_td(id).unwrap_or_else(|| throw(format!("noble phantasm {id} is not in the game data: add it with add_td"))))
}

// ---------------------------------------------------------------- chance

/// The random numbers of a battle (SplitMix64).
#[derive(Clone, Debug)]
pub struct Dice(Cell<u64>);

impl Dice {
    pub fn new(seed: u64) -> Dice {
        Dice(Cell::new(seed))
    }
    pub fn next(&self) -> u64 {
        let s = self.0.get().wrapping_add(0x9e37_79b9_7f4a_7c15);
        self.0.set(s);
        let z = (s ^ (s >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// One of `0..n`.
    pub fn roll(&self, n: i64) -> i64 {
        (self.next() % n.max(1) as u64) as i64
    }
    /// An index, drawn by weight; weights that are all 0 count as equal.
    pub fn weighted(&self, weights: &[i64]) -> Option<usize> {
        let total: i64 = weights.iter().sum();
        if weights.is_empty() {
            return None;
        }
        if total <= 0 {
            return Some(self.roll(weights.len() as i64) as usize);
        }
        let mut x = self.roll(total);
        weights.iter().position(|w| {
            x -= w;
            x < 0
        })
    }
}

/// One dealt command card.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HandCard {
    /// `fieldIndex * 5 + cardIndex`, as in `currentCards`.
    pub index: i64,
    /// Extra star weight of this turn.
    pub bonus: i64,
    /// Critical stars on the card, 0-10; each is 10% critical chance.
    pub stars: i64,
}

/// What a battle was started with.
#[derive(Debug)]
pub struct Setup {
    pub team: Team,
    pub options: Options,
    pub delegate: Delegate,
    /// No chance, no hand and no enemy decisions: everything comes from the scenario, as in the app.
    /// This is how the port is compared with the original.
    pub scripted: bool,
}

// ---------------------------------------------------------------- replay delegate

/// `BattleReplayDelegate`: prepared answers for the questions a battle can ask.
#[derive(Clone, Debug, Default)]
pub struct Delegate {
    pub actWeight: VecDeque<Option<i64>>,
    pub skillActSelect: VecDeque<Option<i64>>,
    pub tdTypeChange: VecDeque<i64>,
    pub ptRandom: VecDeque<Option<i64>>,
    pub canActivate: VecDeque<bool>,
    pub damageRandom: VecDeque<i64>,
    pub replaceMember: VecDeque<(i64, i64)>,
    pub finalChapterRaidClearCount: Option<i64>,
}

impl Delegate {
    /// `BattleReplayDelegateData` JSON, added behind the answers still waiting.
    pub fn extend(&mut self, o: &Obj) {
        let l = |k: &str| o.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
        self.actWeight.extend(l("actWeightSelections").iter().map(as_int));
        self.skillActSelect.extend(l("skillActSelectSelections").iter().map(as_int));
        self.tdTypeChange.extend(l("tdTypeChanges").iter().map(|v| as_int(v).unwrap_or_else(|| card_type(Some(v)))));
        self.ptRandom.extend(l("ptRandomIndexes").iter().map(as_int));
        self.canActivate.extend(l("canActivateDecisions").iter().filter_map(Value::as_bool));
        self.damageRandom.extend(l("damageSelections").iter().filter_map(as_int));
        self.replaceMember.extend(l("replaceMemberIndexes").iter().map(|v| {
            let v = ints(Some(v)).unwrap_or_default();
            (nth(&v, 0).unwrap_or(-1), nth(&v, 1).unwrap_or(-1))
        }));
        if let Some(n) = int(o, "finalChapterRaidClearCount") {
            self.finalChapterRaidClearCount = Some(n);
        }
    }
    pub fn act_weight(&mut self) -> Option<i64> {
        self.actWeight.pop_front().flatten()
    }
    pub fn skill_act_select(&mut self) -> Option<i64> {
        self.skillActSelect.pop_front().flatten()
    }
    pub fn td_type_change(&mut self) -> Option<i64> {
        self.tdTypeChange.pop_front()
    }
    pub fn pt_random(&mut self) -> Option<i64> {
        self.ptRandom.pop_front().flatten()
    }
    pub fn can_activate(&mut self, cur: bool) -> bool {
        self.canActivate.pop_front().unwrap_or(cur)
    }
    pub fn damage_random(&mut self, cur: i64) -> i64 {
        self.damageRandom.pop_front().unwrap_or(cur)
    }
    pub fn replace_member(&mut self) -> Option<(i64, i64)> {
        self.replaceMember.pop_front()
    }
}

// ---------------------------------------------------------------- the battle

/// One chosen command card.
#[derive(Clone, Copy, Debug)]
pub struct Pick {
    /// On-field position.
    pub svt: usize,
    /// Index in the servant's own cards; `None` is the noble phantasm.
    pub card: Option<usize>,
    pub critical: bool,
}

#[derive(Clone, Debug)]
pub struct Battle {
    pub svts: Vec<Svt>,
    pub buffs: Vec<BuffData>,
    pub quest: &'static Quest,
    pub isUseGrandBoard: bool,
    pub stage: Option<&'static Stage>,
    pub fieldAi: Vec<SvtAi>,
    /// What the players did this turn.
    pub done: Done,
    /// The last skill of a servant, which some enemies copy.
    pub lastSkill: Option<(&'static Skill, i64)>,
    /// The enemies of this wave that died, and their places.
    pub dead: Vec<(Sid, usize)>,
    /// An AI ended the battle: did the players win?
    pub ended: Option<bool>,
    pub options: Options,
    pub delegate: Delegate,
    pub enemyOnFieldCount: i64,
    pub onFieldEnemies: Vec<Option<Sid>>,
    pub onFieldAllies: Vec<Option<Sid>>,
    pub backupEnemies: Vec<Option<Sid>>,
    pub backupAllies: Vec<Option<Sid>>,
    pub enemyValidAppear: Vec<bool>,
    pub enemyTargetIndex: i64,
    pub playerTargetIndex: i64,
    pub fieldBuffs: Vec<Bid>,
    pub masterSkills: Vec<SkillInfo>,
    pub isFirstSkillInTurn: bool,
    pub isPlayerTurn: bool,
    pub waveCount: i64,
    pub turnCount: i64,
    pub totalTurnCount: i64,
    pub criticalStars: f64,
    pub uniqueIndex: i64,
    pub addOrder: i64,
    pub cardDealt: i64,
    pub currentCards: BTreeSet<i64>,
    pub remainingCards: BTreeSet<i64>,
    pub nextOid: u64,
    pub functionResults: Vec<Vec<Option<Results>>>,
    pub curFuncResults: Vec<Results>,
    pub checkDuplicate: HashMap<(usize, i64), Results>,
    pub setup: Arc<Setup>,
    pub scripted: bool,
    pub dice: Dice,
    pub hand: Vec<HandCard>,
    /// Seed of this turn's star distribution, so looking at the cards again changes nothing.
    handSeed: u64,
    /// The deck changed in the middle of the player's turn.
    redeal: bool,
    pub commandSpells: i64,
    /// Set while only asking: nothing is marked as used and no dice are rolled.
    pub peeking: Cell<bool>,
}

fn vals_of(v: Value) -> &'static DataVals {
    DataVals::leak(v.as_object().unwrap())
}

/// `CommonCustomSkills`
fn custom_skill(id: i64, func_type: &str, target: &str, team: &str, vals: Value) -> &'static Skill {
    let o = json!({
        "id": id, "type": "active", "coolDown": [0],
        "functions": [{"funcId": id, "funcType": func_type, "funcTargetType": target, "funcTargetTeam": team, "svals": [vals]}],
    });
    Skill::leak(o.as_object().unwrap())
}

impl Battle {
    /// `BattleData.init`
    pub fn new(quest: &'static Quest, setup: Arc<Setup>, seed: u64) -> Result<Battle, String> {
        guard(|| {
            let mut b = Battle {
                svts: vec![],
                buffs: vec![],
                quest,
                isUseGrandBoard: quest.isUseGrandBoard,
                stage: None,
                fieldAi: vec![],
                done: Done::default(),
                lastSkill: None,
                dead: vec![],
                ended: None,
                options: setup.options.clone(),
                delegate: setup.delegate.clone(),
                enemyOnFieldCount: 3,
                onFieldEnemies: vec![],
                onFieldAllies: vec![],
                backupEnemies: vec![],
                backupAllies: vec![],
                enemyValidAppear: vec![],
                enemyTargetIndex: 0,
                playerTargetIndex: 0,
                fieldBuffs: vec![],
                masterSkills: vec![],
                isFirstSkillInTurn: true,
                isPlayerTurn: true,
                waveCount: 1,
                turnCount: 0,
                totalTurnCount: 0,
                criticalStars: 0.0,
                uniqueIndex: 1,
                addOrder: 1,
                cardDealt: 0,
                currentCards: BTreeSet::new(),
                remainingCards: BTreeSet::new(),
                nextOid: 1,
                functionResults: vec![],
                curFuncResults: vec![],
                checkDuplicate: HashMap::default(),
                scripted: setup.scripted,
                dice: Dice::new(seed),
                hand: vec![],
                handSeed: 0,
                redeal: false,
                commandSpells: if quest.noSpells { 0 } else { MAX_COMMAND_SPELLS },
                peeking: Cell::new(false),
                setup: setup.clone(),
            };
            b.init(&setup.team);
            b.distribute_stars();
            b
        })
    }

    fn init(&mut self, team: &Team) {
        for (i, p) in team.svts.iter().enumerate() {
            let s = p.as_ref().map(|p| {
                let uid = self.next_unique_id();
                self.add_svt(Svt::from_player(p, uid, i as i64 + 1, self.isUseGrandBoard))
            });
            self.backupAllies.push(s);
        }
        self.fetch_wave_enemies();
        self.init_master_skills(team);

        self.onFieldAllies = vec![None; ON_FIELD];
        while let Some(next) = self.onFieldAllies.iter().position(|s| s.is_none()) {
            if self.backupAllies.is_empty() {
                break;
            }
            // The original skips an empty slot: the next servant moves up.
            let s = self.backupAllies.remove(0);
            if let Some(s) = s {
                self.svts[s].deckIndex = next as i64 + 1;
            }
            self.onFieldAllies[next] = s;
        }
        let allies: Vec<Sid> = self.onFieldAllies.iter().chain(&self.backupAllies).flatten().copied().collect();
        self.init_actors(&allies);
        self.place_enemies();

        self.field_ai_act(AiTiming::beforeWaveStartAnimation);
        self.final_chapter_raid_opening();
        self.field_ai_act(AiTiming::waveStart);
        for s in self.nonnull_actors() {
            self.enter_field(s);
        }
        self.wave_start_effects();
        self.next_turn();
    }

    fn init_master_skills(&mut self, team: &Team) {
        if self.quest.noMasterSkills && !self.scripted {
            return;
        }
        let over = &self.quest.overwriteEquip;
        let skills: Vec<(&'static NiceSkill, i64)> = if !over.is_empty() {
            let lv = |id: i64| over.iter().rev().find(|x| x.0 == id).map_or(0, |x| x.1);
            let mut find = |id: i64| {
                let base = self.load_skill(id)?;
                let svt = base.skillSvts.first().cloned().unwrap_or_default();
                Some((&*leak(NiceSkill { base, svt, extraPassive: vec![] }), lv(id)))
            };
            over.iter().filter_map(|x| find(x.0)).collect()
        } else {
            team.mysticCode.map_or(vec![], |(m, lv)| m.skills.iter().map(|s| (*s, lv)).collect())
        };
        for ((s, lv), n) in skills.into_iter().zip(1..) {
            let oid = self.nextOid;
            self.nextOid += 1;
            self.masterSkills.push(SkillInfo { oid, ..SkillInfo::nice(Some(s), SkillInfoType::masterEquip, n, lv) });
        }
    }

    fn init_actors(&mut self, l: &[Sid]) {
        for &s in l {
            self.init_script(s);
        }
        self.init_actor_skills(l);
    }

    /// The part of `init` and `_nextWave` that puts the fetched enemies on the field.
    fn place_enemies(&mut self) {
        self.onFieldEnemies = vec![None; self.enemyOnFieldCount as usize];
        for s in std::mem::take(&mut self.backupEnemies).into_iter().flatten() {
            let deck = self.svts[s].deckIndex;
            if deck <= self.enemyOnFieldCount {
                if deck < 1 {
                    throw(format!("enemy deckId {deck}"));
                }
                self.onFieldEnemies[deck as usize - 1] = Some(s);
            } else {
                self.backupEnemies.push(Some(s));
            }
        }
        self.update_field_index();
        self.update_targeted_index();
        let enemies: Vec<Sid> = self.onFieldEnemies.iter().chain(&self.backupEnemies).flatten().copied().collect();
        self.init_actors(&enemies);
        self.allot_ally_ai();
    }

    fn wave_start_effects(&mut self) {
        for s in self.nonnull_actors() {
            self.activate_buff(s, BuffAction::functionWavestart, Act::default());
        }
        for s in self.nonnull_actors() {
            self.ai_wave_start(s);
        }
    }

    pub fn init_actor_skills(&mut self, l: &[Sid]) {
        for &s in l {
            self.activate_class_passive(s);
            self.activate_class_board(s);
        }
        for &s in l {
            self.activate_equip(s);
        }
        for &s in l {
            self.activate_extra_passive(s);
        }
        for &s in l {
            self.activate_additional_passive(s);
        }
    }

    // ------------------------------------------------------------ object store

    fn add_svt(&mut self, mut v: Svt) -> Sid {
        for k in v.skills.iter_mut().chain(v.commandCodeSkills.iter_mut().flatten()) {
            k.oid = self.nextOid;
            self.nextOid += 1;
        }
        self.svts.push(v);
        self.svts.len() - 1
    }
    pub fn new_enemy(&mut self, e: &'static Enemy) -> Sid {
        let uid = self.next_unique_id();
        let mut v = Svt::from_enemy(e, uid, self.quest.eventId);
        if self.options.simulateEnemy {
            v.niceSvt = game().servant(e.svt.id);
        }
        self.add_svt(v)
    }
    pub fn new_buff(&mut self, b: BuffData) -> Bid {
        self.buffs.push(b);
        self.buffs.len() - 1
    }
    pub fn next_add_order(&mut self) -> i64 {
        self.addOrder += 1;
        self.addOrder - 1
    }
    fn next_unique_id(&mut self) -> i64 {
        self.uniqueIndex += 1;
        self.uniqueIndex - 1
    }
    /// Drop buffs that no list holds any more.
    fn collect_buffs(&mut self) {
        let mut to = vec![usize::MAX; self.buffs.len()];
        let mut kept = vec![];
        let lists = self.svts.iter_mut().flat_map(|s| [&mut s.buffs.active, &mut s.buffs.passive, &mut s.buffs.commandCode]);
        for b in lists.flatten().chain(&mut self.fieldBuffs) {
            if to[*b] == usize::MAX {
                to[*b] = kept.len();
                kept.push(*b);
            }
            *b = to[*b];
        }
        if kept.len() < self.buffs.len() || kept.iter().enumerate().any(|(i, b)| i != *b) {
            self.buffs = kept.iter().map(|b| self.buffs[*b].clone()).collect();
        }
    }

    pub fn load_skill(&mut self, id: i64) -> Option<&'static Skill> {
        if id <= 0 {
            return None;
        }
        Some(game().skill(id).unwrap_or_else(|| throw(format!("skill {id} is not in the game data: add it with add_skill"))))
    }

    // ------------------------------------------------------------ who is where

    pub fn nonnull_enemies(&self) -> Vec<Sid> {
        self.onFieldEnemies.iter().flatten().copied().collect()
    }
    pub fn nonnull_players(&self) -> Vec<Sid> {
        self.onFieldAllies.iter().flatten().copied().collect()
    }
    pub fn nonnull_actors(&self) -> Vec<Sid> {
        self.onFieldEnemies.iter().chain(&self.onFieldAllies).flatten().copied().collect()
    }
    pub fn nonnull_all_actors(&self) -> Vec<Sid> {
        let l = [&self.onFieldEnemies, &self.onFieldAllies, &self.backupEnemies, &self.backupAllies];
        l.into_iter().flatten().flatten().copied().collect()
    }
    pub fn nonnull_side(&self, is_player: bool) -> Vec<Sid> {
        if is_player { self.nonnull_players() } else { self.nonnull_enemies() }
    }
    pub fn nonnull_backup(&self, is_player: bool) -> Vec<Sid> {
        (if is_player { &self.backupAllies } else { &self.backupEnemies }).iter().flatten().copied().collect()
    }
    /// (field, backup)
    pub fn lists_mut(&mut self, is_player: bool) -> (&mut Vec<Option<Sid>>, &mut Vec<Option<Sid>>) {
        if is_player {
            (&mut self.onFieldAllies, &mut self.backupAllies)
        } else {
            (&mut self.onFieldEnemies, &mut self.backupEnemies)
        }
    }
    pub fn servant_data(&self, uid: i64, on_field_only: bool) -> Option<Sid> {
        let n = if on_field_only { 2 } else { 4 };
        let l = [&self.onFieldAllies, &self.onFieldEnemies, &self.backupAllies, &self.backupEnemies];
        l[..n].iter().flat_map(|l| l.iter().flatten()).copied().find(|s| self.svts[*s].uniqueId == uid)
    }
    fn enemy_target(&self) -> Option<Sid> {
        nth(&self.onFieldEnemies, self.enemyTargetIndex).flatten()
    }
    fn player_target(&self) -> Option<Sid> {
        nth(&self.onFieldAllies, self.playerTargetIndex).flatten()
    }
    pub fn targeted_ally(&self, s: Option<Sid>, default_to_player: bool) -> Option<Sid> {
        if s.map_or(default_to_player, |s| self.svts[s].isPlayer) { self.player_target() } else { self.enemy_target() }
    }
    pub fn targeted_enemy(&self, s: Option<Sid>, default_to_player: bool) -> Option<Sid> {
        if s.map_or(default_to_player, |s| self.svts[s].isPlayer) { self.enemy_target() } else { self.player_target() }
    }
    pub fn is_actor_on_field(&self, uid: i64) -> bool {
        self.nonnull_actors().into_iter().any(|s| self.svts[s].uniqueId == uid)
    }
    pub fn is_main_target(&self, s: Sid) -> bool {
        let (l, i) = if self.svts[s].isPlayer {
            (&self.onFieldAllies, self.playerTargetIndex)
        } else {
            (&self.onFieldEnemies, self.enemyTargetIndex)
        };
        at_ref(l, usize::try_from(i).unwrap_or(usize::MAX)) == Some(s)
    }
    pub fn enemy_deck(&self, deck: DeckType) -> impl Iterator<Item = &'static Enemy> {
        self.stage.and_then(|s| s.decks.get(&deck)).into_iter().flatten()
    }

    pub fn is_wave_cleared(&self) -> bool {
        self.backupEnemies.is_empty() && self.nonnull_enemies().is_empty()
    }
    pub fn is_battle_win(&self) -> bool {
        if let Some(win) = self.ended {
            return win;
        }
        self.waveCount >= self.quest.max_wave()
            && (self.stage.is_none() || (self.backupEnemies.is_empty() && self.onFieldEnemies.iter().all(|e| e.is_none())))
    }
    pub fn is_battle_finished(&self) -> bool {
        self.ended.is_some() || self.onFieldEnemies.iter().all(|e| e.is_none()) || self.onFieldAllies.iter().all(|e| e.is_none())
    }

    pub fn change_star(&mut self, d: f64) {
        self.criticalStars = (self.criticalStars + d).clamp(0.0, STAR_MAX);
    }

    pub fn field_buffs(&self, is_player: bool) -> Vec<Bid> {
        let want = if is_player { 1 } else { 2 };
        let on = |b: &Bid| self.buffs[*b].vals.FieldBuffApplyTarget.is_some_and(|t| t == want || t == 3);
        self.fieldBuffs.iter().copied().filter(on).collect()
    }

    pub fn quest_individuality(&self) -> Vec<i64> {
        let mut r = self.quest.individuality.clone();
        let mut remove = vec![];
        for s in self.nonnull_actors() {
            for b in self.valid_iter(s, Order::PassiveFirst) {
                let x = &self.buffs[b];
                let add = x.buff.ty == BuffType::fieldIndividuality;
                if !add && x.buff.ty != BuffType::subFieldIndividuality {
                    continue;
                }
                if !self.buff_active_no_roll(b, &self.get_traits(s, &[]), BuffCheck::default()) {
                    continue;
                }
                if add {
                    r.extend(x.vals.Value.filter(|v| *v != 0));
                } else {
                    remove.extend(some(x.vals.TargetList.as_ref(), "TargetList"));
                }
            }
        }
        r.retain(|t| !remove.contains(&t.abs()));
        for b in &self.fieldBuffs {
            let x = &self.buffs[*b];
            if x.buff.ty == BuffType::toFieldChangeField {
                r.extend(x.vals.FieldIndividuality.iter().flatten());
            }
        }
        r
    }

    pub fn check_actor_status(&mut self) {
        for s in self.nonnull_actors() {
            self.update_act_state(s);
        }
        self.update_field_index();
    }

    pub fn update_field_index(&mut self) {
        for (l, start) in [
            (&self.onFieldAllies, 0),
            (&self.backupAllies, self.onFieldAllies.len()),
            (&self.onFieldEnemies, 0),
            (&self.backupEnemies, self.onFieldEnemies.len()),
        ] {
            for (i, s) in l.iter().enumerate() {
                if let Some(s) = s {
                    self.svts[*s].fieldIndex = (start + i) as i64;
                }
            }
        }
    }

    pub fn update_targeted_index(&mut self) {
        self.playerTargetIndex = self.nonnull_target_index(true, self.playerTargetIndex);
        self.enemyTargetIndex = self.nonnull_target_index(false, self.enemyTargetIndex);
    }

    fn nonnull_target_index(&self, is_player: bool, index: i64) -> i64 {
        let l = if is_player { &self.onFieldAllies } else { &self.onFieldEnemies };
        if nth(l, index).flatten().is_some() {
            return index;
        }
        let order = self.stage.and_then(|s| s.enemyAutoTargetOrder.as_ref());
        if !is_player && self.quest.enemyImmediateAppear {
            let min = l.iter().enumerate().filter_map(|(i, s)| Some((self.svts[(*s)?].uniqueId, i))).min();
            min.map_or(-1, |x| x.1 as i64)
        } else if let (false, Some(order)) = (is_player, order) {
            let field = |s: Sid| self.svts[s].fieldIndex;
            let r = l.iter().flatten().copied().reduce(|p, s| if at(order, field(p)) < at(order, field(s)) { p } else { s });
            r.map_or(-1, field)
        } else {
            l.iter().position(|s| s.is_some()).map_or(-1, |i| i as i64)
        }
    }

    pub fn buff_condition_targets(&self, ty: BuffConditionTargetType, me: Sid, relative: Option<i64>) -> Vec<Sid> {
        let side = self.svts[me].isPlayer;
        let mut r = vec![];
        use BuffConditionTargetType::*;
        match ty {
            none => r.push(me),
            ptAll | ptOtherAll => r = self.nonnull_side(side),
            enemyAll => r = self.nonnull_side(!side),
            fieldAll | fieldOtherAll => {
                r = self.nonnull_side(side);
                r.extend(self.nonnull_side(!side));
            }
            ptFull | ptOtherFull => {
                r = self.nonnull_side(side);
                r.extend(self.nonnull_backup(side));
            }
            enemyFull => {
                r = self.nonnull_side(!side);
                r.extend(self.nonnull_backup(!side));
            }
            relativePositionPt => {
                let i = relative.map(|p| self.svts[me].fieldIndex + p);
                r.extend(self.nonnull_side(side).into_iter().find(|s| Some(self.svts[*s].fieldIndex) == i));
            }
        }
        if matches!(ty, ptOtherAll | ptOtherFull | fieldOtherAll) {
            r.retain(|s| *s != me);
        }
        r
    }

    pub fn can_activate(&mut self, rate: i64) -> bool {
        if rate <= 0 {
            return false;
        }
        if !self.scripted {
            return self.chance(rate);
        }
        let cur = self.options.threshold <= rate;
        if rate < 1000 && self.options.tailoredExecution { self.delegate.can_activate(cur) } else { cur }
    }

    /// Something that happens `rate` times in 1000.
    pub fn chance(&self, rate: i64) -> bool {
        rate >= 1000 || (!self.peeking.get() && self.dice.roll(1000) < rate)
    }

    /// Run a question that must leave no trace.
    pub fn peek<T>(&self, f: impl FnOnce(&Battle) -> T) -> T {
        let before = self.peeking.replace(true);
        let r = f(self);
        self.peeking.set(before);
        r
    }
    fn peek_value(&mut self, s: Sid, a: BuffAction, q: Ask) -> i64 {
        let before = self.peeking.replace(true);
        let r = self.get_buff_value(s, a, q);
        self.peeking.set(before);
        r
    }

    // ------------------------------------------------------------ command card deck

    fn no_card_select(&self) -> bool {
        self.nonnull_players().into_iter().any(|s| self.has_no_roll(s, BuffAction::donotSelectCommandcard, Default::default()))
    }

    pub fn refill_card_deck(&mut self) {
        self.remainingCards.clear();
        if !self.scripted {
            // The deck is built when cards are dealt, from whoever is there by then.
            self.redeal = true;
            return;
        }
        let mut blocked = false;
        for s in self.nonnull_players() {
            if self.has_no_roll(s, BuffAction::donotSelectCommandcard, Default::default()) {
                blocked = true;
                continue;
            }
            for c in self.get_cards(s) {
                self.remainingCards.insert(self.card_deck_index(s, &c));
            }
        }
        self.cardDealt = 5;
        self.currentCards = self.remainingCards.clone();
        if blocked {
            self.remainingCards.clear();
        }
    }

    fn card_deck_index(&self, s: Sid, c: &Card) -> i64 {
        self.svts[s].fieldIndex * 5 + c.cardIndex
    }

    /// Deal five cards. The deck is every card of the servants on the field; a card comes back only
    /// after the whole deck was dealt, or when the servants on the field change.
    fn deal(&mut self) {
        self.redeal = false;
        let blocked = |s: &Sid| self.has_no_roll(*s, BuffAction::donotSelectCommandcard, Ask::default());
        let (skip, free): (Vec<Sid>, Vec<Sid>) = self.nonnull_players().into_iter().partition(blocked);
        let deck: BTreeSet<i64> = free.iter().flat_map(|s| self.get_cards(*s).into_iter().map(|c| self.card_deck_index(*s, &c))).collect();
        if !skip.is_empty() {
            self.remainingCards.clear();
        }
        self.remainingCards.retain(|c| deck.contains(c));
        let mut hand: Vec<i64> = vec![];
        while hand.len() < HAND {
            if self.remainingCards.is_empty() {
                self.remainingCards = deck.iter().copied().filter(|c| !hand.contains(c)).collect();
            }
            let Some(c) = self.remainingCards.iter().nth(self.dice.roll(self.remainingCards.len() as i64) as usize).copied() else { break };
            self.remainingCards.remove(&c);
            hand.push(c);
        }
        self.cardDealt = (deck.len() - self.remainingCards.len()) as i64;
        self.currentCards = hand.iter().copied().collect();
        // Not in any data: known from players' measurements.
        let mut bonus = vec![50, 20, 20, 0, 0];
        self.hand = hand.into_iter().map(|index| HandCard { index, bonus: bonus.remove(self.dice.roll(bonus.len() as i64) as usize), stars: 0 }).collect();
        self.handSeed = self.dice.next();
    }

    /// The servant and card of a dealt card, while that servant is there.
    pub fn hand_card(&self, i: usize) -> Option<(Sid, Card)> {
        let c = self.hand.get(i)?.index;
        let s = nth(&self.onFieldAllies, c / 5).flatten()?;
        nth(&self.get_cards(s), c % 5).map(|card| (s, card))
    }

    /// Put the stars on the dealt cards one by one, by star weight, at most ten on a card.
    fn distribute_stars(&mut self) {
        if self.scripted {
            return;
        }
        let mut weights = vec![0; self.hand.len()];
        for i in 0..self.hand.len() {
            let Some((s, card)) = self.hand_card(i) else { continue };
            // Not in any data: those who cannot act take no stars.
            if self.peek(|b| b.can_command_card(s, &card)) {
                let up = self.peek_value(s, BuffAction::starweight, Ask { card: Some(&card), ..Ask::default() });
                weights[i] = self.svts[s].nice_svt().criticalWeight * up / 1000;
                if weights[i] > 0 {
                    weights[i] += self.hand[i].bonus;
                }
            }
        }
        self.hand.iter_mut().for_each(|c| c.stars = 0);
        let dice = Dice::new(self.handSeed);
        for _ in 0..self.criticalStars.min(STARS_USED) as i64 {
            if weights.iter().all(|w| *w <= 0) {
                break;
            }
            let i = dice.weighted(&weights).unwrap();
            self.hand[i].stars += 1;
            if self.hand[i].stars == STARS_PER_CARD {
                weights[i] = 0;
            }
        }
    }

    // ------------------------------------------------------------ turns and waves

    fn fetch_wave_enemies(&mut self) {
        self.stage = self.quest.stages.iter().find(|s| s.wave == self.waveCount);
        self.enemyOnFieldCount = self.stage.map_or(3, |s| s.enemyFieldPosCount);
        let n = self.enemyOnFieldCount as usize;
        self.backupEnemies = vec![None; n];
        self.enemyValidAppear = vec![true; n];
        for i in self.stage.map_or(&[][..], |s| &s.NoEntryIds) {
            if let Some(x) = usize::try_from(i - 1).ok().and_then(|i| self.enemyValidAppear.get_mut(i)) {
                *x = false;
            }
        }
        for e in self.enemy_deck(DeckType::enemy) {
            let i = usize::try_from(e.deckId - 1).unwrap_or_else(|_| throw(format!("enemy deckId {}", e.deckId)));
            if i >= self.backupEnemies.len() {
                self.backupEnemies.resize(i + 1, None);
            }
            self.backupEnemies[i] = Some(self.new_enemy(e));
        }
        self.fieldAi.clear();
        self.dead.clear();
        if self.options.simulateAi {
            self.fetch_field_ai();
        }
    }

    fn next_turn(&mut self) {
        if self.ended.is_some() {
            return;
        }
        if self.scripted && self.turnCount <= 0 {
            self.field_ai_act(AiTiming::turnStart);
        }
        let before = self.onFieldAllies.clone();
        self.replenish_actors(true);
        if !self.scripted && self.onFieldAllies != before {
            self.remainingCards.clear();
        }
        if let Some(s) = self.stage.filter(|s| !self.scripted && s.turnLimit > 0 && self.turnCount >= s.turnLimit && !self.is_wave_cleared()) {
            self.ended = Some(s.limitWins);
            return;
        }
        if !self.is_wave_cleared() || self.next_wave() {
            self.turnCount += 1;
            self.totalTurnCount += 1;
        }
        self.done = Done::default();
        if !self.scripted {
            self.field_react(AiTiming::turnStart.value());
        }
        self.with_action(|b| {
            b.check_raid2_field_ai();
            for s in b.nonnull_players() {
                b.start_of_my_turn(s);
            }
            for s in b.nonnull_actors() {
                b.ai_turn_start(s);
            }
            if !b.scripted {
                b.field_react(AiTiming::turnPlayerStart.value());
            }
            let fixed = |s: Sid| b.has_no_roll(s, BuffAction::fixCommandcard, Default::default());
            let fixed = b.nonnull_players().into_iter().any(fixed);
            if !b.scripted {
                if fixed {
                    b.handSeed = b.dice.next();
                    b.redeal = false;
                } else {
                    b.deal();
                }
            } else if !fixed {
                b.cardDealt += 5;
                b.currentCards = b.remainingCards.clone();
                if b.remainingCards.is_empty() || b.cardDealt > b.nonnull_players().len() as i64 * 5 {
                    b.refill_card_deck();
                }
                if b.no_card_select() {
                    b.refill_card_deck();
                }
            }
        });
    }

    fn next_wave(&mut self) -> bool {
        if self.quest.stages.iter().all(|s| s.wave < self.waveCount + 1) {
            return false;
        }
        self.waveCount += 1;
        self.turnCount = 0;
        self.fetch_wave_enemies();
        self.place_enemies();
        self.field_ai_act(AiTiming::beforeWaveStartAnimation);
        self.field_ai_act(AiTiming::waveStart);
        for s in self.nonnull_enemies() {
            self.enter_field(s);
        }
        self.wave_start_effects();
        true
    }

    fn replenish_actors(&mut self, allies: bool) {
        let mut new = vec![];
        fn next(l: &mut Vec<Option<Sid>>) -> Option<Sid> {
            while !l.is_empty() {
                if let Some(s) = l.remove(0) {
                    return Some(s);
                }
            }
            None
        }
        if allies {
            for i in 0..self.onFieldAllies.len() {
                if self.onFieldAllies[i].is_none() {
                    if let Some(s) = next(&mut self.backupAllies) {
                        self.onFieldAllies[i] = Some(s);
                        self.svts[s].fieldIndex = i as i64;
                        new.push(s);
                    }
                }
            }
            self.playerTargetIndex = self.nonnull_target_index(true, self.playerTargetIndex);
        }
        let mut order: Vec<usize> = (0..self.onFieldEnemies.len()).collect();
        if let Some(o) = self.stage.and_then(|s| s.enemyEntryOrder.as_ref()) {
            order = (0..o.len()).collect();
            order.sort_by_key(|i| o[*i]);
        }
        for i in order {
            if at_ref(&self.enemyValidAppear, i) && at_ref(&self.onFieldEnemies, i).is_none() {
                if let Some(s) = next(&mut self.backupEnemies) {
                    self.onFieldEnemies[i] = Some(s);
                    self.svts[s].fieldIndex = i as i64;
                    new.push(s);
                }
            }
        }
        self.enemyTargetIndex = self.nonnull_target_index(false, self.enemyTargetIndex);
        for s in new {
            self.enter_field(s);
        }
    }

    fn end_player_turn(&mut self) {
        self.with_action(|b| {
            for s in b.nonnull_players() {
                b.end_of_my_turn(s);
            }
            for s in b.nonnull_enemies() {
                b.end_of_your_turn(s);
            }
            for k in &mut b.masterSkills {
                k.turn_end();
            }
            b.finish_turn();
            b.isFirstSkillInTurn = true;
        });
    }

    /// The common tail of `_endPlayerTurn` and `_endEnemyTurn`.
    fn finish_turn(&mut self) {
        if self.no_card_select() {
            self.refill_card_deck();
        }
        self.remove_dead_actors();
        for i in 0..self.fieldBuffs.len() {
            self.buffs[self.fieldBuffs[i]].turn_pass();
        }
        let l = std::mem::take(&mut self.fieldBuffs);
        self.fieldBuffs = l.into_iter().filter(|b| !self.check_buff_clear(*b)).collect();
    }

    fn start_enemy_turn(&mut self) {
        self.isPlayerTurn = false;
        self.with_action(|b| {
            for s in b.nonnull_enemies() {
                if b.svts[s].hp <= 0 && !b.activate_guts(s) {
                    if !b.scripted {
                        for n in [-1901, -1902, NiceAiActNum::shiftServantBefore.value()] {
                            b.react_one(s, n);
                        }
                    }
                    b.shift(s);
                    b.init_actor_skills(&[s]);
                    if !b.scripted {
                        b.react_one(s, NiceAiActNum::shiftServantAfter.value());
                    } else {
                        b.ai_after_turn_player_end(s);
                    }
                }
                if !b.scripted {
                    b.ai_after_turn_player_end(s);
                }
                b.start_of_my_turn(s);
            }
        });
    }

    fn end_enemy_turn(&mut self) {
        self.with_action(|b| {
            for s in b.nonnull_enemies() {
                b.end_of_my_turn(s);
            }
            for s in b.nonnull_players() {
                b.end_of_your_turn(s);
            }
            b.finish_turn();
        });
        self.isFirstSkillInTurn = true;
        self.isPlayerTurn = true;
    }

    fn remove_dead_actors(&mut self) {
        self.remove_dead_side(true);
        self.remove_dead_side(false);
        self.update_targeted_index();
        if self.quest.enemyImmediateAppear {
            self.replenish_actors(false);
        }
    }

    fn remove_dead_side(&mut self, side: bool) {
        let mut i = 0;
        while let Some(x) = self.lists_mut(side).0.get(i).copied() {
            i += 1;
            let Some(s) = x else { continue };
            if self.svts[s].hp > 0 || self.has_next_shift(s) || self.activate_guts(s) {
                continue;
            }
            if !self.scripted {
                self.react_one(s, NiceAiActNum::reactionBeforeDead.value());
                if self.svts[s].hp > 0 {
                    continue;
                }
            }
            self.death(s);
            if let Some(k) = self.svts[s].lastHitBy {
                let card = self.svts[s].lastHitByCard.clone();
                let q = Act { opponent: Some(s), card: card.as_deref(), ..Act::default() };
                self.activate_buff(k, BuffAction::functionDeadattack, q);
            }
            match self.lists_mut(side).0.get_mut(i - 1) {
                Some(x) => *x = None,
                None => throw("a dead actor's place is gone"),
            }
            self.svts[s].fieldIndex = -1;
            if !self.scripted {
                if !side {
                    self.dead.push((s, i - 1));
                }
                self.react_one(s, NiceAiActNum::reactionDead.value());
                self.field_react(AiTiming::dead.value());
            }
            if !side && self.svts[s].enemy().leader {
                self.backupEnemies.clear();
                self.onFieldEnemies.clear();
                return;
            }
        }
    }

    // ------------------------------------------------------------ actions

    pub fn with_action(&mut self, f: impl FnOnce(&mut Battle)) {
        self.checkDuplicate.clear();
        f(self);
        let mut all = self.nonnull_actors();
        all.extend(self.nonnull_backup(true));
        all.extend(self.nonnull_backup(false));
        for s in all {
            self.use_buff_once(s);
        }
        self.check_actor_status();
        for s in self.nonnull_actors() {
            self.activate_buff(s, BuffAction::functionFieldIndividualityChanged, Act::default());
            self.svts[s].receivedFunctionsList.clear();
        }
    }

    /// `recordError`: on an error the battle is left as it was before the action.
    fn run(&mut self, f: impl FnOnce(&mut Battle)) -> Result<(), String> {
        self.collect_buffs();
        let saved = self.clone();
        let r = guard(|| {
            for s in self.nonnull_actors() {
                self.svts[s].triggeredSkillIds.clear();
            }
            f(self);
            for s in self.nonnull_actors() {
                self.svts[s].triggeredSkillIds.clear();
            }
            if !self.scripted {
                if self.redeal {
                    self.deal();
                }
                self.distribute_stars();
            }
        });
        if r.is_err() {
            *self = saved;
        }
        r
    }

    pub fn activate_svt_skill(&mut self, svt: usize, skill: usize) -> Result<(), String> {
        let Some(s) = self.onFieldAllies.get(svt).copied().flatten() else { return Ok(()) };
        if self.is_battle_finished() {
            return Ok(());
        }
        self.run(|b| {
            b.with_action(|b| {
                let k = b.skill_info(s, skill as i64).and_then(|k| Some((k.skill()?, k.skill_lv())));
                if b.activate_skill(s, skill as i64) {
                    b.done.skills += 1;
                    b.lastSkill = k;
                }
                b.isFirstSkillInTurn = false;
                b.check_raid2_field_ai();
            });
            b.after_player_skill();
        })
    }

    pub fn activate_mystic_code_skill(&mut self, skill: usize) -> Result<(), String> {
        if self.masterSkills.get(skill).is_none_or(|k| k.chargeTurn > 0) || self.is_battle_finished() {
            return Ok(());
        }
        self.run(|b| {
            b.with_action(|b| {
                b.use_slot(Slot::Master(skill), Use::default());
                b.done.master.push(skill as i64 + 1);
                b.lastSkill = None;
                b.check_raid2_field_ai();
            });
            b.after_player_skill();
        })
    }

    fn after_player_skill(&mut self) {
        if !self.scripted {
            self.react(NiceAiActNum::reactionPlyaerSkill.value());
        }
    }

    /// `canUseMysticCodeSkillIgnoreCoolDown`
    pub fn can_use_mystic_code_skill(&self, skill: usize) -> bool {
        let Some(k) = self.masterSkills.get(skill) else { return false };
        match k.skill() {
            Some(k) if k.functions.iter().any(|f| f.funcType == FuncType::replaceMember) => {
                !self.nonnull_backup(true).is_empty() && self.nonnull_players().into_iter().any(|s| self.can_order_change(s))
            }
            _ => true,
        }
    }

    /// `activateCustomSkill`
    pub fn activate_custom_skill(&mut self, actor: Option<Sid>, skill: &'static Skill, lv: i64, is_ally: bool) -> Result<(), String> {
        self.run(|b| {
            b.with_action(|b| {
                let u = Use { activator: actor, to_enemy_side: !is_ally, ..Use::default() };
                b.use_loose(Some(skill), SkillInfoType::custom, lv, u);
                b.check_raid2_field_ai();
            })
        })
    }

    fn command_spell_skill(&mut self, k: &'static Skill) -> Result<(), String> {
        self.run(|b| {
            if !b.scripted {
                if b.commandSpells <= 0 {
                    throw("no command spells left");
                }
                b.commandSpells -= 1;
            }
            b.use_loose(Some(k), SkillInfoType::commandSpell, 1, Use::default());
        })
    }
    pub fn charge_ally_np(&mut self) -> Result<(), String> {
        static K: LazyLock<&Skill> = LazyLock::new(|| {
            custom_skill(10000000003, "gainNp", "ptAll", "all", json!({"Rate": 5000, "Value": 10000, "Unaffected": 1, "CommandSpellId": 1001}))
        });
        if self.is_battle_finished() { Ok(()) } else { self.command_spell_skill(*K) }
    }
    pub fn command_spell_repair_hp(&mut self) -> Result<(), String> {
        static K: LazyLock<&Skill> = LazyLock::new(|| {
            custom_skill(10000000001, "gainHpPer", "ptOne", "all", json!({"Rate": 1000, "Value": 1000, "Unaffected": 1, "CommandSpellId": 1}))
        });
        self.command_spell_skill(*K)
    }
    pub fn command_spell_release_np(&mut self) -> Result<(), String> {
        static K: LazyLock<&Skill> = LazyLock::new(|| {
            custom_skill(10000000009, "gainNp", "ptOne", "player", json!({"Rate": 3000, "Value": 10000, "Unaffected": 1, "CommandSpellId": 9}))
        });
        self.command_spell_skill(*K)
    }

    fn check_raid2_field_ai(&mut self) {
        if !(4000807..4000813).contains(&self.quest.id) {
            return;
        }
        for (stars, id) in [(20.0, 94152227), (30.0, 94152228)] {
            if self.criticalStars >= stars {
                let k = self.load_skill(id);
                self.with_action(|b| {
                    b.use_loose(k, SkillInfoType::fieldAi, 1, Use::default());
                });
            }
        }
    }

    // ------------------------------------------------------------ attacks

    /// `playerTurn`; no cards at all skips the turn.
    pub fn player_turn(&mut self, picks: &[Pick]) -> Result<(), String> {
        if self.is_battle_finished() {
            return Ok(());
        }
        self.run(|b| {
            let again = |i: usize| picks[..i].iter().any(|p| (p.svt, p.card) == (picks[i].svt, picks[i].card));
            if !b.scripted && (picks.len() > 3 || (0..picks.len()).any(again)) {
                throw("choose up to three different cards");
            }
            let actions = picks.iter().map(|p| b.pick(p)).collect();
            b.play(actions)
        })
    }

    fn pick(&self, p: &Pick) -> CombatAction {
        let actor = self.onFieldAllies.get(p.svt).copied().flatten();
        let actor = actor.unwrap_or_else(|| throw(format!("no servant at position {}", p.svt)));
        let card = match p.card {
            Some(i) => self.get_cards(actor).into_iter().nth(i),
            None => self.get_np_card(actor),
        };
        let mut card = card.unwrap_or_else(|| throw(format!("no such card: {p:?}")));
        card.critical = p.critical;
        if !self.scripted {
            let i = p.card.map(|_| self.card_deck_index(actor, &card));
            let dealt = self.hand.iter().find(|h| Some(h.index) == i);
            if i.is_some() && dealt.is_none() {
                throw(format!("this card is not in the hand: {p:?}"));
            }
            if i.is_none() && !self.can_select_np(actor) {
                throw(format!("the noble phantasm of servant {} cannot be used", p.svt));
            }
            card.critical = dealt.is_some_and(|h| self.chance(h.stars * 1000 / STARS_PER_CARD));
        }
        CombatAction { actor, card }
    }

    fn play(&mut self, mut actions: Vec<CombatAction>) {
        self.criticalStars = 0.0;
        for a in &actions {
            if self.scripted && !a.card.isTD {
                let i = self.card_deck_index(a.actor, &a.card);
                self.remainingCards.remove(&i);
            }
        }
        let chain = self.decide_chain(&actions);
        if chain.is_brave() {
            let actor = actions[0].actor;
            if let Some(card) = self.get_extra_card(actor) {
                actions.push(CombatAction { actor, card });
            }
        }
        for a in &mut actions {
            a.card.chainType = chain;
        }
        self.done.chain = chain;
        let first = actions.first().map_or(BLANK, |a| a.card.cardType);
        self.color_chain(chain, &actions);
        for a in &actions {
            self.confirm_card(a);
        }
        for s in if self.scripted { self.nonnull_enemies() } else { self.nonnull_actors() } {
            self.ai_player_action_start(s);
        }
        let mut overcharge = 0;
        for i in 0..actions.len() {
            self.with_action(|b| {
                if !b.nonnull_enemies().is_empty() && b.ended.is_none() {
                    b.play_card(&actions, i, first, &mut overcharge);
                }
                b.check_actor_status();
            });
        }
        if !self.scripted {
            self.react(NiceAiActNum::reactionPlayeractionend.value());
        }
        self.end_player_turn();
        if !self.scripted {
            self.field_react(AiTiming::turnPlayerEnd.value());
        }
        self.start_enemy_turn();
        if !self.scripted {
            self.field_react(AiTiming::turnEnemyStart.value());
            self.enemy_turn();
            if self.ended.is_some() {
                self.isPlayerTurn = true;
                return;
            }
        }
        // The app waits here for the user to choose what the enemies do.
        if !(self.scripted && self.options.simulateEnemy) || self.nonnull_enemies().is_empty() {
            self.end_enemy_turn();
            self.next_turn();
        }
        self.update_targeted_index();
    }

    /// `endEnemyActions`
    pub fn end_enemy_actions(&mut self) -> Result<(), String> {
        if self.isPlayerTurn {
            return Ok(());
        }
        self.run(|b| {
            b.end_enemy_turn();
            b.next_turn();
        })
    }

    /// The enemies' actions of one turn, chosen by their AI. How actions are shared among several
    /// enemies is not in any data: here one is drawn by `actPriority` for each action, up to
    /// `maxActNum` for each, and those still short of `minActNum` go first.
    fn enemy_turn(&mut self) {
        for s in self.nonnull_enemies() {
            self.svts[s].ai.acts = 0;
        }
        self.react(NiceAiActNum::reactionEnemyTurnStartPriority.value());
        self.react(-402);
        self.react(NiceAiActNum::reactionEnemyturnStart.value());
        for _ in 0..self.stage.and_then(|s| s.enemyActCount).unwrap_or(ENEMY_ACTS) {
            if self.is_battle_finished() {
                break;
            }
            let ready = |s: &Sid| self.can_attack(*s) && self.svts[*s].ai.acts < self.svts[*s].enemy().maxActNum;
            let mut l: Vec<Sid> = self.nonnull_enemies().into_iter().filter(ready).collect();
            let short: Vec<Sid> = l.iter().copied().filter(|s| self.svts[*s].ai.acts < self.svts[*s].enemy().minActNum).collect();
            if !short.is_empty() {
                l = short;
            }
            let weights: Vec<i64> = l.iter().map(|s| self.svts[*s].enemy().actPriority).collect();
            let Some(i) = self.dice.weighted(&weights) else { break };
            self.enemy_act(l[i]);
            self.svts[l[i]].ai.acts += 1;
            self.svts[l[i]].ai.total += 1;
        }
        self.react(NiceAiActNum::reactionEnemyTurnEndPriority.value());
        self.react(-502);
        self.react(NiceAiActNum::reactionEnemyturnEnd.value());
        self.field_react(AiTiming::turnEnemyEnd.value());
    }

    /// The card an enemy attacks with. Without the enemy's own data (see `missing`) it is one hit.
    pub fn enemy_card(&self, s: Sid, ty: i64, critical: bool) -> Card {
        static ONE_HIT: LazyLock<CardDetail> = LazyLock::new(|| CardDetail::hits(&[100]));
        let own = self.svts[s].niceSvt.and_then(|n| n.cardDetails.iter().find(|d| d.0 == ty));
        let mut c = self.card(s, ty, own.map_or(&ONE_HIT, |d| d.1));
        c.cardIndex = 1;
        c.base_traits = card_info(ty, Some(1)).individuality.clone();
        c.critical = match ty {
            WEAK => false,
            STRENGTH => true,
            _ => critical,
        };
        c
    }

    /// The scripted form of an enemy's card or noble phantasm (`None`).
    pub fn enemy_attack(&mut self, at: usize, ty: Option<i64>, critical: bool) -> Result<(), String> {
        let Some(s) = self.onFieldEnemies.get(at).copied().flatten().filter(|_| !self.isPlayerTurn) else { return Ok(()) };
        if self.is_battle_finished() {
            return Ok(());
        }
        if ty.is_some_and(|ty| !self.svts[s].niceSvt.is_some_and(|n| n.cardDetails.iter().any(|d| d.0 == ty))) {
            return Ok(());
        }
        self.run(|b| {
            let card = ty.map_or_else(|| b.get_np_card(s), |ty| Some(b.enemy_card(s, ty, critical)));
            if let Some(card) = card {
                b.play_enemy_card(s, card);
            }
        })
    }
    /// The scripted form of an enemy's skill, which the app runs outside of any action.
    pub fn enemy_skill(&mut self, at: usize, i: i64) -> Result<(), String> {
        let Some(s) = self.onFieldEnemies.get(at).copied().flatten().filter(|_| !self.isPlayerTurn) else { return Ok(()) };
        self.run(|b| {
            b.activate_skill(s, i);
        })
    }

    /// `playEnemyCard`
    pub fn play_enemy_card(&mut self, actor: Sid, card: Card) {
        let action = CombatAction { actor, card };
        self.confirm_card(&action);
        self.with_action(|b| {
            if !b.nonnull_players().is_empty() {
                let card = &action.card;
                if b.onFieldEnemies.contains(&Some(actor)) && b.is_valid(&action) {
                    if card.isTD {
                        for s in b.nonnull_players() {
                            b.svts[s].reducedHp = 0;
                        }
                        b.activate_np(actor, card, 0);
                    } else {
                        b.command_card(actor, card, Hits { chainPos: 1, ..Hits::default() });
                    }
                    b.after_hits(actor, card);
                }
                if b.should_remove_dead(std::slice::from_ref(&action), 0) {
                    b.remove_dead_actors();
                }
            }
            b.check_actor_status();
        });
        self.update_targeted_index();
    }

    fn play_card(&mut self, actions: &[CombatAction], i: usize, first: i64, overcharge: &mut i64) {
        let action = &actions[i];
        let actor = action.actor;
        let card = self.actual_card(action);
        if card.isTD {
            for e in self.nonnull_enemies() {
                self.svts[e].reducedHp = 0;
            }
        }
        if self.onFieldAllies.contains(&Some(actor)) && self.is_valid(action) {
            if card.isTD {
                self.activate_np(actor, &card, *overcharge);
                *overcharge += 1;
                self.done.nps += 1;
            } else {
                *overcharge = 0;
                let h = Hits { chainPos: i as i64 + 1, chainType: card.chainType, firstCardType: first, ..Hits::default() };
                self.command_card(actor, &card, h);
            }
            self.after_hits(actor, &card);
        }
        if self.should_remove_dead(actions, i) {
            self.remove_dead_actors();
        }
    }

    fn after_hits(&mut self, actor: Sid, card: &Card) {
        for e in self.nonnull_side(!self.svts[actor].isPlayer) {
            if self.svts[e].attacked {
                let q = Act { opponent: Some(actor), card: Some(card), ..Act::default() };
                self.activate_buff(e, BuffAction::functionDamage, q);
                self.svts[e].attacked = false;
            }
        }
    }

    fn is_valid(&self, a: &CombatAction) -> bool {
        if a.card.isTD { self.can_np(a.actor) } else { self.can_command_card(a.actor, &a.card) }
    }

    fn confirm_card(&mut self, a: &CombatAction) {
        if self.svts[a.actor].isPlayer && self.is_valid(a) {
            let q = Act { opponent: self.targeted_enemy(Some(a.actor), true), card: Some(&a.card), ..Act::default() };
            self.activate_buff(a.actor, BuffAction::functionConfirmCommand, q);
        }
    }

    fn decide_chain(&self, actions: &[CombatAction]) -> Chain {
        let decide = |l: &[&CombatAction]| {
            if l.len() != 3 {
                return Chain::None;
            }
            let all = |f: fn(i64) -> bool| l.iter().all(|a| f(a.card.cardType));
            let any = |f: fn(i64) -> bool| l.iter().any(|a| f(a.card.cardType));
            Chain::from_basic(
                all(is_arts),
                all(is_buster),
                all(is_quick),
                any(is_arts) && any(is_buster) && any(is_quick),
                l.iter().all(|a| a.actor == l[0].actor),
            )
        };
        let valid: Vec<_> = actions.iter().filter(|a| self.is_valid(a)).collect();
        let real = decide(&valid);
        if real.is_valid() {
            real
        } else if decide(&actions.iter().collect::<Vec<_>>()).is_valid() {
            Chain::Error
        } else {
            Chain::None
        }
    }

    /// `getActualCard`: the card as it is now, after buffs or transforms.
    fn actual_card(&self, a: &CombatAction) -> Card {
        let now = if a.card.isTD {
            self.get_np_card(a.actor)
        } else if is_extra(a.card.cardType) {
            self.get_extra_card(a.actor)
        } else {
            nth(&self.get_cards(a.actor), a.card.cardIndex)
        };
        let mut c = now.unwrap_or_else(|| a.card.clone());
        c.critical = a.card.critical;
        c.chainType = a.card.chainType;
        c
    }

    fn should_remove_dead(&self, actions: &[CombatAction], i: usize) -> bool {
        let big = |a: &CombatAction| {
            let c = self.actual_card(a);
            c.isTD || c.is_all()
        };
        big(&actions[i]) || actions.get(i + 1).is_none_or(|n| big(n) || n.actor != actions[i].actor)
    }

    fn color_chain(&mut self, chain: Chain, actions: &[CombatAction]) {
        static ARTS: LazyLock<&DataVals> = LazyLock::new(|| vals_of(json!({"Rate": 5000, "Value": 2000})));
        static QUICK: LazyLock<&DataVals> = LazyLock::new(|| vals_of(json!({"Rate": 5000, "Value": 20})));
        if !chain.is_same_color() {
            return;
        }
        self.with_function(|b| {
            if chain.is_quick() {
                b.gain_star(&QUICK, None, None, false);
            } else if chain.is_arts() {
                let mut targets: Vec<Sid> = vec![];
                for a in actions {
                    if !targets.contains(&a.actor) {
                        targets.push(a.actor);
                    }
                }
                b.gain_np(&ARTS, &targets, false);
            }
        });
    }

    /// `_executeCommandCard`
    fn command_card(&mut self, actor: Sid, card: &Card, h: Hits) {
        static VALS: LazyLock<&DataVals> = LazyLock::new(|| vals_of(json!({"Rate": 1000, "Value": 1000})));
        let player = self.svts[actor].isPlayer;
        if player {
            self.activate_command_code(actor, card.cardIndex);
        }
        self.with_function(|b| {
            let targets = if card.is_all() { b.nonnull_side(!player) } else { vec![some(b.targeted_enemy(Some(actor), true), "targetedEnemy")] };
            b.damage(None, &VALS, actor, &targets, card, h);
        });
        self.svts[actor].buffs.commandCode.clear();
    }

    /// `activateCounter`
    pub fn activate_counter(&mut self, svt: usize) -> Result<(), String> {
        let Some(actor) = self.onFieldAllies.get(svt).copied().flatten() else { return Err(format!("no servant at position {svt}")) };
        self.run(|b| {
            let Some(card) = b.get_counter_card(actor) else { return };
            if b.nonnull_enemies().is_empty() {
                return;
            }
            let action = CombatAction { actor, card };
            b.confirm_card(&action);
            b.with_action(|b| {
                let card = &action.card;
                let ok = b.can_command_card(actor, card) && !(card.isTD && b.is_np_sealed(actor));
                if !b.onFieldAllies.contains(&Some(actor)) || !ok {
                    return;
                }
                if card.isTD {
                    let (td, v) = (some(card.td, "td"), some(card.counterVals, "counterBuff"));
                    let e = Exec {
                        activator: Some(actor),
                        script: td.script,
                        targetedAlly: b.player_target(),
                        targetedEnemy: b.enemy_target(),
                        card: Some(card),
                        overchargeLvl: v.CounterOc.unwrap_or(1),
                        ..Exec::default()
                    };
                    b.execute_functions(&td.functions, v.CounterLv.unwrap_or(1), e);
                } else {
                    b.command_card(actor, card, Hits { firstCardType: BLANK, ..Hits::default() });
                }
                b.after_hits(actor, card);
                b.remove_dead_actors();
            });
            b.check_actor_status();
        })
    }

    pub fn skip_wave(&mut self) -> Result<(), String> {
        if self.is_battle_finished() {
            return Ok(());
        }
        self.run(|b| {
            b.onFieldEnemies.fill(None);
            b.backupEnemies.clear();
            b.end_player_turn();
            b.start_enemy_turn();
            b.end_enemy_turn();
            b.next_turn();
        })
    }

    /// `resetPlayerSkillCD`; `None` resets the mystic code.
    pub fn reset_skill_cd(&mut self, svt: Option<usize>) {
        let l = match svt {
            None => &mut self.masterSkills,
            Some(i) => match self.onFieldAllies.get(i).copied().flatten() {
                Some(s) => &mut self.svts[s].skills,
                None => return,
            },
        };
        l.iter_mut().for_each(|k| k.chargeTurn = 0);
    }
}
