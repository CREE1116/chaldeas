//! Chaldea's game data, read from the official JSON files. Loaded objects are leaked and shared.
use crate::ai::AiSet;
use crate::enums::*;
use crate::vals::DataVals;
use crate::valsrc::{as_int, Obj};
use serde_json::{value::RawValue, Map, Value};
use crate::fast::HashMap;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

// ---------------------------------------------------------------- JSON helpers

/// `TraitConverter`: `{"id": 1, "negative": true}`, `1` or `"1"`.
pub fn trait_id(v: &Value) -> Option<i64> {
    match v {
        Value::String(s) => s.trim().parse().ok(),
        Value::Object(o) => {
            let id = o.get("id").and_then(as_int)?;
            let neg = id < 0 || o.get("negative").and_then(Value::as_bool).unwrap_or(false);
            Some(if neg { -id.abs() } else { id })
        }
        _ => as_int(v),
    }
}

/// `TraitListConverter`
pub fn traits(v: Option<&Value>) -> Option<Vec<i64>> {
    match v? {
        Value::Null => None,
        Value::Array(a) => Some(a.iter().filter_map(trait_id).collect()),
        Value::String(s) => Some(s.split(['/', ',']).filter_map(|x| x.trim().parse().ok()).collect()),
        v => as_int(v).map(|x| vec![x]),
    }
}

fn traits2(v: Option<&Value>) -> Option<Vec<Vec<i64>>> {
    Some(v?.as_array()?.iter().filter_map(|x| traits(Some(x))).collect())
}

pub fn ints(v: Option<&Value>) -> Option<Vec<i64>> {
    Some(v?.as_array()?.iter().filter_map(as_int).collect())
}

pub fn objs<'a>(o: &'a Obj, k: &str) -> impl Iterator<Item = &'a Obj> {
    o.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object)
}

pub fn opt_obj<'a>(o: &'a Obj, k: &str) -> Option<&'a Obj> {
    o.get(k).and_then(Value::as_object)
}

pub fn int(o: &Obj, k: &str) -> Option<i64> {
    o.get(k).and_then(as_int)
}

pub fn int_or(o: &Obj, k: &str, d: i64) -> i64 {
    int(o, k).unwrap_or(d)
}

pub fn text<'a>(o: &'a Obj, k: &str) -> Option<&'a str> {
    o.get(k).and_then(Value::as_str)
}

/// `DataScriptBase.toInt`
pub fn script_int(o: &Obj, k: &str) -> Option<i64> {
    match o.get(k)? {
        Value::Bool(b) => Some(*b as i64),
        v => as_int(v),
    }
}

/// `CardTypeConverter`
pub fn card_type(v: Option<&Value>) -> i64 {
    match v {
        None | Some(Value::Null) => 0,
        Some(Value::String(s)) => s.parse().unwrap_or(match s.as_str() {
            "arts" => 1,
            "buster" => 2,
            "quick" => 3,
            "extra" | "addattack" => 4,
            "blank" => 5,
            "weak" => 10,
            "strength" => 11,
            "weakalt1" => 21,
            "weakalt2" => 22,
            "busteralt1" => 60,
            "extra2" | "addattack2" => 104,
            _ => 0,
        }),
        Some(v) => as_int(v).unwrap_or(0),
    }
}

pub fn leak<T>(x: T) -> &'static T {
    Box::leak(Box::new(x))
}

fn merged(base: &Obj, over: &Obj) -> Obj {
    let mut r = base.clone();
    r.extend(over.iter().map(|(k, v)| (k.clone(), v.clone())));
    r
}

pub fn parse_func_type(s: &str) -> FuncType {
    FuncType::from_name(s).unwrap_or(match s {
        "damageNpAndCheckIndividuality" => FuncType::damageNpAndOrCheckIndividuality,
        "addStateFuncType169" => FuncType::addStateUserEquipSkillAvailable,
        "addStateFuncType170" => FuncType::addStateShortUserEquipSkillAvailable,
        _ => FuncType::unknown,
    })
}

pub fn parse_buff_type(s: &str) -> BuffType {
    match s {
        "commandattackFunction" => BuffType::commandattackAfterFunction,
        "upDefencecommanDamage" => BuffType::upDefenceCommanddamage,
        "downDefencecommanDamage" => BuffType::downDefenceCommanddamage,
        "attackFunction" => BuffType::attackAfterFunction,
        "commandcodeattackFunction" => BuffType::commandcodeattackBeforeFunction,
        _ => BuffType::from_name(s).unwrap_or(BuffType::unknown),
    }
}

fn parse_buff_action(v: Option<&Value>) -> BuffAction {
    match v {
        None | Some(Value::Null) => BuffAction::none,
        Some(Value::String(s)) => match s.as_str() {
            "functionCommandattack" => BuffAction::functionCommandattackAfter,
            "functionAttack" => BuffAction::functionAttackAfter,
            "functionCommandcodeattack" => BuffAction::functionCommandcodeattackBefore,
            "selfdamage" => BuffAction::damageDef,
            s => BuffAction::from_name(s).unwrap_or(BuffAction::unknown),
        },
        Some(v) => as_int(v).and_then(BuffAction::from_value).unwrap_or(BuffAction::unknown),
    }
}

pub fn parse_attribute(s: Option<&str>) -> ServantSubAttribute {
    match s {
        Some("ground") => ServantSubAttribute::earth,
        Some(s) => ServantSubAttribute::from_name(s).unwrap_or(ServantSubAttribute::none),
        None => ServantSubAttribute::none,
    }
}

/// `SvtClassConverter.parseClassId`
fn class_id(k: &str) -> i64 {
    k.parse().unwrap_or_else(|_| match k {
        "alterEgo" => 10,
        "beast" => 33,
        _ => SvtClass::from_name(k).map_or(0, |c| c.value()),
    })
}

// ---------------------------------------------------------------- buffs and functions

type Relation = HashMap<i64, HashMap<i64, (i64, ClassRelationOverwriteType)>>;

#[derive(Clone, Debug, Default)]
pub struct CondBuffValue {
    pub buffType: Option<i64>,
    pub condValue: Option<String>,
    pub buffIndividualitie: Option<Vec<i64>>,
    pub buffCheckIndvType: Option<i64>,
    pub valueCondTargetType: Option<i64>,
    pub filterActivePassive: Option<i64>,
    pub filterSubStateEnable: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct BuffConvert {
    pub targetLimit: BuffConvertLimitType,
    pub convertType: BuffConvertType,
    pub targetBuffs: Vec<&'static Buff>,
    pub targetIndividualities: Vec<i64>,
    pub convertBuffs: Vec<&'static Buff>,
}

#[derive(Clone, Debug, Default)]
pub struct BuffScript {
    /// `originalScript` is there and not empty.
    pub has_source: bool,
    pub checkIndvType: Option<i64>,
    pub CheckOpponentBuffTypes: Option<Vec<BuffType>>,
    pub relation: Option<(Relation, Relation)>,
    pub convert: Option<BuffConvert>,
    pub INDIVIDUALITIE: Option<i64>,
    pub INDIVIDUALITIE_COUNT_ABOVE: Option<i64>,
    pub INDIVIDUALITIE_COUNT_BELOW: Option<i64>,
    pub INDIVIDUALITIE_AND: Option<Vec<i64>>,
    pub INDIVIDUALITIE_OR: Option<Vec<i64>>,
    pub INDIVIDUALITIE_MULTI_OR: Option<Vec<BuffScript>>,
    pub individualityCondTargetType: Option<i64>,
    pub individualityTargetCount: String,
    pub UpBuffRateBuffIndiv: Option<Vec<i64>>,
    pub TargetIndiv: Option<i64>,
    pub DamageRelease: Option<i64>,
    pub HP_LOWER: Option<i64>,
    pub HP_HIGHER: Option<i64>,
    pub IncludeIgnoreIndividuality: Option<i64>,
    pub ProgressSelfTurn: Option<i64>,
    pub extendLowerLimit: Option<i64>,
    pub useFirstTimeInTurn: Option<i64>,
    pub fromMasterEquip: Option<i64>,
    pub fromCommandSpell: Option<i64>,
    pub ExcludeUnSubStateIndiv: Option<i64>,
    pub IndvAddBuffPassive: Option<i64>,
    pub ckSelfCountIndividuality: Option<Vec<i64>>,
    pub ckOpCountIndividuality: Option<Vec<i64>>,
    pub ckIndvCountAbove: Option<i64>,
    pub ckIndvCountBelow: Option<i64>,
    pub condGrantorRelativePosition: Option<i64>,
    pub NotPierceIndividuality: Option<Vec<Vec<i64>>>,
    pub condBuffValue: Option<Vec<CondBuffValue>>,
}

impl BuffScript {
    pub fn check_indv_type_and(&self) -> bool {
        matches!(self.checkIndvType, Some(1 | 3))
    }

    fn new(script: &Obj, src: &Obj) -> BuffScript {
        let i = |k| script_int(src, k);
        let list = |k: &str| match src.get(k)? {
            Value::String(s) if s.trim().is_empty() => Some(vec![]),
            Value::String(s) => Some(s.split("/,").filter_map(|x| x.parse().ok()).collect()),
            v => ints(Some(v)),
        };
        let rel = |k: &str| -> Relation {
            let mut out = Relation::default();
            for (c1, d) in opt_obj(opt_obj(script, "relationId").unwrap(), k).into_iter().flatten() {
                let row = out.entry(class_id(c1)).or_default();
                row.clear();
                for (c2, x) in d.as_object().into_iter().flatten() {
                    let Some(x) = x.as_object() else { continue };
                    let ty = text(x, "type").and_then(ClassRelationOverwriteType::from_name).expect("relation overwrite type");
                    row.insert(class_id(c2), (int_or(x, "damageRate", 0), ty));
                }
                row.remove(&0);
            }
            out.remove(&0);
            out
        };
        let nonempty = |k: &str| objs(src, k).next().is_some();
        BuffScript {
            has_source: !src.is_empty(),
            checkIndvType: int(script, "checkIndvType"),
            CheckOpponentBuffTypes: script
                .get("CheckOpponentBuffTypes")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(parse_buff_type).collect()),
            relation: opt_obj(script, "relationId").map(|_| (rel("atkSide"), rel("defSide"))),
            convert: opt_obj(script, "convert").map(|c| {
                let buffs = |k: &str| objs(c, k).map(Buff::leak).collect();
                BuffConvert {
                    targetLimit: text(c, "targetLimit").and_then(BuffConvertLimitType::from_name).unwrap_or(BuffConvertLimitType::all),
                    convertType: text(c, "convertType").and_then(BuffConvertType::from_name).unwrap_or(BuffConvertType::none),
                    targetBuffs: buffs("targetBuffs"),
                    targetIndividualities: traits(c.get("targetIndividualities")).unwrap_or_default(),
                    convertBuffs: buffs("convertBuffs"),
                }
            }),
            INDIVIDUALITIE: src.get("INDIVIDUALITIE").and_then(trait_id),
            INDIVIDUALITIE_COUNT_ABOVE: i("INDIVIDUALITIE_COUNT_ABOVE"),
            INDIVIDUALITIE_COUNT_BELOW: i("INDIVIDUALITIE_COUNT_BELOW"),
            INDIVIDUALITIE_AND: traits(src.get("INDIVIDUALITIE_AND")),
            INDIVIDUALITIE_OR: traits(src.get("INDIVIDUALITIE_OR")),
            INDIVIDUALITIE_MULTI_OR: nonempty("INDIVIDUALITIE_MULTI_OR")
                .then(|| objs(src, "INDIVIDUALITIE_MULTI_OR").map(|x| BuffScript::new(x, x)).collect()),
            individualityCondTargetType: i("individualityCondTargetType"),
            individualityTargetCount: match src.get("individualityTargetCount") {
                None | Some(Value::Null) => ">=1".into(),
                Some(Value::String(s)) if s.is_empty() => ">=1".into(),
                Some(Value::String(s)) => s.clone(),
                Some(v) => v.to_string(),
            },
            UpBuffRateBuffIndiv: traits(src.get("UpBuffRateBuffIndiv")),
            TargetIndiv: src.get("TargetIndiv").and_then(trait_id),
            DamageRelease: i("DamageRelease"),
            HP_LOWER: i("HP_LOWER"),
            HP_HIGHER: i("HP_HIGHER"),
            IncludeIgnoreIndividuality: i("IncludeIgnoreIndividuality"),
            ProgressSelfTurn: i("ProgressSelfTurn"),
            extendLowerLimit: i("extendLowerLimit"),
            useFirstTimeInTurn: i("useFirstTimeInTurn"),
            fromMasterEquip: i("fromMasterEquip"),
            fromCommandSpell: i("fromCommandSpell"),
            ExcludeUnSubStateIndiv: i("ExcludeUnSubStateIndiv"),
            IndvAddBuffPassive: i("IndvAddBuffPassive"),
            ckSelfCountIndividuality: list("ckSelfCountIndividuality"),
            ckOpCountIndividuality: list("ckOpCountIndividuality"),
            ckIndvCountAbove: i("ckIndvCountAbove"),
            ckIndvCountBelow: i("ckIndvCountBelow"),
            condGrantorRelativePosition: i("condGrantorRelativePosition"),
            NotPierceIndividuality: traits2(src.get("NotPierceIndividuality")),
            condBuffValue: nonempty("condBuffValue").then(|| {
                objs(src, "condBuffValue")
                    .map(|x| CondBuffValue {
                        buffType: int(x, "buffType"),
                        condValue: text(x, "condValue").map(String::from),
                        buffIndividualitie: traits(x.get("buffIndividualitie")),
                        buffCheckIndvType: int(x, "buffCheckIndvType"),
                        valueCondTargetType: int(x, "valueCondTargetType"),
                        filterActivePassive: int(x, "filterActivePassive"),
                        filterSubStateEnable: int(x, "filterSubStateEnable"),
                    })
                    .collect()
            }),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Buff {
    pub id: i64,
    pub ty: BuffType,
    pub buffGroup: i64,
    pub script: BuffScript,
    pub vals: Vec<i64>,
    pub ckSelfIndv: Vec<i64>,
    pub ckOpIndv: Vec<i64>,
    pub maxRate: i64,
}

impl Buff {
    pub fn leak(o: &Obj) -> &'static Buff {
        let empty = Map::new();
        leak(Buff {
            id: int_or(o, "id", 0),
            ty: text(o, "type").map_or(BuffType::unknown, parse_buff_type),
            buffGroup: int_or(o, "buffGroup", 0),
            script: BuffScript::new(opt_obj(o, "script").unwrap_or(&empty), opt_obj(o, "originalScript").unwrap_or(&empty)),
            vals: traits(o.get("vals")).unwrap_or_default(),
            ckSelfIndv: traits(o.get("ckSelfIndv")).unwrap_or_default(),
            ckOpIndv: traits(o.get("ckOpIndv")).unwrap_or_default(),
            maxRate: int_or(o, "maxRate", 0),
        })
    }
}

#[derive(Clone, Debug)]
pub struct BaseFunc {
    pub funcId: i64,
    pub funcType: FuncType,
    pub funcTargetType: FuncTargetType,
    pub funcTargetTeam: FuncApplyTarget,
    pub functvals: Vec<i64>,
    pub overwriteTvalsList: Vec<Vec<i64>>,
    pub funcquestTvals: Vec<i64>,
    /// `funcGroup.eventId`
    pub groupEventIds: Vec<i64>,
    /// JSON `traitVals`
    pub vals: Vec<i64>,
    pub buffs: Vec<&'static Buff>,
    pub funcIndividuality: Vec<i64>,
}

impl BaseFunc {
    pub fn leak(o: &Obj) -> &'static BaseFunc {
        let script = opt_obj(o, "script");
        let full = |l: Option<Vec<Vec<i64>>>| {
            l.map(|l| l.into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>()).filter(|l| !l.is_empty())
        };
        leak(BaseFunc {
            funcId: int_or(o, "funcId", 0),
            funcType: text(o, "funcType").map_or(FuncType::unknown, parse_func_type),
            funcTargetType: text(o, "funcTargetType").and_then(FuncTargetType::from_name).unwrap_or(FuncTargetType::unknown),
            funcTargetTeam: text(o, "funcTargetTeam").and_then(FuncApplyTarget::from_name).unwrap_or(FuncApplyTarget::all),
            functvals: traits(o.get("functvals")).unwrap_or_default(),
            overwriteTvalsList: full(traits2(o.get("overWriteTvalsList")))
                .or_else(|| full(traits2(script.and_then(|s| s.get("overwriteTvals")))))
                .unwrap_or_default(),
            funcquestTvals: traits(o.get("funcquestTvals")).unwrap_or_default(),
            groupEventIds: objs(o, "funcGroup").map(|g| int_or(g, "eventId", 0)).collect(),
            vals: traits(o.get("traitVals")).unwrap_or_default(),
            buffs: objs(o, "buffs").map(Buff::leak).collect(),
            funcIndividuality: script.and_then(|s| traits(s.get("funcIndividuality"))).unwrap_or_default(),
        })
    }
    pub fn buff(&self) -> Option<&'static Buff> {
        self.buffs.first().copied()
    }
    /// `getFuncIndividuality`
    pub fn func_individuality(&self) -> Vec<i64> {
        let mut r = game().func_detail(self.funcType.value()).map_or(vec![], |d| d.1.clone());
        r.extend(&self.funcIndividuality);
        r
    }
}

/// `NiceFunction`
#[derive(Clone, Debug)]
pub struct Func {
    pub base: &'static BaseFunc,
    /// svals, svals2..svals5
    pub svals: [Option<Vec<&'static DataVals>>; 5],
}

impl std::ops::Deref for Func {
    type Target = BaseFunc;
    fn deref(&self) -> &BaseFunc {
        self.base
    }
}

impl Func {
    pub fn new(o: &Obj) -> Func {
        let g = game();
        let base = match o.get("funcType") {
            None | Some(Value::Null) => {
                let id = int_or(o, "funcId", 0);
                g.func(id).unwrap_or_else(|| panic!("base function {id} not found"))
            }
            _ => BaseFunc::leak(o),
        };
        let first = o.get("svals").and_then(Value::as_array).and_then(|a| a.first()).and_then(Value::as_object);
        let first_vals = first.map(DataVals::leak);
        let svals = ["svals", "svals2", "svals3", "svals4", "svals5"].map(|k| {
            Some(
                objs_opt(o, k)?
                    .map(|v| match (first, first_vals) {
                        (Some(f), Some(fv)) if v.is_empty() || v == f => {
                            let _ = f;
                            fv
                        }
                        (Some(f), _) => DataVals::leak(&merged(f, v)),
                        _ => DataVals::leak(v),
                    })
                    .collect::<Vec<_>>(),
            )
        });
        Func { base, svals }
    }
    pub fn first(&self) -> &[&'static DataVals] {
        self.svals[0].as_deref().unwrap_or(&[])
    }
}

fn objs_opt<'a>(o: &'a Obj, k: &str) -> Option<impl Iterator<Item = &'a Obj>> {
    o.get(k).and_then(Value::as_array)?;
    Some(objs(o, k))
}

// ---------------------------------------------------------------- skills and noble phantasms

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CondBranch {
    None,
    IsSelfTarget,
    Individuality,
}

#[derive(Debug, Default)]
pub struct SkillScript {
    pub NP_HIGHER: Option<Vec<i64>>,
    pub NP_LOWER: Option<Vec<i64>>,
    pub STAR_HIGHER: Option<Vec<i64>>,
    pub STAR_LOWER: Option<Vec<i64>>,
    pub HP_VAL_HIGHER: Option<Vec<i64>>,
    pub HP_VAL_LOWER: Option<Vec<i64>>,
    pub HP_PER_HIGHER: Option<Vec<i64>>,
    pub HP_PER_LOWER: Option<Vec<i64>>,
    pub actRarity: Option<Vec<Vec<i64>>>,
    pub battleStartRemainingTurn: Option<Vec<i64>>,
    pub additionalSkillId: Option<Vec<i64>>,
    pub additionalSkillLv: Option<Vec<i64>>,
    pub additionalSkillActorType: Option<Vec<i64>>,
    /// per level: per button: conditions
    pub SelectAddInfo: Option<Vec<Vec<Vec<(SkillScriptCond, Option<i64>)>>>>,
    pub tdTypeChangeIDs: Option<Vec<i64>>,
    pub excludeTdChangeTypes: Option<Vec<i64>>,
    /// per level: (td id, card type)
    pub selectTreasureDeviceInfo: Option<Vec<Vec<(i64, i64)>>>,
    pub condBranchSkillInfo: Vec<(CondBranch, Vec<i64>, i64)>,
    pub IgnoreValueUp: Option<bool>,
    pub IgnoreBattlePointUp: Option<Vec<i64>>,
    /// (battlePointId, phase, noblePhantasmId)
    pub tdChangeByBattlePoint: Option<Vec<(i64, i64, i64)>>,
}

impl SkillScript {
    fn new(o: &Obj) -> SkillScript {
        let l = |k: &str| ints(o.get(k));
        SkillScript {
            NP_HIGHER: l("NP_HIGHER"),
            NP_LOWER: l("NP_LOWER"),
            STAR_HIGHER: l("STAR_HIGHER"),
            STAR_LOWER: l("STAR_LOWER"),
            HP_VAL_HIGHER: l("HP_VAL_HIGHER"),
            HP_VAL_LOWER: l("HP_VAL_LOWER"),
            HP_PER_HIGHER: l("HP_PER_HIGHER"),
            HP_PER_LOWER: l("HP_PER_LOWER"),
            actRarity: o.get("actRarity").and_then(Value::as_array).map(|a| a.iter().map(|x| ints(Some(x)).unwrap_or_default()).collect()),
            battleStartRemainingTurn: l("battleStartRemainingTurn"),
            additionalSkillId: l("additionalSkillId"),
            additionalSkillLv: l("additionalSkillLv"),
            additionalSkillActorType: l("additionalSkillActorType"),
            SelectAddInfo: objs_opt(o, "SelectAddInfo").map(|i| {
                i.map(|lv| {
                    objs(lv, "btn")
                        .map(|b| {
                            objs(b, "conds")
                                .map(|c| {
                                    let cond = text(c, "cond").and_then(SkillScriptCond::from_name).unwrap_or(SkillScriptCond::none);
                                    (cond, int(c, "value"))
                                })
                                .collect()
                        })
                        .collect()
                })
                .collect()
            }),
            tdTypeChangeIDs: l("tdTypeChangeIDs"),
            excludeTdChangeTypes: l("excludeTdChangeTypes"),
            selectTreasureDeviceInfo: objs_opt(o, "selectTreasureDeviceInfo").map(|i| {
                i.map(|lv| objs(lv, "treasureDevices").map(|t| (int_or(t, "id", 0), card_type(t.get("type")))).collect()).collect()
            }),
            condBranchSkillInfo: objs(o, "condBranchSkillInfo")
                .map(|b| {
                    let ty = match text(b, "condType") {
                        Some("isSelfTarget") => CondBranch::IsSelfTarget,
                        Some("individuality") => CondBranch::Individuality,
                        _ => CondBranch::None,
                    };
                    (ty, l_or(b, "condValue"), int_or(b, "skillId", 0))
                })
                .collect(),
            IgnoreValueUp: o.get("IgnoreValueUp").and_then(|v| v.as_bool().or_else(|| v.as_array()?.first()?.as_bool())),
            IgnoreBattlePointUp: o.get("IgnoreBattlePointUp").and_then(Value::as_array).map(|a| match a.first() {
                Some(f @ Value::Array(_)) => ints(Some(f)).unwrap(),
                _ => a.iter().filter_map(as_int).collect(),
            }),
            tdChangeByBattlePoint: objs_opt(o, "tdChangeByBattlePoint").map(|i| {
                i.map(|t| (int_or(t, "battlePointId", 0), int_or(t, "phase", 0), int_or(t, "noblePhantasmId", 0))).collect()
            }),
        }
    }
}

pub fn l_or(o: &Obj, k: &str) -> Vec<i64> {
    ints(o.get(k)).unwrap_or_default()
}

/// The parts of `SkillSvt` and `TdSvt` the battle uses.
#[derive(Clone, Debug, Default)]
pub struct SkillSvt {
    pub svtId: i64,
    pub num: i64,
    pub priority: i64,
    pub strengthStatus: i64,
    pub condQuestId: i64,
    pub condQuestPhase: i64,
    pub condLv: i64,
    pub condLimitCount: i64,
    pub eventId: i64,
}

impl SkillSvt {
    fn new(o: &Obj, num: i64) -> SkillSvt {
        SkillSvt {
            svtId: int_or(o, "svtId", 0),
            num: int_or(o, "num", num),
            priority: int_or(o, "priority", 0),
            strengthStatus: int_or(o, "strengthStatus", 0),
            condQuestId: int_or(o, "condQuestId", 0),
            condQuestPhase: int_or(o, "condQuestPhase", 0),
            condLv: int_or(o, "condLv", 0),
            condLimitCount: int_or(o, "condLimitCount", 0),
            eventId: int_or(o, "eventId", 0),
        }
    }
}

#[derive(Debug)]
pub struct Skill {
    pub id: i64,
    pub ty: SkillType,
    pub coolDown: Vec<i64>,
    pub individuality: Option<Vec<i64>>,
    pub actIndividuality: Vec<i64>,
    pub script: Option<&'static SkillScript>,
    pub functions: Vec<Func>,
    pub skillSvts: Vec<SkillSvt>,
}

impl Skill {
    pub fn new(o: &Obj) -> Skill {
        Skill {
            id: int_or(o, "id", 0),
            ty: text(o, "type").and_then(SkillType::from_name).unwrap_or(SkillType::active),
            coolDown: ints(o.get("coolDown")).unwrap_or_else(|| vec![0]),
            individuality: traits(o.get("individuality")),
            actIndividuality: traits(o.get("actIndividuality")).unwrap_or_default(),
            script: opt_obj(o, "script").map(|s| leak(SkillScript::new(s))),
            functions: objs(o, "functions").map(Func::new).collect(),
            skillSvts: objs(o, "skillSvts").map(|x| SkillSvt::new(x, 0)).collect(),
        }
    }
    pub fn leak(o: &Obj) -> &'static Skill {
        leak(Skill::new(o))
    }
    pub fn max_lv(&self) -> i64 {
        self.functions.first().map_or(0, |f| f.first().len() as i64)
    }
}

/// `NiceSkill`: a skill together with where a servant has it.
#[derive(Clone, Debug)]
pub struct NiceSkill {
    pub base: &'static Skill,
    pub svt: SkillSvt,
    pub extraPassive: Vec<ExtraPassive>,
}

impl std::ops::Deref for NiceSkill {
    type Target = Skill;
    fn deref(&self) -> &Skill {
        self.base
    }
}

impl NiceSkill {
    pub fn new(o: &Obj) -> NiceSkill {
        let full;
        let (o, base) = match o.get("type") {
            None | Some(Value::Null) => {
                let id = int_or(o, "id", 0);
                let g = game();
                let base = g.skill(id).unwrap_or_else(|| panic!("base skill {id} not found"));
                full = o.clone();
                (&full, base)
            }
            _ => (o, Skill::leak(o)),
        };
        let (svt_id, num, pr) = (int_or(o, "svtId", 0), int_or(o, "num", 0), int_or(o, "priority", 0));
        let svt = base.skillSvts.iter().find(|s| (s.svtId, s.num, s.priority) == (svt_id, num, pr)).cloned();
        NiceSkill {
            base,
            svt: svt.unwrap_or_else(|| SkillSvt { eventId: 0, ..SkillSvt::new(o, 0) }),
            extraPassive: objs(o, "extraPassive").map(ExtraPassive::new).collect(),
        }
    }
    pub fn leak(o: &Obj) -> &'static NiceSkill {
        leak(NiceSkill::new(o))
    }
}

#[derive(Clone, Debug)]
pub struct CommonRelease {
    pub condGroup: i64,
    pub condType: String,
    pub condId: i64,
    pub condNum: i64,
}

impl CommonRelease {
    pub fn new(o: &Obj) -> CommonRelease {
        CommonRelease {
            condGroup: int_or(o, "condGroup", 0),
            condType: text(o, "condType").unwrap_or("none").into(),
            condId: int_or(o, "condId", 0),
            condNum: int_or(o, "condNum", 0),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExtraPassive {
    pub num: i64,
    pub priority: i64,
    pub condQuestId: i64,
    pub condQuestPhase: i64,
    pub condLv: i64,
    pub condLimitCount: i64,
    pub condFriendshipRank: i64,
    pub eventId: i64,
    pub flag: i64,
    pub releaseConditions: Vec<CommonRelease>,
    pub startedAt: i64,
    pub endedAt: i64,
    pub condIndividuality: Option<Vec<i64>>,
    pub otherValidEventId: i64,
}

impl ExtraPassive {
    fn new(o: &Obj) -> ExtraPassive {
        let s = opt_obj(o, "script");
        ExtraPassive {
            num: int_or(o, "num", 0),
            priority: int_or(o, "priority", 0),
            condQuestId: int_or(o, "condQuestId", 0),
            condQuestPhase: int_or(o, "condQuestPhase", 0),
            condLv: int_or(o, "condLv", 0),
            condLimitCount: int_or(o, "condLimitCount", 0),
            condFriendshipRank: int_or(o, "condFriendshipRank", 0),
            eventId: int_or(o, "eventId", 0),
            flag: int_or(o, "flag", 0),
            releaseConditions: objs(o, "releaseConditions").map(CommonRelease::new).collect(),
            startedAt: int_or(o, "startedAt", 0),
            endedAt: int_or(o, "endedAt", 0),
            condIndividuality: s.and_then(|s| traits(s.get("condIndividuality"))),
            otherValidEventId: s.and_then(|s| script_int(s, "otherValidEventId")).unwrap_or(0),
        }
    }
}

#[derive(Debug, Default)]
pub struct NpGain {
    pub buster: Vec<i64>,
    pub arts: Vec<i64>,
    pub quick: Vec<i64>,
    pub extra: Vec<i64>,
    pub np: Vec<i64>,
    pub defence: Vec<i64>,
}

/// `NiceTd`
#[derive(Clone, Debug)]
pub struct Td {
    pub base: &'static BaseTd,
    pub svt: SkillSvt,
    pub damage: Vec<i64>,
    pub card: i64,
}

#[derive(Debug)]
pub struct BaseTd {
    pub id: i64,
    pub npGain: NpGain,
    pub individuality: Vec<i64>,
    pub script: Option<&'static SkillScript>,
    pub functions: Vec<Func>,
}

impl std::ops::Deref for Td {
    type Target = BaseTd;
    fn deref(&self) -> &BaseTd {
        self.base
    }
}

impl BaseTd {
    fn new(o: &Obj) -> BaseTd {
        let g = opt_obj(o, "npGain");
        let l = |k: &str| g.map_or(vec![], |g| l_or(g, k));
        BaseTd {
            id: int_or(o, "id", 0),
            npGain: NpGain { buster: l("buster"), arts: l("arts"), quick: l("quick"), extra: l("extra"), np: l("np"), defence: l("defence") },
            individuality: traits(o.get("individuality")).unwrap_or_default(),
            script: opt_obj(o, "script").map(|s| leak(SkillScript::new(s))),
            functions: objs(o, "functions").map(Func::new).collect(),
        }
    }
    pub fn max_lv(&self) -> i64 {
        self.functions.first().map_or(0, |f| f.first().len() as i64)
    }
    pub fn damage_type(&self) -> TdEffectFlag {
        let s = &game().strs;
        if s.overwriteToNpIndividualityDamageOneByTreasureDeviceIds.contains(&self.id) {
            return TdEffectFlag::attackEnemyOne;
        }
        if s.overwriteToNpIndividualityDamageAllByTreasureDeviceIds.contains(&self.id) {
            return TdEffectFlag::attackEnemyAll;
        }
        use FuncTargetType::*;
        for f in &self.functions {
            if f.funcType.is_damage_np() {
                match f.funcTargetType {
                    enemyAll | enemyFull | enemyOtherFull | enemyOther => return TdEffectFlag::attackEnemyAll,
                    enemy | enemyRandom | enemyOneAnotherRandom | enemyOneNoTargetNoAction | enemyAnother => {
                        return TdEffectFlag::attackEnemyOne
                    }
                    _ => {}
                }
            }
        }
        TdEffectFlag::support
    }
    /// `getNpEffectIndiv`
    pub fn np_effect_indiv(&self) -> &'static [i64] {
        let s = &game().strs;
        match self.damage_type() {
            TdEffectFlag::support => &s.npIndividualityNotDamage,
            TdEffectFlag::attackEnemyAll => &s.npIndividualityDamageAll,
            TdEffectFlag::attackEnemyOne => &s.npIndividualityDamageOne,
        }
    }
    /// `getIndividuality`
    pub fn get_individuality(&self) -> Vec<i64> {
        let mut r = vec![];
        for x in self.individuality.iter().chain(self.np_effect_indiv()) {
            if !r.contains(x) {
                r.push(*x);
            }
        }
        r
    }
}

impl Td {
    pub fn new(o: &Obj) -> Td {
        let full;
        let (o, base) = match o.get("type") {
            None | Some(Value::Null) => {
                let id = int_or(o, "id", 0);
                full = merged(&game().td_json(id).unwrap_or_else(|| panic!("base TD {id} not found")), o);
                (&full, game().td(id).unwrap())
            }
            _ => (o, &*leak(BaseTd::new(o))),
        };
        Td {
            base,
            svt: SkillSvt::new(o, 1),
            damage: l_or(o, "npDistribution"),
            card: card_type(o.get("card")),
        }
    }
    pub fn leak(o: &Obj) -> &'static Td {
        leak(Td::new(o))
    }
}

impl FuncType {
    pub fn is_damage_np(self) -> bool {
        (self.name().starts_with("damageNp") || matches!(self, FuncType::damageFuncType164 | FuncType::damageFuncType165))
            && !game().strs.functionTypeNotNpDamage.contains(&self.value())
    }
    pub fn is_add_state(self) -> bool {
        use FuncType::*;
        matches!(
            self,
            addState
                | addStateShort
                | addFieldChangeToField
                | addStateToField
                | addStateShortToField
                | addStateUserEquipSkillAvailable
                | addStateShortUserEquipSkillAvailable
        )
    }
}

impl FuncTargetType {
    pub fn is_enemy(self) -> bool {
        self.name().to_lowercase().starts_with("enemy") && self != FuncTargetType::enemyOneNoTargetNoAction
    }
    pub fn is_ally(self) -> bool {
        self.name().to_lowercase().starts_with("pt")
            || matches!(self, FuncTargetType::self_ | FuncTargetType::commandTypeSelfTreasureDevice)
    }
    pub fn is_field(self) -> bool {
        matches!(self, FuncTargetType::fieldOther | FuncTargetType::fieldAll | FuncTargetType::fieldRandom)
    }
}

// ---------------------------------------------------------------- servants

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideType {
    None,
    Front,
    Back,
}

#[derive(Clone, Debug)]
pub struct OverwriteRate {
    pub condType: String,
    pub condValue: i64,
    pub damageRate: Option<i64>,
    pub attackNpRate: Option<i64>,
    pub defenseNpRate: Option<i64>,
    pub dropStarRate: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct CardDetail {
    pub hitsDistribution: Vec<i64>,
    pub attackIndividuality: Vec<i64>,
    pub attackType: CommandCardAttackType,
    pub damageRate: Option<i64>,
    pub attackNpRate: Option<i64>,
    pub defenseNpRate: Option<i64>,
    pub dropStarRate: Option<i64>,
    pub positionDamageRates: Option<Vec<i64>>,
    pub positionDamageRatesSlideType: Option<SlideType>,
    pub overwriteRates: Option<Vec<OverwriteRate>>,
}

impl CardDetail {
    pub fn hits(hits: &[i64]) -> CardDetail {
        CardDetail {
            hitsDistribution: hits.to_vec(),
            attackIndividuality: vec![],
            attackType: CommandCardAttackType::one,
            damageRate: None,
            attackNpRate: None,
            defenseNpRate: None,
            dropStarRate: None,
            positionDamageRates: None,
            positionDamageRatesSlideType: None,
            overwriteRates: None,
        }
    }
    fn new(o: &Obj) -> CardDetail {
        CardDetail {
            hitsDistribution: l_or(o, "hitsDistribution"),
            attackIndividuality: traits(o.get("attackIndividuality")).unwrap_or_default(),
            attackType: text(o, "attackType").and_then(CommandCardAttackType::from_name).unwrap_or(CommandCardAttackType::one),
            damageRate: int(o, "damageRate"),
            attackNpRate: int(o, "attackNpRate"),
            defenseNpRate: int(o, "defenseNpRate"),
            dropStarRate: int(o, "dropStarRate"),
            positionDamageRates: ints(o.get("positionDamageRates")),
            positionDamageRatesSlideType: text(o, "positionDamageRatesSlideType").map(|s| match s {
                "front" => SlideType::Front,
                "back" => SlideType::Back,
                _ => SlideType::None,
            }),
            overwriteRates: objs_opt(o, "overwriteRates").map(|i| {
                i.map(|r| OverwriteRate {
                    condType: text(r, "condType").unwrap_or("").into(),
                    condValue: int_or(r, "condValue", 0),
                    damageRate: int(r, "damageRate"),
                    attackNpRate: int(r, "attackNpRate"),
                    defenseNpRate: int(r, "defenseNpRate"),
                    dropStarRate: int(r, "dropStarRate"),
                })
                .collect()
            }),
        }
    }
}

/// `AscensionAddEntry`
#[derive(Debug)]
pub struct AscAdd<T> {
    pub ascension: BTreeMap<i64, T>,
    pub costume: BTreeMap<i64, T>,
}

impl<T: Clone> AscAdd<T> {
    fn new(add: Option<&Obj>, k: &str, f: impl Fn(&Value) -> Option<T>) -> AscAdd<T> {
        let part = |p: &str| {
            let m = add.and_then(|a| opt_obj(a, k)).and_then(|e| opt_obj(e, p));
            m.into_iter().flatten().filter_map(|(k, v)| Some((k.parse().ok()?, f(v)?))).collect()
        };
        AscAdd { ascension: part("ascension"), costume: part("costume") }
    }
    /// `all[limit]`: costume entries win.
    pub fn all(&self, limit: i64) -> Option<&T> {
        self.costume.get(&limit).or_else(|| self.ascension.get(&limit))
    }
}

#[derive(Debug)]
pub struct ServantTrait {
    pub traits: Vec<i64>,
    pub limitCount: i64,
    pub eventId: i64,
}

#[derive(Debug)]
pub struct Servant {
    pub id: i64,
    pub collectionNo: i64,
    pub ty: String,
    pub flags: Vec<String>,
    pub classId: i64,
    pub rarity: i64,
    pub lvMax: i64,
    pub attribute: ServantSubAttribute,
    pub atkBase: i64,
    pub atkMax: i64,
    pub hpBase: i64,
    pub hpMax: i64,
    pub traits: Vec<i64>,
    pub criticalWeight: i64,
    pub starGen: i64,
    pub instantDeathChance: i64,
    pub cards: Vec<i64>,
    pub cardDetails: Vec<(i64, &'static CardDetail)>,
    pub growthCurve: i64,
    pub individuality2: AscAdd<Vec<i64>>,
    pub addAttribute: AscAdd<ServantSubAttribute>,
    pub overwriteAtkBase: AscAdd<i64>,
    pub overwriteAtkMax: AscAdd<i64>,
    pub overwriteHpBase: AscAdd<i64>,
    pub overwriteHpMax: AscAdd<i64>,
    pub overwriteExpType: AscAdd<i64>,
    pub overwriteClassPassive: AscAdd<Vec<i64>>,
    pub overwriteRarity: AscAdd<i64>,
    pub traitAdd: Vec<ServantTrait>,
    pub skills: Vec<&'static NiceSkill>,
    pub classPassive: Vec<&'static NiceSkill>,
    pub extraPassive: Vec<&'static NiceSkill>,
    /// (num, priority, skill), sorted by num and priority
    pub appendPassive: Vec<(i64, i64, &'static NiceSkill)>,
    pub noblePhantasms: Vec<&'static Td>,
    pub groupedActiveSkills: BTreeMap<i64, Vec<&'static NiceSkill>>,
    pub groupedNoblePhantasms: BTreeMap<i64, Vec<&'static Td>>,
    /// costume key (battleCharaId) -> (id, battleCharaId)
    pub costume: Vec<(i64, (i64, i64))>,
    pub skillRankUp: Option<HashMap<i64, Vec<i64>>>,
    pub svtBuffTurnExtend: bool,
    pub saveTransform: Option<i64>,
}

impl Servant {
    fn new(o: &Obj) -> Servant {
        let add = opt_obj(o, "ascensionAdd");
        let base_traits = traits(o.get("traits")).unwrap_or_default();
        let nums = |k| AscAdd::new(add, k, as_int);
        let attr = AscAdd::new(add, "attribute", |v| Some(parse_attribute(v.as_str())));
        let mut indiv = AscAdd::new(add, "individuality", |v| traits(Some(v)));
        let apply = |x: &mut Vec<i64>, a: Option<&ServantSubAttribute>| {
            let resolved = if x.is_empty() { &base_traits } else { &*x };
            let Some(target) = a.and_then(|a| a.trait_id()) else { return };
            if resolved.contains(&target) {
                return;
            }
            let mut r: Vec<i64> = resolved.iter().copied().filter(|e| !(200..=209).contains(e)).collect();
            r.push(target);
            *x = r;
        };
        for (k, v) in indiv.ascension.iter_mut() {
            apply(v, attr.ascension.get(k));
        }
        for (k, v) in indiv.costume.iter_mut() {
            apply(v, attr.costume.get(k));
        }
        let skills: Vec<_> = objs(o, "skills").map(NiceSkill::leak).collect();
        let tds: Vec<_> = objs(o, "noblePhantasms").map(Td::leak).collect();
        let no = int_or(o, "collectionNo", 0);
        let mut ga: BTreeMap<i64, Vec<&'static NiceSkill>> = BTreeMap::new();
        let mut sorted = skills.clone();
        sorted.sort_by_key(|e| e.svt.priority);
        for s in sorted {
            let l = ga.entry(s.svt.num).or_default();
            l.retain(|e| !(e.id == s.id && e.svt.priority < s.svt.priority));
            l.push(s);
        }
        let excluded: Vec<i64> = objs(o, "svtChange").flat_map(|c| l_or(c, "beforeTreasureDeviceIds")).collect();
        let mut gt: BTreeMap<i64, Vec<&'static Td>> = BTreeMap::new();
        let mut sorted = tds.clone();
        sorted.sort_by_key(|e| e.svt.priority);
        for t in sorted {
            if (no == 405 && t.id == 106099) || excluded.contains(&t.id) {
                continue;
            }
            let l = gt.entry(t.svt.num).or_default();
            l.retain(|e| !(e.id == t.id && e.svt.priority < t.svt.priority));
            l.push(t);
        }
        let mut append: Vec<_> = objs(o, "appendPassive")
            .map(|a| (int_or(a, "num", 0), int_or(a, "priority", 0), NiceSkill::leak(opt_obj(a, "skill").unwrap())))
            .collect();
        append.sort_by_key(|a| a.0 * 100 + a.1);
        let script = opt_obj(o, "script");
        Servant {
            id: int_or(o, "id", 0),
            collectionNo: no,
            ty: text(o, "type").unwrap_or("normal").into(),
            flags: o.get("flags").and_then(Value::as_array).into_iter().flatten().filter_map(|f| f.as_str().map(String::from)).collect(),
            classId: int_or(o, "classId", 0),
            rarity: int_or(o, "rarity", 0),
            lvMax: int_or(o, "lvMax", 0),
            attribute: parse_attribute(text(o, "attribute")),
            atkBase: int_or(o, "atkBase", 0),
            atkMax: int_or(o, "atkMax", 0),
            hpBase: int_or(o, "hpBase", 0),
            hpMax: int_or(o, "hpMax", 0),
            traits: base_traits,
            criticalWeight: int_or(o, "starAbsorb", 0),
            starGen: int_or(o, "starGen", 0),
            instantDeathChance: int_or(o, "instantDeathChance", 0),
            cards: o.get("cards").and_then(Value::as_array).into_iter().flatten().map(|c| card_type(Some(c))).collect(),
            cardDetails: opt_obj(o, "cardDetails")
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| Some((card_type(Some(&Value::String(k.clone()))), &*leak(CardDetail::new(v.as_object()?)))))
                .collect(),
            growthCurve: int_or(o, "growthCurve", 0),
            individuality2: indiv,
            addAttribute: attr,
            overwriteAtkBase: nums("overwriteAtkBase"),
            overwriteAtkMax: nums("overwriteAtkMax"),
            overwriteHpBase: nums("overwriteHpBase"),
            overwriteHpMax: nums("overwriteHpMax"),
            overwriteExpType: nums("overwriteExpType"),
            overwriteClassPassive: AscAdd::new(add, "overwriteClassPassive", |v| ints(Some(v))),
            overwriteRarity: nums("overwriteRarity"),
            traitAdd: objs(o, "traitAdd")
                .map(|t| ServantTrait {
                    traits: traits(t.get("trait")).unwrap_or_default(),
                    limitCount: int_or(t, "limitCount", -1),
                    eventId: int_or(t, "eventId", 0),
                })
                .collect(),
            skills,
            classPassive: objs(o, "classPassive").map(NiceSkill::leak).collect(),
            extraPassive: objs(o, "extraPassive").map(NiceSkill::leak).collect(),
            appendPassive: append,
            noblePhantasms: tds,
            groupedActiveSkills: ga,
            groupedNoblePhantasms: gt,
            costume: opt_obj(o, "profile")
                .and_then(|p| opt_obj(p, "costume"))
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| {
                    let v = v.as_object()?;
                    Some((k.parse().ok()?, (int_or(v, "id", 0), int_or(v, "battleCharaId", 0))))
                })
                .collect(),
            skillRankUp: script.and_then(|s| opt_obj(s, "SkillRankUp")).map(|m| {
                m.iter().filter_map(|(k, v)| Some((k.parse().ok()?, ints(Some(v))?))).collect()
            }),
            svtBuffTurnExtend: script.and_then(|s| s.get("svtBuffTurnExtend")).and_then(Value::as_bool).unwrap_or(false),
            saveTransform: script.and_then(|s| opt_obj(s, "transformInfo")).and_then(|t| int(t, "saveTransform")),
        }
    }

    pub fn costume_by_key(&self, key: i64) -> Option<(i64, i64)> {
        self.costume.iter().find(|c| c.0 == key).map(|c| c.1)
    }

    /// `battleCharaToLimitCount`
    pub fn chara_to_limit(&self, chara: i64) -> i64 {
        self.costume_by_key(chara).map_or(chara, |c| c.0)
    }

    /// `getAscended`; `empty` tells which values count as an empty list.
    pub fn ascended<'a, T>(&self, limit: i64, add: &'a AscAdd<T>, empty: fn(&T) -> bool) -> Option<&'a T> {
        let ok = |x: Option<&'a T>| x.filter(|x| !empty(x));
        ok(add.ascension.get(&limit)).or_else(|| ok(add.costume.get(&limit))).or_else(|| {
            if limit <= 0 {
                return None;
            }
            let key = if limit < 100 {
                self.costume.iter().find(|c| c.1 .0 == limit)?.1 .1
            } else {
                self.costume.iter().find(|c| c.1 .1 == limit)?.1 .0
            };
            ok(add.costume.get(&key))
        })
    }

    pub fn ascended_int(&self, limit: i64, add: &AscAdd<i64>) -> Option<i64> {
        self.ascended(limit, add, |_| false).copied()
    }

    pub fn get_attribute(&self, limit: i64) -> ServantSubAttribute {
        match self.addAttribute.all(limit) {
            Some(&a) if a != ServantSubAttribute::default_ => a,
            _ => self.attribute,
        }
    }

    /// `getIndividuality`
    pub fn get_individuality(&self, event_id: i64, limit: i64) -> Vec<i64> {
        let mut r = self.ascended(limit, &self.individuality2, |l| l.is_empty()).unwrap_or(&self.traits).clone();
        for add in &self.traitAdd {
            if add.eventId != 0 && event_id != add.eventId {
                continue;
            }
            if add.limitCount != -1 && self.chara_to_limit(limit) != add.limitCount {
                continue;
            }
            r.extend(&add.traits);
        }
        r
    }

    /// `growCurveForLimit`: (atk, hp) per level.
    pub fn growth(&self, limit: i64) -> (Vec<i64>, Vec<i64>) {
        let a0 = self.ascended_int(limit, &self.overwriteAtkBase);
        let a1 = self.ascended_int(limit, &self.overwriteAtkMax);
        let h0 = self.ascended_int(limit, &self.overwriteHpBase);
        let h1 = self.ascended_int(limit, &self.overwriteHpMax);
        let mut ty = self.growthCurve;
        if a0.or(a1).or(h0).or(h1).is_some() {
            ty = self.ascended_int(limit, &self.overwriteExpType).unwrap_or(ty);
        }
        game().growth(
            ty,
            (a0.unwrap_or(self.atkBase), a1.unwrap_or(self.atkMax)),
            (h0.unwrap_or(self.hpBase), h1.unwrap_or(self.hpMax)),
        )
    }
}

impl ServantSubAttribute {
    pub fn trait_id(self) -> Option<i64> {
        use ServantSubAttribute::*;
        Some(match self {
            human => 202,
            sky => 200,
            earth => 201,
            star => 203,
            beast => 204,
            _ => return None,
        })
    }
}

/// An enemy's or equip's `BasicServant`.
#[derive(Clone, Debug)]
pub struct BasicServant {
    pub id: i64,
    pub collectionNo: i64,
    pub ty: String,
    pub flags: Vec<String>,
    pub classId: i64,
    pub attribute: ServantSubAttribute,
    pub rarity: i64,
}

impl BasicServant {
    pub fn new(o: &Obj) -> BasicServant {
        let full;
        let o = match o.get("type") {
            None | Some(Value::Null) => match game().entity_json(int_or(o, "id", 0)) {
                Some(e) => {
                    full = merged(&e, o);
                    &full
                }
                None => o,
            },
            _ => o,
        };
        BasicServant {
            id: int_or(o, "id", 0),
            collectionNo: int_or(o, "collectionNo", 0),
            ty: text(o, "type").unwrap_or("normal").into(),
            flags: o.get("flags").and_then(Value::as_array).into_iter().flatten().filter_map(|f| f.as_str().map(String::from)).collect(),
            classId: int_or(o, "classId", 0),
            attribute: parse_attribute(text(o, "attribute")),
            rarity: int_or(o, "rarity", 0),
        }
    }
}

#[derive(Debug)]
pub struct CraftEssence {
    pub id: i64,
    pub collectionNo: i64,
    pub flags: Vec<String>,
    pub skills: Vec<&'static NiceSkill>,
    pub atkGrowth: Vec<i64>,
    pub hpGrowth: Vec<i64>,
    pub lvMax: i64,
    pub rarity: i64,
    pub bondEquipOwner: Option<i64>,
}

#[derive(Debug)]
pub struct CommandCode {
    pub id: i64,
    pub collectionNo: i64,
    pub skills: Vec<&'static NiceSkill>,
}

#[derive(Debug)]
pub struct MysticCode {
    pub id: i64,
    pub skills: Vec<&'static NiceSkill>,
    pub maxLv: i64,
}

// ---------------------------------------------------------------- constants

const BUFF_TYPES: usize = 256;

#[derive(Debug)]
pub struct ActionInfo {
    pub limit: BuffLimit,
    pub plusTypes: Vec<BuffType>,
    pub minusTypes: Vec<BuffType>,
    pub baseParam: i64,
    pub baseValue: i64,
    pub isRec: bool,
    pub plusAction: BuffAction,
    pub isChangeMaxHp: bool,
    pub maxRate: Vec<i64>,
    /// By buff type: is it one of the plus or minus types?
    pub types: Vec<bool>,
}

#[derive(Debug, Default)]
pub struct CardInfo {
    pub individuality: Vec<i64>,
    pub adjustAtk: i64,
    pub adjustTdGauge: i64,
    pub adjustCritical: i64,
    pub addAtk: i64,
    pub addTdGauge: i64,
    pub addCritical: i64,
}

#[derive(Debug, Default)]
pub struct ClassInfo {
    pub individuality: i64,
    pub attackRate: i64,
    pub relationId: i64,
    pub supportGroup: i64,
    pub relationSvtIndividuality: Vec<i64>,
}

#[derive(Debug)]
pub struct BattlePoint {
    pub id: i64,
    pub flags: Vec<String>,
    /// (phase, value)
    pub phases: Vec<(i64, i64)>,
    /// (svtId, individuality)
    pub svts: Vec<(i64, Option<Vec<Vec<i64>>>)>,
    /// (individuality, value)
    pub maxChange: Option<Vec<(Option<Vec<i64>>, Option<i64>)>>,
    pub maxLimit: Option<i64>,
    pub defaultMax: Option<i64>,
}

#[derive(Debug)]
pub struct LimitHide {
    pub limits: Vec<i64>,
    pub tds: Vec<i64>,
    pub activeSkills: HashMap<i64, Vec<i64>>,
    pub classPassives: Vec<i64>,
    pub addPassives: Vec<i64>,
}

macro_rules! consts {
    ($name:ident, $ty:ty, $get:expr, $($f:ident = $k:literal),* $(,)?) => {
        #[derive(Debug)]
        pub struct $name { $(pub $f: $ty),* }
        impl $name {
            fn new(o: &Obj) -> Self {
                Self { $($f: $get(o.get($k)).unwrap_or_else(|| panic!("constant {} not found", $k))),* }
            }
        }
    };
}

consts!(Constants, i64, |v: Option<&Value>| v.and_then(as_int),
    artsChainIndividuality = "ARTS_CHAIN_INDIVIDUALITY",
    attackRate = "ATTACK_RATE",
    attackRateRandomMax = "ATTACK_RATE_RANDOM_MAX",
    attackRateRandomMin = "ATTACK_RATE_RANDOM_MIN",
    braveChainIndividuality = "BRAVE_CHAIN_INDIVIDUALITY",
    busterChainIndividuality = "BUSTER_CHAIN_INDIVIDUALITY",
    chainErrorIndividuality = "CHAIN_ERROR_INDIVIDUALITY",
    chainbonusBusterRate = "CHAINBONUS_BUSTER_RATE",
    criticalAttackRate = "CRITICAL_ATTACK_RATE",
    criticalStarRate = "CRITICAL_STAR_RATE",
    criticalTdPointRate = "CRITICAL_TD_POINT_RATE",
    extraAttackRateGrand = "EXTRA_ATTACK_RATE_GRAND",
    extraAttackRateSingle = "EXTRA_ATTACK_RATE_SINGLE",
    fullTdPoint = "FULL_TD_POINT",
    grandFriendshipEquipSkillId = "GRAND_FRIENDSHIP_EQUIP_SKILL_ID",
    individualityIsPlayer = "INDIVIDUALITY_IS_PLAYER",
    individualityIsSupport = "INDIVIDUALITY_IS_SUPPORT",
    lastAttackToSelfIndividuality = "LAST_ATTACK_TO_SELF_INDIVIDUALITY",
    mightyChainIndividuality = "MIGHTY_CHAIN_INDIVIDUALITY",
    overKillNpRate = "OVER_KILL_NP_RATE",
    overKillStarAdd = "OVER_KILL_STAR_ADD",
    overKillStarRate = "OVER_KILL_STAR_RATE",
    quickChainIndividuality = "QUICK_CHAIN_INDIVIDUALITY",
    starRateMax = "STAR_RATE_MAX",
);

consts!(ConstantStrs, Vec<i64>, ints,
    enableOverwriteClassIds = "ENABLE_OVERWRITE_CLASS_IDS",
    extendTurnBuffType = "EXTEND_TURN_BUFF_TYPE",
    functionTypeNotNpDamage = "FUNCTION_TYPE_NOT_NP_DAMAGE",
    notReduceCountWithNoDamageBuff = "NOT_REDUCE_COUNT_WITH_NO_DAMAGE_BUFF",
    npIndividualityDamageAll = "NP_INDIVIDUALITY_DAMAGE_ALL",
    npIndividualityDamageOne = "NP_INDIVIDUALITY_DAMAGE_ONE",
    npIndividualityNotDamage = "NP_INDIVIDUALITY_NOT_DAMAGE",
    overwriteToNpIndividualityDamageAllByTreasureDeviceIds = "OVERWRITE_TO_NP_INDIVIDUALITY_DAMAGE_ALL_BY_TREASURE_DEVICE_IDS",
    overwriteToNpIndividualityDamageOneByTreasureDeviceIds = "OVERWRITE_TO_NP_INDIVIDUALITY_DAMAGE_ONE_BY_TREASURE_DEVICE_IDS",
);

// ---------------------------------------------------------------- the store

type Cache<K, T> = RwLock<HashMap<K, Option<&'static T>>>;
type Index = HashMap<i64, &'static RawValue>;

fn cached<K: std::hash::Hash + Eq + Copy, T>(c: &Cache<K, T>, k: K, make: impl FnOnce() -> Option<T>) -> Option<&'static T> {
    if let Some(x) = c.read().unwrap().get(&k) {
        return *x;
    }
    let made = make().map(|x| leak(x) as &'static T);
    *c.write().unwrap().entry(k).or_insert(made)
}

pub struct GameData {
    pub consts: Constants,
    pub strs: ConstantStrs,
    pub constJson: Obj,
    buffActions: Vec<Option<ActionInfo>>,
    pub buffTypeActions: HashMap<BuffType, Vec<BuffAction>>,
    /// card type -> position -> info
    cardInfo: HashMap<i64, Vec<(i64, CardInfo)>>,
    pub classInfo: HashMap<i64, ClassInfo>,
    classRelation: HashMap<(i64, i64), i64>,
    attributeRelation: HashMap<(ServantSubAttribute, ServantSubAttribute), i64>,
    funcTypeDetail: HashMap<i64, (bool, Vec<i64>)>,
    buffTypeDetail: HashMap<i64, bool>,
    svtExp: HashMap<i64, (Vec<i64>, Vec<i64>)>,
    pub battlePoints: BTreeMap<i64, BattlePoint>,
    pub svtLimitHides: HashMap<i64, Vec<LimitHide>>,
    funcs_raw: Index,
    skills_raw: Index,
    tds_raw: Index,
    entities_raw: Index,
    servants_raw: Index,
    servant_no: HashMap<i64, i64>,
    ces_raw: Index,
    ccs_raw: Index,
    mcs_raw: Index,
    pub boards_raw: Index,
    pub grands_raw: Index,
    pub events_raw: Index,
    pub wars_raw: Index,
    pub phases_raw: Index,
    pub questGroups: Vec<(i64, String, i64)>,
    funcs: Cache<i64, BaseFunc>,
    skills: Cache<i64, Skill>,
    tds: Cache<i64, BaseTd>,
    nice_tds: Cache<i64, Td>,
    servants: Cache<i64, Servant>,
    ces: Cache<i64, CraftEssence>,
    ccs: Cache<i64, CommandCode>,
    mcs: Cache<i64, MysticCode>,
    releases: RwLock<HashMap<i64, &'static [CommonRelease]>>,
    ais: RwLock<HashMap<(bool, i64), &'static AiSet>>,
}

static GAME: OnceLock<GameData> = OnceLock::new();

/// The loaded game data. Call [`load`] first.
pub fn game() -> &'static GameData {
    GAME.get().expect("game data is not loaded: call load(dir) first")
}

fn read_files(dir: &Path, name: &str) -> Result<Vec<&'static RawValue>, String> {
    let mut files: Vec<PathBuf> = vec![dir.join(format!("{name}.json"))];
    if !files[0].exists() {
        files = (1..).map(|i| dir.join(format!("{name}.{i}.json"))).take_while(|p| p.exists()).collect();
    }
    if files.is_empty() {
        return Err(format!("{name}.json not found in {}", dir.display()));
    }
    let mut out = vec![];
    for f in files {
        let text: &'static str = std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?.leak();
        out.extend(serde_json::from_str::<Vec<&'static RawValue>>(text).map_err(|e| format!("{}: {e}", f.display()))?);
    }
    Ok(out)
}

fn index(rows: Vec<&'static RawValue>, key: impl Fn(&HashMap<String, &RawValue>) -> Option<i64>) -> Index {
    rows.into_iter()
        .filter_map(|r| {
            let m: HashMap<String, &RawValue> = serde_json::from_str(r.get()).ok()?;
            Some((key(&m)?, r))
        })
        .collect()
}

fn raw_int(m: &HashMap<String, &RawValue>, k: &str) -> Option<i64> {
    m.get(k)?.get().parse().ok()
}

pub fn raw_obj(r: &RawValue) -> Obj {
    serde_json::from_str(r.get()).expect("game data item is an object")
}

/// Load the game data folder once per process (the files the Chaldea app downloads).
pub fn load(dir: &Path) -> Result<&'static GameData, String> {
    if let Some(g) = GAME.get() {
        return Ok(g);
    }
    let by = |name: &str, key: &'static str| Ok::<_, String>(index(read_files(dir, name)?, move |m| raw_int(m, key)));
    let path = dir.join("constData.json");
    let cj: Obj = serde_json::from_str(&std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?)
        .map_err(|e| format!("constData.json: {e}"))?;
    let sub = |k: &str| opt_obj(&cj, k).ok_or_else(|| format!("constData.{k} not found"));
    let keyed = |k: &str| -> Result<Vec<(i64, &Obj)>, String> {
        Ok(sub(k)?.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_object()?))).collect())
    };

    let mut actions: Vec<Option<ActionInfo>> = (0..BuffAction::VALUES.len()).map(|_| None).collect();
    let mut order = vec![];
    for (k, v) in sub("buffActions")? {
        let a = parse_buff_action(Some(&Value::String(k.clone())));
        let v = v.as_object().unwrap();
        let types = |k: &str| -> Vec<BuffType> {
            v.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(parse_buff_type).collect()
        };
        actions[a as usize] = Some(ActionInfo {
            limit: text(v, "limit").and_then(BuffLimit::from_name).unwrap_or(BuffLimit::none),
            plusTypes: types("plusTypes"),
            minusTypes: types("minusTypes"),
            baseParam: int_or(v, "baseParam", 1000),
            baseValue: int_or(v, "baseValue", 0),
            isRec: v.get("isRec").and_then(Value::as_bool).unwrap_or(true),
            plusAction: parse_buff_action(v.get("plusAction")),
            isChangeMaxHp: v.get("isChangeMaxHp").and_then(Value::as_bool).unwrap_or(false),
            maxRate: l_or(v, "maxRate"),
            types: vec![],
        });
        order.push(a);
    }
    // ConstGameData._fixBuffActions
    let mut extra = |a: BuffAction, plus: &[BuffType], minus: &[BuffType]| {
        if let Some(i) = &mut actions[a as usize] {
            for (l, add) in [(&mut i.plusTypes, plus), (&mut i.minusTypes, minus)] {
                for t in add {
                    if !l.contains(t) {
                        l.push(*t);
                    }
                }
            }
        }
    };
    use BuffType as B;
    extra(BuffAction::damageDef, &[B::upSelfdamage, B::upDefenceDamage], &[B::downSelfdamage, B::downDefenceDamage]);
    extra(BuffAction::commandStarAtk, &[], &[B::downCommanstar, B::downCommandstar]);
    extra(BuffAction::commandNpAtk, &[], &[B::downCommandnpLegacy, B::downCommandnp]);
    let csa = BuffAction::functionClassboardCommandSpellAfter;
    actions[csa as usize] = Some(ActionInfo {
        limit: BuffLimit::none,
        plusTypes: vec![B::classboardCommandSpellAfterFunction],
        minusTypes: vec![],
        baseParam: 1000,
        baseValue: 0,
        isRec: true,
        plusAction: BuffAction::none,
        isChangeMaxHp: false,
        maxRate: vec![0],
        types: vec![],
    });
    for i in actions.iter_mut().flatten() {
        i.types = vec![false; BUFF_TYPES];
        for t in i.plusTypes.iter().chain(&i.minusTypes) {
            i.types[*t as usize] = true;
        }
    }
    if !order.contains(&csa) {
        order.push(csa);
    }
    let mut type_actions: HashMap<BuffType, Vec<BuffAction>> = HashMap::default();
    for a in order {
        let i = actions[a as usize].as_ref().unwrap();
        for t in i.plusTypes.iter().chain(&i.minusTypes) {
            type_actions.entry(*t).or_default().push(a);
        }
    }

    let servants_raw = by("servants", "id")?;
    let mut servant_no = HashMap::default();
    for (id, r) in &servants_raw {
        let m: HashMap<String, &RawValue> = serde_json::from_str(r.get()).unwrap();
        if let Some(no) = raw_int(&m, "collectionNo").filter(|n| *n > 0) {
            servant_no.insert(no, *id);
        }
    }
    let phase_key = |m: &HashMap<String, &RawValue>| Some(raw_int(m, "id")? * 100 + raw_int(m, "phase")?);
    let g = GameData {
        consts: Constants::new(sub("constants")?),
        strs: ConstantStrs::new(sub("constantStr")?),
        buffActions: actions,
        buffTypeActions: type_actions,
        cardInfo: keyed("cardInfo")?
            .into_iter()
            .map(|(k, v)| {
                let rows = v
                    .iter()
                    .filter_map(|(p, c)| {
                        let c = c.as_object()?;
                        let i = |k| int_or(c, k, 0);
                        Some((
                            p.parse().ok()?,
                            CardInfo {
                                individuality: traits(c.get("individuality")).unwrap_or_default(),
                                adjustAtk: i("adjustAtk"),
                                adjustTdGauge: i("adjustTdGauge"),
                                adjustCritical: i("adjustCritical"),
                                addAtk: i("addAtk"),
                                addTdGauge: i("addTdGauge"),
                                addCritical: i("addCritical"),
                            },
                        ))
                    })
                    .collect();
                (k, rows)
            })
            .collect(),
        classInfo: keyed("classInfo")?
            .into_iter()
            .map(|(k, v)| {
                let i = |k| int_or(v, k, 0);
                let info = ClassInfo {
                    individuality: i("individuality"),
                    attackRate: i("attackRate"),
                    relationId: i("relationId"),
                    supportGroup: i("supportGroup"),
                    relationSvtIndividuality: l_or(v, "relationSvtIndividuality"),
                };
                (k, info)
            })
            .collect(),
        classRelation: keyed("classRelation")?
            .into_iter()
            .flat_map(|(a, r)| r.iter().filter_map(move |(d, v)| Some(((a, d.parse().ok()?), as_int(v)?))))
            .collect(),
        attributeRelation: sub("attributeRelation")?
            .iter()
            .flat_map(|(a, r)| {
                let a = parse_attribute(Some(a));
                r.as_object().into_iter().flatten().filter_map(move |(d, v)| Some(((a, parse_attribute(Some(d))), as_int(v)?)))
            })
            .collect(),
        funcTypeDetail: keyed("funcTypeDetail")?
            .into_iter()
            .map(|(k, v)| {
                let up = v.get("ignoreValueUp").and_then(Value::as_bool).unwrap_or(false);
                (k, (up, traits(v.get("individuality")).unwrap_or_default()))
            })
            .collect(),
        buffTypeDetail: keyed("buffTypeDetail")?
            .into_iter()
            .map(|(k, v)| (k, v.get("ignoreValueUp").and_then(Value::as_bool).unwrap_or(false)))
            .collect(),
        svtExp: keyed("svtExp")?.into_iter().map(|(k, v)| (k, (l_or(v, "lv"), l_or(v, "curve")))).collect(),
        battlePoints: keyed("battlePoints")?
            .into_iter()
            .map(|(k, v)| {
                let s = opt_obj(v, "script");
                let bp = BattlePoint {
                    id: k,
                    flags: v.get("flags").and_then(Value::as_array).into_iter().flatten().filter_map(|f| f.as_str().map(String::from)).collect(),
                    phases: objs(v, "phases").map(|p| (int_or(p, "phase", 0), int_or(p, "value", 0))).collect(),
                    svts: objs(v, "svts").map(|s| (int_or(s, "svtId", -1), traits2(s.get("individuality")))).collect(),
                    maxChange: s
                        .and_then(|s| objs_opt(s, "maxChange"))
                        .map(|i| i.map(|c| (traits(c.get("individuality")), int(c, "value"))).collect()),
                    maxLimit: s.and_then(|s| int(s, "maxLimit")),
                    defaultMax: s.and_then(|s| int(s, "defaultMax")),
                };
                (k, bp)
            })
            .collect(),
        svtLimitHides: sub("svtLimitHides")?
            .iter()
            .filter_map(|(k, v)| {
                let rows = v.as_array()?.iter().filter_map(Value::as_object).map(|h| LimitHide {
                    limits: l_or(h, "limits"),
                    tds: l_or(h, "tds"),
                    activeSkills: opt_obj(h, "activeSkills")
                        .into_iter()
                        .flatten()
                        .filter_map(|(k, v)| Some((k.parse().ok()?, ints(Some(v))?)))
                        .collect(),
                    classPassives: l_or(h, "classPassives"),
                    addPassives: l_or(h, "addPassives"),
                });
                Some((k.parse().ok()?, rows.collect()))
            })
            .collect(),
        funcs_raw: by("baseFunctions", "funcId")?,
        skills_raw: by("baseSkills", "id")?,
        tds_raw: by("baseTds", "id")?,
        entities_raw: by("entities", "id")?,
        servants_raw,
        servant_no,
        ces_raw: by("craftEssences", "id")?,
        ccs_raw: by("commandCodes", "id")?,
        mcs_raw: by("mysticCodes", "id")?,
        boards_raw: by("classBoards", "id")?,
        grands_raw: by("grandGraphs", "id")?,
        events_raw: by("events", "id")?,
        wars_raw: by("wars", "id")?,
        phases_raw: index(read_files(dir, "questPhases")?, phase_key),
        questGroups: read_files(dir, "questGroups")?
            .into_iter()
            .map(raw_obj)
            .map(|o| (int_or(&o, "questId", 0), text(&o, "type").unwrap_or("").to_string(), int_or(&o, "groupId", 0)))
            .collect(),
        constJson: cj,
        funcs: Default::default(),
        skills: Default::default(),
        tds: Default::default(),
        nice_tds: Default::default(),
        servants: Default::default(),
        ces: Default::default(),
        ccs: Default::default(),
        mcs: Default::default(),
        releases: Default::default(),
        ais: Default::default(),
    };
    Ok(GAME.get_or_init(|| g))
}

impl GameData {
    /// Ids of one kind of object, sorted.
    pub fn ids(&self, kind: &str) -> Vec<i64> {
        let index = match kind {
            "funcs" => &self.funcs_raw,
            "skills" => &self.skills_raw,
            "tds" => &self.tds_raw,
            "servants" => &self.servants_raw,
            "ces" => &self.ces_raw,
            "ccs" => &self.ccs_raw,
            "mcs" => &self.mcs_raw,
            "phases" => &self.phases_raw,
            _ => panic!("unknown kind {kind}"),
        };
        let mut v: Vec<i64> = index.keys().copied().collect();
        v.sort();
        v
    }
    pub fn func(&self, id: i64) -> Option<&'static BaseFunc> {
        cached_ref(&self.funcs, id, || Some(BaseFunc::leak(&raw_obj(self.funcs_raw.get(&id)?))))
    }
    pub fn skill(&self, id: i64) -> Option<&'static Skill> {
        cached(&self.skills, id, || Some(Skill::new(&raw_obj(self.skills_raw.get(&id)?))))
    }
    /// Skills that the base data lacks, such as ones the app would fetch online.
    pub fn add_skill(&self, o: &Obj) {
        let s = Skill::leak(o);
        self.skills.write().unwrap().insert(s.id, Some(s));
    }
    fn td_json(&self, id: i64) -> Option<Obj> {
        Some(raw_obj(self.tds_raw.get(&id)?))
    }
    pub fn td(&self, id: i64) -> Option<&'static BaseTd> {
        cached(&self.tds, id, || Some(BaseTd::new(&self.td_json(id)?)))
    }
    /// A TD the base data lacks (the app fetches it online as a full `NiceTd`).
    pub fn add_td(&self, o: &Obj) {
        let t = Td::leak(o);
        self.nice_tds.write().unwrap().insert(t.id, Some(t));
    }
    pub fn added_td(&self, id: i64) -> Option<&'static Td> {
        self.nice_tds.read().unwrap().get(&id).copied().flatten()
    }
    pub fn entity_json(&self, id: i64) -> Option<Obj> {
        Some(raw_obj(self.entities_raw.get(&id)?))
    }
    pub fn servant(&self, id: i64) -> Option<&'static Servant> {
        cached(&self.servants, id, || Some(Servant::new(&raw_obj(self.servants_raw.get(&id)?))))
    }
    pub fn servant_by_no(&self, no: i64) -> Option<&'static Servant> {
        self.servant(*self.servant_no.get(&no)?)
    }
    pub fn craft_essence(&self, id: i64) -> Option<&'static CraftEssence> {
        cached(&self.ces, id, || {
            let o = raw_obj(self.ces_raw.get(&id)?);
            let i = |k| int_or(&o, k, 0);
            let (atk, hp) = self.growth(i("growthCurve"), (i("atkBase"), i("atkMax")), (i("hpBase"), i("hpMax")));
            Some(CraftEssence {
                id,
                collectionNo: i("collectionNo"),
                flags: o.get("flags").and_then(Value::as_array).into_iter().flatten().filter_map(|f| f.as_str().map(String::from)).collect(),
                skills: objs(&o, "skills").map(NiceSkill::leak).collect(),
                atkGrowth: atk,
                hpGrowth: hp,
                lvMax: i("lvMax"),
                rarity: i("rarity"),
                bondEquipOwner: int(&o, "bondEquipOwner"),
            })
        })
    }
    pub fn command_code(&self, id: i64) -> Option<&'static CommandCode> {
        cached(&self.ccs, id, || {
            let o = raw_obj(self.ccs_raw.get(&id)?);
            Some(CommandCode { id, collectionNo: int_or(&o, "collectionNo", 0), skills: objs(&o, "skills").map(NiceSkill::leak).collect() })
        })
    }
    pub fn mystic_code(&self, id: i64) -> Option<&'static MysticCode> {
        cached(&self.mcs, id, || {
            let o = raw_obj(self.mcs_raw.get(&id)?);
            Some(MysticCode { id, skills: objs(&o, "skills").map(NiceSkill::leak).collect(), maxLv: int_or(&o, "maxLv", 0) })
        })
    }

    pub fn action(&self, a: BuffAction) -> Option<&ActionInfo> {
        self.buffActions[a as usize].as_ref()
    }
    pub fn check_plus(&self, a: BuffAction, t: BuffType) -> bool {
        self.action(a).is_some_and(|i| i.plusTypes.contains(&t))
    }
    pub fn check_minus(&self, a: BuffAction, t: BuffType) -> bool {
        self.action(a).is_some_and(|i| i.minusTypes.contains(&t))
    }
    pub fn has_card(&self, card: i64) -> bool {
        self.cardInfo.contains_key(&card)
    }
    /// `getCardInfo`; throws in Dart when missing.
    pub fn card_info(&self, card: i64, pos: Option<i64>) -> Result<&CardInfo, String> {
        let rows = self.cardInfo.get(&card).ok_or_else(|| format!("CardInfo of {card} not found"))?;
        let row = match pos {
            None => rows.first(),
            Some(p) => rows.iter().find(|r| r.0 == p),
        };
        row.map(|r| &r.1).ok_or_else(|| format!("CardInfo of {card} at pos {pos:?} not found"))
    }
    pub fn class_relation(&self, attacker: i64, defender: i64) -> i64 {
        let rel = |c| Some(self.classInfo.get(&c)?.relationId);
        let r = || self.classRelation.get(&(rel(attacker)?, rel(defender)?)).copied();
        r().unwrap_or(1000)
    }
    pub fn attribute_relation(&self, a: ServantSubAttribute, d: ServantSubAttribute) -> i64 {
        self.attributeRelation.get(&(a, d)).copied().unwrap_or(1000)
    }
    pub fn func_detail(&self, v: i64) -> Option<&(bool, Vec<i64>)> {
        self.funcTypeDetail.get(&v)
    }
    /// `isIgnoreValueUpFuncType`; Chaldea also asks this table for buff types.
    pub fn ignore_value_up(&self, v: i64) -> bool {
        self.func_detail(v).is_some_and(|d| d.0)
    }
    pub fn buff_ignore_value_up(&self, v: i64) -> bool {
        self.buffTypeDetail.get(&v).copied().unwrap_or(false)
    }
    /// The app fetches common releases and AI online; they are not part of the game data files.
    pub fn common_release(&self, id: i64) -> Option<&'static [CommonRelease]> {
        self.releases.read().unwrap().get(&id).copied()
    }
    pub fn add_common_release(&self, id: i64, l: Vec<CommonRelease>) {
        self.releases.write().unwrap().insert(id, Vec::leak(l));
    }
    /// `mainAis` of a `NiceAiCollection`, in `sortedAis` order.
    pub fn ai(&self, field: bool, id: i64) -> Option<&'static AiSet> {
        self.ais.read().unwrap().get(&(field, id)).copied()
    }
    /// Also for enemies: the game data only has servants a player can have.
    pub fn add_servant(&self, o: &Obj) {
        let s = Servant::new(o);
        self.servants.write().unwrap().insert(s.id, Some(leak(s)));
    }
    pub fn add_ai(&self, field: bool, id: i64, l: AiSet) {
        self.ais.write().unwrap().insert((field, id), leak(l));
    }
    pub fn limit_hides(&self, svt_id: i64, limit: Option<i64>) -> Vec<&LimitHide> {
        [-1, svt_id]
            .iter()
            .filter_map(|k| self.svtLimitHides.get(k))
            .flatten()
            .filter(|h| limit.is_none_or(|l| h.limits.contains(&-1) || h.limits.contains(&l)))
            .collect()
    }
    /// `SvtExpData.from`: (atk, hp)
    pub fn growth(&self, ty: i64, atk: (i64, i64), hp: (i64, i64)) -> (Vec<i64>, Vec<i64>) {
        let Some((lv, curve)) = self.svtExp.get(&ty) else { return (vec![], vec![]) };
        let skip = (lv.first() == Some(&0)) as usize;
        let at = |(b, m): (i64, i64)| curve.iter().skip(skip).map(|e| b + (m - b) * e / 1000).collect();
        (at(atk), at(hp))
    }
}

fn cached_ref<T>(c: &Cache<i64, T>, k: i64, make: impl FnOnce() -> Option<&'static T>) -> Option<&'static T> {
    if let Some(x) = c.read().unwrap().get(&k) {
        return *x;
    }
    let made = make();
    *c.write().unwrap().entry(k).or_insert(made)
}

/// Add what the app downloads one by one: Atlas Academy JSON files named `<id>.json` in the folders
/// `ai_svt`/`svt`, `ai_field`/`field`, `common-release`, `skill`, `NP` and `svt_nice` (enemies' cards).
pub fn load_atlas(dir: &Path) -> Result<(), String> {
    let each = |sub: &str, add: &dyn Fn(i64, Value) -> Option<()>| -> Result<(), String> {
        let Ok(files) = std::fs::read_dir(dir.join(sub)) else { return Ok(()) };
        for f in files.flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e == "json")) {
            let bad = |e: &str| format!("{}: {e}", f.display());
            let id = f.file_stem().and_then(|s| s.to_str()?.parse().ok()).ok_or_else(|| bad("the name is not an id"))?;
            let v = serde_json::from_str(&std::fs::read_to_string(&f).map_err(|e| bad(&e.to_string()))?).map_err(|e| bad(&e.to_string()))?;
            add(id, v).ok_or_else(|| bad("unexpected JSON"))?;
        }
        Ok(())
    };
    let g = game();
    for (sub, field) in [("ai_svt", false), ("svt", false), ("ai_field", true), ("field", true)] {
        each(sub, &|id, v| Some(g.add_ai(field, id, crate::ai::parse_collection(v.as_object()?))))?;
    }
    each("svt_nice", &|_, v| Some(g.add_servant(v.as_object()?)))?;
    each("skill", &|_, v| Some(g.add_skill(v.as_object()?)))?;
    each("NP", &|_, v| Some(g.add_td(v.as_object()?)))?;
    each("common-release", &|id, v| {
        Some(g.add_common_release(id, v.as_array()?.iter().filter_map(Value::as_object).map(CommonRelease::new).collect()))
    })
}
