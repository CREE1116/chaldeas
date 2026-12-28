//! Port of app/battle/models/user.dart: a party in the app's stored team format.
use crate::board;
use crate::exec::check_releases;
use crate::gamedata::*;
use crate::quest::Quest;
use crate::svt::{grand_detail, Equip};
use crate::valsrc::Obj;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

/// `SupportSvtType`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Support {
    #[default]
    none,
    friend,
    npc,
}

impl Support {
    pub fn is_support(self) -> bool {
        self != Support::none
    }
}

/// `ClassBoardStatisticsData`
#[derive(Clone, Debug, Default)]
pub struct BoardData {
    pub grandBondEquipSkillChange: bool,
    pub squares: Vec<i64>,
    pub grandSquares: Vec<i64>,
    /// (type, classId, typeVal)
    pub statistics: Vec<(i64, i64, i64)>,
}

impl BoardData {
    fn new(o: &Obj) -> BoardData {
        BoardData {
            grandBondEquipSkillChange: flag(o, "grandBondEquipSkillChange"),
            squares: l_or(o, "classBoardSquares"),
            grandSquares: l_or(o, "grandClassBoardSquares"),
            statistics: objs(o, "classStatistics").map(|s| (int_or(s, "type", 0), int_or(s, "classId", 0), int_or(s, "typeVal", 0))).collect(),
        }
    }
    /// `getClassStatVal`
    pub fn class_stat_val(&self, ty: i64, targets: &[i64]) -> i64 {
        let of = |ids: &'_ [i64]| -> Vec<i64> {
            self.statistics.iter().filter(|s| s.0 == ty && ids.contains(&s.1)).map(|s| s.2).collect()
        };
        if ty != 1 {
            return of(targets).iter().sum();
        }
        let one = |t: &i64| {
            let own = [*t];
            of(board::of_class(*t).map_or(&own[..], |b| &b.classes)).into_iter().fold(0, i64::max)
        };
        targets.iter().map(one).sum()
    }
}

/// `PlayerSvtData`
#[derive(Clone, Debug)]
pub struct Player {
    pub svt: &'static Servant,
    pub transformSvt: Option<&'static Servant>,
    pub limitCount: i64,
    pub skillLvs: Vec<i64>,
    pub skills: Vec<Option<&'static NiceSkill>>,
    pub appendLvs: Vec<i64>,
    pub disabledExtraSkills: Vec<i64>,
    pub allowedExtraSkills: Vec<i64>,
    pub customPassives: Vec<(&'static Skill, i64)>,
    pub tdLv: i64,
    pub td: Option<&'static Td>,
    pub lv: i64,
    pub bondLv: i64,
    pub atkFou: i64,
    pub hpFou: i64,
    pub fixedAtk: Option<i64>,
    pub fixedHp: Option<i64>,
    pub equips: [Option<Equip>; 3],
    pub support: Support,
    pub cardStrengthens: Vec<i64>,
    pub commandCodes: Vec<Option<&'static CommandCode>>,
    pub grandSvt: bool,
    pub board: BoardData,
}

fn flag(o: &Obj, k: &str) -> bool {
    o.get(k).and_then(Value::as_bool).unwrap_or(false)
}

/// Dart's `List.generate(n, (i) => l.getOrNull(i) ?? or)`
fn fill<T: Clone>(l: Vec<T>, n: usize, or: T) -> Vec<T> {
    l.into_iter().chain(std::iter::repeat(or)).take(n).collect()
}

/// A list whose entries may be null.
fn opt_ints(o: &Obj, k: &str) -> Vec<Option<i64>> {
    o.get(k).and_then(Value::as_array).into_iter().flatten().map(crate::valsrc::as_int).collect()
}

impl Player {
    /// `PlayerSvtData.fromStoredData`; `None` for an empty slot.
    /// `bondLv` is one key more than the app stores: the app always replays with 5.
    pub fn from_json(o: &Obj) -> Result<Option<Player>, String> {
        let g = game();
        let id = int_or(o, "svtId", 0);
        if id == 0 {
            return Ok(None);
        }
        let svt = g.servant(id).ok_or_else(|| format!("servant {id} is not in the game data"))?;
        let saved = svt.saveTransform.unwrap_or(0);
        let transformSvt = if int_or(o, "transformVal", 0) > 0 && saved != 0 {
            Some(g.servant(saved).ok_or_else(|| format!("transform {saved} of servant {id} is not in the game data"))?)
        } else {
            None
        };
        let disp = transformSvt.unwrap_or(svt);
        let skill = |k: Option<i64>| -> Result<Option<&'static NiceSkill>, String> {
            let Some(k) = k.filter(|k| *k != 0) else { return Ok(None) };
            let own = disp.skills.iter().rev().find(|s| s.id == k).copied();
            own.or_else(|| {
                let base = g.skill(k)?;
                Some(leak(NiceSkill { base, svt: base.skillSvts.first().cloned().unwrap_or_default(), extraPassive: vec![] }))
            })
            .map(Some)
            .ok_or_else(|| format!("skill {k} is not in the game data: add it with add_skill"))
        };
        let skillIds = fill(opt_ints(o, "skillIds"), 3, None);
        let tdId = int_or(o, "tdId", 0);
        let td = match tdId {
            0 => None,
            _ => Some(
                (disp.noblePhantasms.iter().rev().find(|t| t.id == tdId).copied())
                    .or_else(|| g.added_td(tdId))
                    .ok_or_else(|| format!("noble phantasm {tdId} is not in the game data: add it with add_td"))?,
            ),
        };
        let equip = |e: Option<&Obj>| -> Result<Option<Equip>, String> {
            let Some((e, id)) = e.and_then(|e| Some((e, int(e, "id").filter(|i| *i != 0)?))) else { return Ok(None) };
            let ce = g.craft_essence(id).ok_or_else(|| format!("craft essence {id} is not in the game data"))?;
            Ok(Some(Equip::new(ce, flag(e, "limitBreak"), int_or(e, "lv", 0))))
        };
        let old = serde_json::json!({"id": o.get("ceId"), "limitBreak": flag(o, "ceLimitBreak"), "lv": int_or(o, "ceLv", 0)});
        let lvs = l_or(o, "customPassiveLvs");
        let customPassives = objs(o, "customPassives")
            .enumerate()
            .map(|(i, s)| {
                let k = g.skill(int_or(s, "id", 0)).unwrap_or_else(|| Skill::leak(s));
                (k, lvs.get(i).copied().unwrap_or(k.max_lv()).clamp(1, k.max_lv().max(1)))
            })
            .collect();
        Ok(Some(Player {
            svt,
            transformSvt,
            limitCount: int_or(o, "limitCount", 4),
            skillLvs: ints(o.get("skillLvs")).unwrap_or_else(|| vec![10; 3]),
            skills: skillIds.into_iter().map(skill).collect::<Result<_, _>>()?,
            appendLvs: fill(l_or(o, "appendLvs"), 5, 0),
            disabledExtraSkills: l_or(o, "disabledExtraSkills"),
            allowedExtraSkills: l_or(o, "allowedExtraSkills"),
            customPassives,
            tdLv: int_or(o, "tdLv", 5),
            td,
            lv: int_or(o, "lv", 1),
            bondLv: int_or(o, "bondLv", 5),
            atkFou: int_or(o, "atkFou", 1000),
            hpFou: int_or(o, "hpFou", 1000),
            fixedAtk: int(o, "fixedAtk"),
            fixedHp: int(o, "fixedHp"),
            equips: [equip(opt_obj(o, "equip1").or(old.as_object()))?, equip(opt_obj(o, "equip2"))?, equip(opt_obj(o, "equip3"))?],
            support: match text(o, "supportType") {
                Some("friend") => Support::friend,
                Some("npc") => Support::npc,
                _ => Support::none,
            },
            cardStrengthens: fill(l_or(o, "cardStrengthens"), 5, 0),
            commandCodes: fill(opt_ints(o, "commandCodeIds"), 5, None).into_iter().map(|c| g.command_code(c?)).collect(),
            grandSvt: flag(o, "grandSvt"),
            board: opt_obj(o, "classBoardData").map(BoardData::new).unwrap_or_default(),
        }))
    }

    pub fn disp_svt(&self) -> &'static Servant {
        self.transformSvt.unwrap_or(self.svt)
    }

    /// `activeExtraPassives`
    pub fn active_extra_passives(&self, quest: &Quest) -> Vec<&'static Skill> {
        let svt = self.disp_svt();
        if svt.extraPassive.is_empty() {
            return vec![];
        }
        let event = quest.logicEventId.unwrap_or(0);
        let mut traits = svt.get_individuality(event, self.limitCount);
        if self.grandSvt {
            traits.extend(grand_detail(svt.classId).map_or(&[][..], |g| &g.adjustIndividuality));
        }
        let hidden: Vec<i64> = game().limit_hides(svt.id, Some(self.limitCount)).iter().flat_map(|h| h.addPassives.clone()).collect();
        let mut slots: BTreeMap<i64, (i64, &'static Skill)> = BTreeMap::new();
        for k in &svt.extraPassive {
            if hidden.contains(&k.id) {
                continue;
            }
            for row in &k.extraPassive {
                if slots.get(&row.num).is_some_and(|c| c.0 >= row.priority) {
                    continue;
                }
                if self.passive_matches(row, quest, event, &traits) {
                    slots.insert(row.num, (row.priority, k.base));
                }
            }
        }
        slots.into_values().map(|x| x.1).collect()
    }

    /// `ExtraPassive.matches`
    fn passive_matches(&self, p: &ExtraPassive, quest: &Quest, event: i64, traits: &[i64]) -> bool {
        const NEVER_CLOSED: i64 = 1800000000;
        if p.eventId != 0 || p.otherValidEventId != 0 {
            if event == 0 || (p.eventId != event && p.otherValidEventId != event) {
                return false;
            }
        } else if p.endedAt < NEVER_CLOSED || p.endedAt - p.startedAt < 90 * 86400 {
            return false;
        }
        let (start, end) = (quest.openedAt, quest.closedAt);
        if p.endedAt < start || (end > 0 && p.startedAt > end) {
            return false;
        }
        if self.support.is_support() && p.flag & 0x40 != 0 {
            return false;
        }
        if p.condLv > self.lv || (self.limitCount <= 4 && p.condLimitCount > self.limitCount) || p.condFriendshipRank > self.bondLv {
            return false;
        }
        if p.condIndividuality.as_ref().is_some_and(|l| !l.iter().all(|t| traits.contains(t))) {
            return false;
        }
        let window = |group: i64| {
            let mut lo = start.max(p.startedAt);
            let mut hi = if end > 0 && end < p.endedAt { end } else { p.endedAt };
            for c in p.releaseConditions.iter().filter(|c| c.condGroup == group) {
                match c.condType.as_str() {
                    "date" if c.condNum > lo => lo = c.condNum,
                    "beforeSpecifiedDate" if c.condNum <= hi => hi = c.condNum - 1,
                    _ => {}
                }
            }
            (lo, hi)
        };
        check_releases(&p.releaseConditions, |c| {
            let (lo, hi) = window(c.condGroup);
            if lo > hi {
                return Some(false);
            }
            match c.condType.as_str() {
                "exchangeSvt" | "shopFlagOn" => Some(false),
                "date" | "beforeSpecifiedDate" => Some(true),
                _ => None,
            }
        }) != Some(false)
    }
}

/// `BattleTeamFormation` + `MysticCodeData`
#[derive(Clone, Debug, Default)]
pub struct Team {
    pub svts: Vec<Option<Arc<Player>>>,
    /// Only when enabled.
    pub mysticCode: Option<(&'static MysticCode, i64)>,
}

impl Team {
    pub fn from_json(o: &Obj) -> Result<Team, String> {
        let list = |k: &str| o.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
        let mut slots = list("svts");
        if slots.is_empty() {
            slots = fill(list("onFieldSvts"), 3, Value::Null);
            slots.extend(fill(list("backupSvts"), 3, Value::Null));
        }
        let n = slots.len().max(6);
        let svts = fill(slots, n, Value::Null)
            .iter()
            .map(|s| Ok(s.as_object().map_or(Ok(None), Player::from_json)?.map(Arc::new)))
            .collect::<Result<_, String>>()?;
        let mysticCode = opt_obj(o, "mysticCode").and_then(|m| {
            let lv = int_or(m, "level", 0);
            Some((game().mystic_code(int(m, "mysticCodeId")?)?, lv)).filter(|_| lv > 0)
        });
        Ok(Team { svts, mysticCode })
    }
}

/// `EventPointBuff`
#[derive(Clone, Debug)]
pub struct PointBuff {
    pub lv: i64,
    pub value: i64,
    pub funcIds: Vec<i64>,
}

/// `BattleOptionsRuntime`
#[derive(Clone, Debug)]
pub struct Options {
    pub simulateAi: bool,
    /// Enemies act and carry their own servant data.
    pub simulateEnemy: bool,
    pub random: i64,
    pub threshold: i64,
    pub tailoredExecution: bool,
    /// The master's gender (`db.curUser.isGirl`).
    pub isGirl: bool,
    pub pointBuffs: BTreeMap<i64, PointBuff>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            simulateAi: false,
            simulateEnemy: false,
            random: game().consts.attackRateRandomMin,
            threshold: 1000,
            tailoredExecution: false,
            isGirl: true,
            pointBuffs: BTreeMap::new(),
        }
    }
}

impl Options {
    /// Set the options that `o` has.
    pub fn update(&mut self, o: &Obj) -> Result<(), String> {
        let set = |x: &mut bool, k: &str| *x = o.get(k).and_then(Value::as_bool).unwrap_or(*x);
        set(&mut self.simulateAi, "simulateAi");
        set(&mut self.simulateEnemy, "simulateEnemy");
        set(&mut self.tailoredExecution, "tailoredExecution");
        set(&mut self.isGirl, "isGirl");
        self.random = int_or(o, "random", self.random);
        self.threshold = int_or(o, "threshold", self.threshold);
        if let Some(m) = opt_obj(o, "pointBuffs") {
            self.pointBuffs.clear();
            for (group, id) in m {
                let id = crate::valsrc::as_int(id).unwrap_or(0);
                let group = group.parse().map_err(|_| format!("pointBuffs: bad group {group}"))?;
                self.pointBuffs.insert(group, point_buff(id).ok_or_else(|| format!("event point buff {id} not found"))?);
            }
        }
        Ok(())
    }
}

fn point_buff(id: i64) -> Option<PointBuff> {
    game().events_raw.values().find_map(|r| {
        let o = raw_obj(r);
        let p = objs(&o, "pointBuffs").find(|p| int(p, "id") == Some(id))?;
        Some(PointBuff { lv: int_or(p, "lv", 0), value: int_or(p, "value", 0), funcIds: l_or(p, "funcIds") })
    })
}
