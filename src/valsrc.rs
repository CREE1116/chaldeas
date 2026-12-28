//! Reads raw JSON the way `DataVals` / `DataScriptBase` do in Chaldea.
use crate::gamedata::BaseFunc;
use super::vals::DataVals;
use serde_json::{Map, Value};

pub type Obj = Map<String, Value>;

/// `value as int`: whole JSON numbers only.
pub fn as_int(v: &Value) -> Option<i64> {
    v.as_i64()
}

fn ints(v: &[Value]) -> Vec<i64> {
    v.iter().filter_map(as_int).collect()
}

pub struct Src<'a>(pub &'a Obj);

impl Src<'_> {
    pub fn has(&self, k: &str) -> bool {
        self.0.contains_key(k)
    }
    pub fn int(&self, k: &str) -> Option<i64> {
        self.0.get(k).and_then(as_int)
    }
    pub fn str(&self, k: &str) -> Option<String> {
        self.0.get(k).and_then(|v| v.as_str()).map(String::from)
    }
    pub fn param(&self, k: &str) -> i64 {
        self.int(k).unwrap_or(0)
    }
    pub fn param_bool(&self, k: &str, absent: bool) -> bool {
        if self.has(k) { self.param(k) != 0 } else { absent }
    }
    pub fn list(&self, k: &str) -> Option<Vec<i64>> {
        match self.0.get(k)? {
            Value::Array(a) => Some(ints(a)),
            v => as_int(v).map(|x| vec![x]),
        }
    }
    pub fn strs(&self, k: &str) -> Option<Vec<String>> {
        Some(self.0.get(k)?.as_array()?.iter().filter_map(|v| v.as_str().map(String::from)).collect())
    }
    pub fn list2(&self, k: &str) -> Option<Vec<Vec<i64>>> {
        match self.0.get(k)? {
            Value::String(s) => Some(
                s.split('|')
                    .map(str::trim)
                    .filter(|x| !x.is_empty())
                    .map(|x| x.split('/').filter_map(|p| p.trim().parse().ok()).collect())
                    .collect(),
            ),
            Value::Array(a) if a.iter().all(Value::is_array) => Some(a.iter().map(|x| ints(x.as_array().unwrap())).collect()),
            _ => None,
        }
    }
    pub fn param_list(&self, k: &str, drop_negative: bool) -> Option<Vec<i64>> {
        match self.0.get(k) {
            Some(Value::Array(a)) => Some(ints(a)),
            Some(Value::String(s)) => Some(s.split('/').filter_map(|p| p.trim().parse().ok()).collect()),
            _ => self.int(k).filter(|&n| n != 0 && !(drop_negative && n < 0)).map(|n| vec![n]),
        }
    }
    /// `"a/b"` or `["a", "b"]`.
    fn ranges(&self, k: &str) -> Option<Vec<String>> {
        match self.0.get(k)? {
            Value::String(s) => Some(s.split('/').map(String::from).collect()),
            _ => self.strs(k),
        }
    }
    fn objs(&self, k: &str) -> Option<Vec<&Obj>> {
        Some(self.0.get(k)?.as_array()?.iter().filter_map(Value::as_object).collect())
    }
}

/// Getters of vals.dart that are not one plain lookup.
#[derive(Clone, Debug, Default)]
#[allow(non_snake_case)]
pub struct Extra {
    pub DependFuncVals: Option<&'static DataVals>,
    /// The function of `DependFuncId`, which the app fetches when the game data lacks it.
    pub DependFunc: Option<&'static BaseFunc>,
    pub TriggeredTargetHpRange: Option<Vec<String>>,
    pub TriggeredTargetHpRateRange: Option<Vec<String>>,
    /// (battlePointId, range)
    pub CheckBattlePointPhaseRange: Option<Vec<(i64, Vec<String>)>>,
    pub TriggeredTargetBattlePointRateRange: Option<Vec<(i64, Vec<String>)>>,
    /// (battlePointPhase, value)
    pub DamageRateBattlePointPhase: Option<Vec<(i64, i64)>>,
    pub addIndividuality: Vec<i64>,
    pub ApplySupportSvt: Option<i64>,
}

impl Extra {
    pub fn from_src(m: &Src) -> Extra {
        let bp = |k: &str| {
            m.objs(k).map(|l| l.iter().map(|o| (Src(o).param("battlePointId"), Src(o).strs("range").unwrap_or_default())).collect())
        };
        let mut add = m.list("AddIndividualtyList").unwrap_or_default();
        add.extend(m.list("AddIndividualityEx").unwrap_or_default());
        Extra {
            DependFuncVals: m.0.get("DependFuncVals").and_then(Value::as_object).map(DataVals::leak),
            DependFunc: m.0.get("DependFunc").and_then(Value::as_object).map(BaseFunc::leak),
            TriggeredTargetHpRange: m.ranges("TriggeredTargetHpRange"),
            TriggeredTargetHpRateRange: m.ranges("TriggeredTargetHpRateRange"),
            CheckBattlePointPhaseRange: bp("CheckBattlePointPhaseRange"),
            TriggeredTargetBattlePointRateRange: bp("TriggeredTargetBattlePointRateRange"),
            DamageRateBattlePointPhase: m
                .objs("DamageRateBattlePointPhase")
                .map(|l| l.iter().map(|o| (Src(o).param("battlePointPhase"), Src(o).param("value"))).collect()),
            addIndividuality: add,
            ApplySupportSvt: m.int("ApplySupportSvt"),
        }
    }
}

impl DataVals {
    pub fn leak(o: &Obj) -> &'static DataVals {
        Box::leak(Box::new(DataVals::from_src(&Src(o))))
    }
    pub fn get_add_individuality(&self) -> &[i64] {
        &self.x.addIndividuality
    }
}

/// `DataVals.isSatisfyRangeText`
pub fn is_satisfy_ranges<S: AsRef<str>>(value: i64, clauses: &[S], force_equal: bool) -> bool {
    if clauses.len() == 1 && clauses[0].as_ref().is_empty() {
        return true;
    }
    clauses.iter().all(|c| range_clause(value, c.as_ref().trim(), force_equal).unwrap_or(false))
}

fn range_clause(value: i64, c: &str, force_equal: bool) -> Option<bool> {
    let first = c.find(|ch: char| ch.is_ascii_digit())?;
    let end = c[first..].find(|ch: char| !ch.is_ascii_digit()).map_or(c.len(), |i| i + first);
    let (pre, num, post) = (c[..first].trim(), &c[first..end], c[end..].trim());
    let t: i64 = num.parse().ok()?;
    let op = if !pre.is_empty() {
        if !post.is_empty() || !["<=", ">=", "!=", "<>", "==", "=", "<", ">"].contains(&pre) {
            return None;
        }
        pre
    } else {
        match post {
            "" => "=",
            "<" => ">",
            "<=" => ">=",
            ">" => "<",
            ">=" => "<=",
            _ => return None,
        }
    };
    Some(match op {
        "<" => value < t || (force_equal && value == t),
        ">" => value > t || (force_equal && value == t),
        "<=" => value <= t,
        ">=" => value >= t,
        "!=" | "<>" => value != t,
        _ => value == t,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_satisfy_range_text(value: i64, text: Option<&str>) -> bool {
        let clauses: Vec<&str> = text.map(|t| t.split('/').collect()).unwrap_or_default();
        is_satisfy_ranges(value, &clauses, false)
    }
    #[test]
    fn ranges() {
        assert!(is_satisfy_range_text(5, Some(">=5")));
        assert!(is_satisfy_range_text(5, Some("5<=")));
        assert!(is_satisfy_range_text(5, Some("3</7>")));
        assert!(!is_satisfy_range_text(8, Some("3</7>")));
        assert!(!is_satisfy_range_text(8, Some("x8")));
        assert!(is_satisfy_range_text(8, Some("")));
        assert!(is_satisfy_range_text(8, None));
    }
}
