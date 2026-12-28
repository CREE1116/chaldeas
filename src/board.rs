//! Port of models/gamedata/class_board.dart and the shared look-ups for equips and event points.
use crate::enums::*;
use crate::gamedata::*;
use crate::vals::DataVals;
use serde_json::json;
use crate::fast::HashMap;
use std::sync::{LazyLock, Mutex};

#[derive(Debug)]
pub struct Grand {
    pub grandClassId: i64,
    pub adjustIndividuality: Vec<i64>,
}

/// `grandGraphDetails`: base class id -> details
pub fn grands() -> &'static HashMap<i64, Grand> {
    static G: LazyLock<HashMap<i64, Grand>> = LazyLock::new(|| {
        let g = game();
        let mut rows: Vec<_> = g.grands_raw.iter().collect();
        rows.sort_by_key(|r| *r.0);
        let mut m = HashMap::default();
        for (_, r) in rows {
            for d in objs(&raw_obj(r), "details") {
                let grand = Grand {
                    grandClassId: int_or(d, "grandClassId", 0),
                    adjustIndividuality: traits(d.get("adjustIndividuality")).unwrap_or_default(),
                };
                m.insert(int_or(d, "baseClassId", 0), grand);
            }
        }
        m
    });
    &G
}

enum Target {
    Skill(&'static NiceSkill),
    Spell(i64),
}

pub struct Board {
    pub id: i64,
    pub classes: Vec<i64>,
    /// (square id, target, upSkillLv)
    squares: Vec<(i64, Target, i64)>,
}

struct Boards {
    boards: Vec<Board>,
    spells: HashMap<i64, &'static Skill>,
}

static BOARDS: LazyLock<Boards> = LazyLock::new(|| {
    let mut rows: Vec<_> = game().boards_raw.iter().collect();
    rows.sort_by_key(|r| *r.0);
    let mut spells = HashMap::default();
    let boards = rows
        .into_iter()
        .map(|(id, r)| {
            let o = raw_obj(r);
            let squares = objs(&o, "squares")
                .filter_map(|s| {
                    let target = if let Some(k) = opt_obj(s, "targetSkill") {
                        Target::Skill(NiceSkill::leak(k))
                    } else {
                        let c = opt_obj(s, "targetCommandSpell")?;
                        let id = int_or(c, "id", 0);
                        spells.entry(id).or_insert_with(|| {
                            let functions: Vec<_> = objs(c, "functions").map(Func::new).collect();
                            let coolDown = vec![0; functions.len()];
                            let blank = Skill::new(json!({"id": -id}).as_object().unwrap());
                            leak(Skill { coolDown, functions, ..blank })
                        });
                        Target::Spell(id)
                    };
                    Some((int_or(s, "id", 0), target, int_or(s, "upSkillLv", 0)))
                })
                .collect();
            Board { id: *id, classes: objs(&o, "classes").map(|c| int_or(c, "classId", 0)).collect(), squares }
        })
        .collect();
    Boards { boards, spells }
});

/// `ClassBoard.getClassBoard`
pub fn of_class(class: i64) -> Option<&'static Board> {
    BOARDS.boards.iter().find(|b| b.classes.contains(&class))
}

/// The skill of a class board's command spell upgrade.
pub fn command_spell(id: i64) -> Option<&'static Skill> {
    BOARDS.spells.get(&id).copied()
}

impl Board {
    pub fn to_skill(&self, enhanced: &[i64]) -> Option<&'static Skill> {
        type Made = HashMap<(i64, Vec<i64>), Option<&'static Skill>>;
        static MADE: LazyLock<Mutex<Made>> = LazyLock::new(Default::default);
        let key = (self.id, enhanced.to_vec());
        if let Some(k) = MADE.lock().unwrap().get(&key) {
            return *k;
        }
        let made = self.make_skill(enhanced);
        MADE.lock().unwrap().insert(key, made);
        made
    }

    fn make_skill(&self, enhanced: &[i64]) -> Option<&'static Skill> {
        let mut skills: Vec<(&'static NiceSkill, i64)> = vec![];
        let mut spells: Vec<(i64, i64)> = vec![];
        for (id, target, up) in &self.squares {
            if !enhanced.contains(id) {
                continue;
            }
            match target {
                Target::Skill(k) => match skills.iter_mut().find(|x| x.0.id == k.id) {
                    Some(x) => x.1 += up,
                    None => skills.push((k, *up)),
                },
                Target::Spell(k) => match spells.iter_mut().find(|x| x.0 == *k) {
                    Some(x) => x.1 += up,
                    None => spells.push((*k, *up)),
                },
            }
        }
        let mut functions = vec![];
        for (k, lv) in skills {
            let lv = lv.clamp(0, k.max_lv());
            if lv == 0 {
                continue;
            }
            for f in &k.functions {
                let mut f = f.clone();
                f.svals[0] = Some(vec![f.first()[lv as usize - 1]]);
                functions.push(f);
            }
        }
        for (id, lv) in spells {
            let lv = lv.clamp(0, command_spell(id)?.max_lv());
            if lv == 0 {
                continue;
            }
            let o = json!({
                "funcId": -id,
                "funcType": "addState",
                "funcTargetType": "self",
                "svals": [{"Turn": -1, "Count": -1, "Rate": 5000, "Value": id, "Value2": lv}],
            });
            let vals = DataVals::leak(o["svals"][0].as_object().unwrap());
            let blank = Buff::leak(json!({"id": -id}).as_object().unwrap());
            let buff = leak(Buff { ty: BuffType::classboardCommandSpellAfterFunction, ..blank.clone() });
            let base = BaseFunc::leak(o.as_object().unwrap());
            let base = leak(BaseFunc { buffs: vec![buff], ..base.clone() });
            functions.push(Func { base, svals: [Some(vec![vals]), None, None, None, None] });
        }
        if functions.is_empty() {
            return None;
        }
        let class_trait = |c: &i64| game().classInfo.get(c).map(|i| i.individuality).filter(|t| *t > 0);
        Some(leak(Skill {
            id: -1000000,
            ty: SkillType::passive,
            coolDown: vec![0],
            individuality: None,
            actIndividuality: self.classes.iter().filter_map(class_trait).collect(),
            script: None,
            functions,
            skillSvts: vec![],
        }))
    }
}

/// `CraftEssence.getActivatedSkills`: per skill num, the skills in force.
pub fn activated_skills(ce: &CraftEssence, mlb: bool) -> Vec<(i64, Vec<&'static Skill>)> {
    let mut l: Vec<_> = ce.skills.clone();
    l.sort_by_key(|k| (k.svt.num, k.svt.priority));
    let mut r: Vec<(i64, Vec<&'static NiceSkill>)> = vec![];
    for k in l {
        match r.last_mut().filter(|x| x.0 == k.svt.num) {
            Some(x) => x.1.push(k),
            None => r.push((k.svt.num, vec![k])),
        }
    }
    let want = if mlb { 4 } else { 0 };
    r.into_iter()
        .map(|(num, mut l)| {
            if l.iter().any(|k| k.svt.condLimitCount == want) {
                l.retain(|k| k.svt.condLimitCount == want);
            }
            (num, l.into_iter().map(|k| k.base).collect())
        })
        .collect()
}

/// `eventPointBuffGroupSkillNumMap`: the group whose skill num is `num`.
pub fn point_buff_group(event: i64, num: i64) -> Option<i64> {
    let m = opt_obj(opt_obj(&game().constJson, "eventPointBuffGroupSkillNumMap")?, &event.to_string())?;
    m.iter().find(|(_, v)| v.as_i64() == Some(num)).and_then(|(k, _)| k.parse().ok())
}
