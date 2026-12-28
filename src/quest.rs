//! Port of the parts of models/gamedata/quest.dart, war.dart and event.dart that a battle reads.
use crate::enums::DeckType;
use crate::gamedata::*;
use crate::setup::Support;
use crate::valsrc::Obj;
use serde_json::Value;
use crate::fast::HashMap;
use std::sync::{LazyLock, Mutex};

/// `QuestEnemy`
#[derive(Clone, Debug)]
pub struct Enemy {
    pub deck: DeckType,
    pub deckId: i64,
    pub npcId: i64,
    pub roleType: String,
    pub svt: BasicServant,
    pub lv: i64,
    pub atk: i64,
    pub hp: i64,
    pub deathRate: i64,
    pub chargeTurn: i64,
    pub traits: Vec<i64>,
    pub skills: Vec<(Option<&'static NiceSkill>, i64)>,
    pub classPassive: Vec<&'static Skill>,
    pub addPassive: Vec<&'static Skill>,
    pub addPassiveLvs: Vec<i64>,
    pub np: Option<&'static Td>,
    pub npLv: i64,
    pub tdRate: i64,
    pub tdAttackRate: i64,
    pub starRate: i64,
    pub aiId: i64,
    pub actPriority: i64,
    pub maxActNum: i64,
    pub minActNum: i64,
    /// Out of 1000.
    pub criticalRate: i64,
    /// `limit.useLimitCount`
    pub limitCount: i64,
    pub leader: bool,
    pub isGrandSvt: bool,
    pub call: Option<Vec<i64>>,
    pub shift: Option<Vec<i64>>,
    pub change: Option<Vec<i64>>,
    pub shiftPosition: Option<i64>,
    pub dispBreakShift: Option<i64>,
}

/// `DataScriptBase.toList<int>`
fn script_list(o: &Obj, k: &str) -> Option<Vec<i64>> {
    match o.get(k)? {
        // Dart splits on the literal "/,"
        Value::String(s) if s.trim().is_empty() => Some(vec![]),
        Value::String(s) => s.split("/,").map(|x| x.trim().parse().ok()).collect(),
        v => ints(Some(v)),
    }
}

impl Enemy {
    fn new(o: &Obj) -> Enemy {
        let none = Obj::new();
        let sub = |k: &str| opt_obj(o, k).unwrap_or(&none);
        let (sk, pas, td, srv, lim) = (sub("skills"), sub("classPassive"), sub("noblePhantasm"), sub("serverMod"), sub("limit"));
        let script = opt_obj(o, "originalEnemyScript").unwrap_or_else(|| sub("enemyScript"));
        let bases = |k: &str| -> Vec<&'static Skill> { objs(pas, k).map(|s| NiceSkill::new(s).base).collect() };
        let addPassive = bases("addPassive");
        let lvs = l_or(pas, "addPassiveLvs");
        let (limit, disp) = (int_or(lim, "limitCount", 0), int_or(lim, "dispLimitCount", 0));
        Enemy {
            deck: text(o, "deck").and_then(DeckType::from_name).unwrap_or(DeckType::enemy),
            deckId: int_or(o, "deckId", 0),
            npcId: int_or(o, "npcId", -1),
            roleType: text(o, "roleType").unwrap_or("normal").into(),
            svt: BasicServant::new(sub("svt")),
            lv: int_or(o, "lv", 0),
            atk: int_or(o, "atk", 0),
            hp: int_or(o, "hp", 0),
            deathRate: int_or(o, "deathRate", 0),
            chargeTurn: int_or(o, "chargeTurn", 0),
            traits: traits(o.get("traits")).unwrap_or_default(),
            skills: [("skill1", "skillLv1"), ("skill2", "skillLv2"), ("skill3", "skillLv3")]
                .map(|(s, lv)| (opt_obj(sk, s).map(NiceSkill::leak), int_or(sk, lv, 0)))
                .to_vec(),
            classPassive: bases("classPassive"),
            addPassiveLvs: addPassive.iter().enumerate().map(|(i, s)| lvs.get(i).copied().unwrap_or(s.max_lv())).collect(),
            addPassive,
            np: opt_obj(td, "noblePhantasm").map(Td::leak),
            npLv: int_or(td, "noblePhantasmLv", 1),
            tdRate: int_or(srv, "tdRate", 1000),
            tdAttackRate: int_or(srv, "tdAttackRate", 1000),
            starRate: int_or(srv, "starRate", 0),
            aiId: int_or(sub("ai"), "aiId", 0),
            actPriority: int_or(sub("ai"), "actPriority", 1),
            maxActNum: int_or(sub("ai"), "maxActNum", 1),
            minActNum: int_or(sub("ai"), "minActNum", 0),
            criticalRate: int_or(o, "criticalRate", 0),
            limitCount: if limit == 0 && disp != 0 { disp } else { limit },
            leader: script_int(script, "leader") == Some(1),
            isGrandSvt: script_int(script, "isGrandSvt") == Some(1),
            call: script_list(script, "call"),
            shift: script_list(script, "shift"),
            change: script_list(script, "change"),
            shiftPosition: script_int(script, "shiftPosition"),
            dispBreakShift: script_int(script, "dispBreakShift"),
        }
    }
}

/// `AiAllocationInfo`
#[derive(Debug)]
pub struct AllyAi {
    pub aiId: i64,
    pub individuality: i64,
    /// `applySvtType`; empty for everyone.
    pub kinds: Vec<Support>,
}

impl AllyAi {
    fn new(o: &Obj) -> AllyAi {
        let kinds: Vec<&str> = o.get("applySvtType").and_then(Value::as_array).into_iter().flatten().filter_map(|x| x.as_str()).collect();
        let kind = |k: &&str| match *k {
            "own" => Some(Support::none),
            "friend" => Some(Support::friend),
            "npc" => Some(Support::npc),
            _ => None,
        };
        AllyAi {
            // shortcut: the first of `aiIds`; one story battle of 50 names two
            aiId: l_or(o, "aiIds").first().copied().unwrap_or(0),
            individuality: opt_obj(o, "individuality").map_or(0, |t| int_or(t, "id", 0)),
            kinds: if kinds.contains(&"all") { vec![] } else { kinds.iter().filter_map(kind).collect() },
        }
    }
}

#[derive(Debug)]
pub struct Stage {
    pub wave: i64,
    pub enemyFieldPosCount: i64,
    pub enemyActCount: Option<i64>,
    pub NoEntryIds: Vec<i64>,
    pub call: Vec<i64>,
    pub fieldAis: Vec<i64>,
    /// AIs for the players' servants, see `AllyAi`.
    pub allyAis: Vec<AllyAi>,
    /// The last turn of the wave, 0 for none, and whether reaching its end is a win.
    pub turnLimit: i64,
    pub limitWins: bool,
    pub enemyAutoTargetOrder: Option<Vec<i64>>,
    pub enemyEntryOrder: Option<Vec<i64>>,
    /// `BattleData.enemyDecks`, plus the main deck under `enemy`.
    pub decks: HashMap<DeckType, Vec<Enemy>>,
}

impl Stage {
    fn new(o: &Obj) -> Stage {
        let none = Obj::new();
        let script = opt_obj(o, "originalScript").unwrap_or(&none);
        let mut decks: HashMap<DeckType, Vec<Enemy>> = HashMap::default();
        for e in objs(o, "enemies").map(Enemy::new) {
            use DeckType::*;
            if matches!(e.deck, change | skillShift | missionTargetSkillShift) {
                decks.entry(shift).or_default().push(e.clone());
            }
            decks.entry(e.deck).or_default().push(e);
        }
        Stage {
            wave: int_or(o, "wave", 0),
            enemyFieldPosCount: int_or(o, "enemyFieldPosCount", 3),
            enemyActCount: int(o, "enemyActCount"),
            NoEntryIds: l_or(o, "NoEntryIds"),
            call: l_or(o, "call"),
            allyAis: objs(o, "aiAllocations").map(AllyAi::new).collect(),
            turnLimit: int_or(o, "turn", 0),
            limitWins: text(o, "limitAct") == Some("win"),
            fieldAis: objs(o, "fieldAis").map(|a| int_or(a, "id", 0)).collect(),
            enemyAutoTargetOrder: script_list(script, "enemyAutoTargetOrder"),
            enemyEntryOrder: script_list(script, "enemyEntryOrder"),
            decks,
        }
    }
}

/// `QuestPhase`
#[derive(Debug)]
pub struct Quest {
    pub id: i64,
    pub phase: i64,
    pub warId: i64,
    /// `war?.eventId`
    pub eventId: Option<i64>,
    pub logicEventId: Option<i64>,
    /// Some point buff of the war's event has a level.
    pub hasLvPointBuff: bool,
    /// `questIndividuality`
    pub individuality: Vec<i64>,
    pub enemyImmediateAppear: bool,
    pub noSpells: bool,
    pub noMasterSkills: bool,
    pub isUseGrandBoard: bool,
    pub IgnoreBattlePointUp: Vec<i64>,
    /// Merged `overwriteEquipSkills`: (skill id, lv)
    pub overwriteEquip: Vec<(i64, i64)>,
    pub openedAt: i64,
    pub closedAt: i64,
    pub stages: Vec<Stage>,
}

struct War {
    eventId: i64,
    /// `eventReal?.id`
    eventReal: Option<i64>,
}

fn war(id: i64) -> Option<War> {
    let g = game();
    let o = raw_obj(g.wars_raw.get(&id)?);
    let own = int_or(&o, "eventId", 0);
    let mapped = || opt_obj(&g.constJson, "extraWarEventMapping").and_then(|m| int(m, &id.to_string())).unwrap_or(0);
    let flags = o.get("flags").and_then(Value::as_array);
    let main = (100..1000).contains(&id) || flags.is_some_and(|f| f.iter().any(|x| x.as_str() == Some("mainScenario")));
    Some(War {
        eventId: if own == 0 { mapped() } else { own },
        eventReal: Some(own).filter(|e| !main && g.events_raw.contains_key(e)),
    })
}

impl Quest {
    /// Build a quest from its JSON. The result is never freed, so load each quest once.
    pub fn leak(o: &Obj, disable_event: bool) -> &'static Quest {
        let g = game();
        let none = Obj::new();
        let extra = opt_obj(o, "extraDetail").unwrap_or(&none);
        let id = int_or(o, "id", -1);
        let mut individuality = traits(o.get("individuality")).unwrap_or_default();
        if let Some(p) = traits(o.get("phaseIndividuality")) {
            individuality = opt_obj(o, "battleBg").and_then(|b| traits(b.get("individuality"))).unwrap_or_default();
            individuality.extend(p.iter().filter(|t| **t >= 0));
            individuality.retain(|t| !p.contains(&-t.abs()) || *t == 0);
        }
        let mut warId = int_or(o, "warId", 0);
        if disable_event {
            warId = 0;
            individuality.retain(|t| !matches!(t / 1000, 94000 | 95000));
        }
        let w = war(warId);
        let logicEventId = if disable_event {
            None
        } else {
            w.as_ref().and_then(|w| w.eventReal).or_else(|| {
                g.questGroups.iter().find(|q| q.0 == id && q.1 == "eventQuest" && q.2 != 0).map(|q| q.2)
            })
        };
        let hasLv = |e: i64| g.events_raw.get(&e).is_some_and(|r| objs(&raw_obj(r), "pointBuffs").any(|p| int_or(p, "lv", 0) > 0));
        let equip = |k: &str| -> Vec<(i64, i64)> {
            opt_obj(extra, k).map_or(vec![], |e| objs(e, "skills").map(|s| (int_or(s, "id", 0), int_or(s, "lv", 0))).collect())
        };
        let mut overwriteEquip = equip("addEquipSkills");
        overwriteEquip.reverse();
        overwriteEquip.extend(equip("overwriteEquipSkills"));
        let flag = |f: &str| o.get("flags").and_then(Value::as_array).is_some_and(|l| l.iter().any(|x| x.as_str() == Some(f)));
        leak(Quest {
            id,
            phase: int_or(o, "phase", 0),
            warId,
            hasLvPointBuff: w.as_ref().is_some_and(|w| hasLv(w.eventId)),
            eventId: w.map(|w| w.eventId),
            logicEventId,
            individuality,
            enemyImmediateAppear: flag("enemyImmediateAppear"),
            noSpells: flag("disableCommandSpeel"),
            noMasterSkills: flag("disableMasterSkill"),
            isUseGrandBoard: int(extra, "isUseGrandBoard") == Some(1),
            IgnoreBattlePointUp: l_or(extra, "IgnoreBattlePointUp"),
            overwriteEquip,
            openedAt: int_or(o, "openedAt", 0),
            closedAt: int_or(o, "closedAt", 0),
            stages: objs(o, "stages").map(Stage::new).collect(),
        })
    }

    /// A quest phase that ships with the game data.
    pub fn bundled(id: i64, phase: i64, disable_event: bool) -> Option<&'static Quest> {
        static MADE: LazyLock<Mutex<HashMap<(i64, bool), &'static Quest>>> = LazyLock::new(Default::default);
        let key = id * 100 + phase;
        let raw = game().phases_raw.get(&key)?;
        Some(MADE.lock().unwrap().entry((key, disable_event)).or_insert_with(|| Quest::leak(&raw_obj(raw), disable_event)))
    }

    pub fn max_wave(&self) -> i64 {
        self.stages.iter().map(|s| s.wave).max().unwrap_or(-1)
    }
}
