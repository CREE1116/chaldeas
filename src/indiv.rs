//! Port of models/gamedata/individuality.dart. `None` keeps Dart's null rules.

fn split(a: &[i64]) -> (Vec<i64>, Vec<i64>) {
    let mut unsigned = vec![];
    let mut signed = vec![];
    for &x in a {
        if x < 1 { signed.push(-x) } else { unsigned.push(x) }
    }
    (unsigned, signed)
}

pub fn is_partial_match(selfs: &[i64], targets: &[i64]) -> bool {
    targets.iter().any(|t| selfs.contains(t))
}

pub fn is_match(selfs: &[i64], targets: &[i64]) -> bool {
    targets.iter().all(|t| selfs.contains(t))
}

type Cmp = fn(&[i64], &[i64]) -> bool;

/// `checkSignedIndividualities2`
pub fn check2(selfs: Option<&[i64]>, signed: Option<&[i64]>, matched: Cmp, mismatch: Cmp) -> bool {
    let (Some(s), Some(t)) = (selfs, signed) else { return true };
    if t.is_empty() {
        return true;
    }
    if s.is_empty() {
        return false;
    }
    if let [x] = *t {
        // both comparers agree on a single trait
        return if x < 1 { !s.contains(&-x) } else { s.contains(&x) };
    }
    let (u, n) = split(t);
    (n.is_empty() || !mismatch(s, &n)) && (u.is_empty() || matched(s, &u))
}

/// `checkSignedIndivPartialMatch`
pub fn check_partial(selfs: Option<&[i64]>, signed: Option<&[i64]>) -> bool {
    check2(selfs, signed, is_partial_match, is_partial_match)
}

/// `checkSignedIndivAllMatch`
pub fn check_all(selfs: Option<&[i64]>, signed: Option<&[i64]>) -> bool {
    check2(selfs, signed, is_match, is_match)
}

/// `checkSignedIndividualitiesPartialMatch`
pub fn check_or(selfs: Option<&[i64]>, signed: Option<&[i64]>, matched: Cmp, mismatch: Cmp) -> bool {
    let (Some(s), Some(t)) = (selfs, signed) else { return true };
    if t.is_empty() {
        return true;
    }
    if s.is_empty() {
        return false;
    }
    let (u, n) = split(t);
    if !u.is_empty() && matched(s, &u) {
        return true;
    }
    !n.is_empty() && !mismatch(s, &n)
}

/// `isPartialMatchArrayCount` with both lists given and non-empty.
fn partial_count(s: &[i64], t: &[i64], above: i64, below: i64) -> bool {
    t.iter().any(|x| {
        let c = s.iter().filter(|y| *y == x).count() as i64;
        if above < 1 {
            if below < 1 {
                return false;
            }
        } else {
            if below < 1 {
                return above <= c;
            }
            if above > c {
                return false;
            }
        }
        below >= c
    })
}

/// `checkSignedIndividualitiesCount` with `isPartialMatchArrayCount` on both sides (the only use).
pub fn check_count(selfs: Option<&[i64]>, targets: &[i64], above: i64, below: i64) -> bool {
    if above <= 0 && below <= 0 {
        return true;
    }
    let Some(s) = selfs else { return true };
    if targets.is_empty() {
        return true;
    }
    if s.is_empty() {
        return false;
    }
    let (u, n) = split(targets);
    let v16 = u.is_empty() || partial_count(s, &u, above, below);
    let v17 = n.is_empty() || !partial_count(s, &n, above, below);
    v17 && v16
}

/// `checkSignedMultiIndividuality`
pub fn check_multi(selfs: Option<&[i64]>, signed: Option<&[Vec<i64>]>) -> bool {
    match signed {
        None => true,
        Some(l) => l.is_empty() || l.iter().any(|t| check_all(selfs, Some(t))),
    }
}

/// `getMatchedTotalCount`
pub fn matched_total(selfs: &[i64], targets: &[i64]) -> i64 {
    targets.iter().map(|t| selfs.iter().filter(|s| *s == t).count() as i64).sum()
}

/// `getSignedMatchedTotalCountMultiIndividuality`
pub fn signed_matched_multi(selfs: &[i64], targets: &[Vec<i64>]) -> i64 {
    targets.iter().filter(|t| check2(Some(selfs), Some(t), is_match, is_partial_match)).count() as i64
}

/// `countAnyTraits` of buff_utils.dart
pub fn count_any(mine: &[i64], required: &[i64]) -> i64 {
    mine.iter().filter(|&&m| required.iter().any(|&r| m == r || (r < 0 && m.abs() != r.abs()))).count() as i64
}

/// `checkSignedMultiIndividualityAllowEmptySelf`
pub fn check_multi_allow_empty(selfs: Option<&[i64]>, signed: Option<&[Vec<i64>]>) -> bool {
    let Some(l) = signed.filter(|l| !l.is_empty()) else { return true };
    l.iter().any(|t| {
        let Some(s) = selfs else { return true };
        let (u, n) = split(t);
        (n.is_empty() || !is_partial_match(s, &n)) && (u.is_empty() || is_match(s, &u))
    })
}
