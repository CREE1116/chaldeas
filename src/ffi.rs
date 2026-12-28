//! C interface, used by ../__init__.py. Strings are UTF-8 JSON; every returned string is
//! freed with `ce_free_str`. Fallible calls return null on success and the error text otherwise.
use crate::action::ACTIONS;
use crate::battle::*;
use crate::enums::{BuffType, FuncTargetType};
use crate::skill::SkillInfo;
use crate::gamedata::{game, load, load_atlas, parse_buff_type, parse_func_type};
use serde_json::Value;
use std::ffi::{c_char, CStr, CString};

fn out(s: String) -> *mut c_char {
    CString::new(s.replace('\0', "")).unwrap().into_raw()
}
fn error(r: Result<(), String>) -> *mut c_char {
    r.err().map_or(std::ptr::null_mut(), out)
}
unsafe fn text<'a>(p: *const c_char) -> &'a str {
    if p.is_null() { "" } else { CStr::from_ptr(p).to_str().unwrap_or("") }
}
fn object(s: &str) -> Result<serde_json::Map<String, Value>, String> {
    serde_json::from_str(s).map_err(|e| format!("bad JSON: {e}"))
}

/// # Safety
/// `dir` is a C string.
#[no_mangle]
pub unsafe extern "C" fn ce_load(dir: *const c_char) -> *mut c_char {
    error(guard(|| load(text(dir).as_ref()).map(|_| ())).and_then(|r| r))
}
/// # Safety
/// `dir` is a C string. Call `ce_load` first.
#[no_mangle]
pub unsafe extern "C" fn ce_load_atlas(dir: *const c_char) -> *mut c_char {
    error(guard(|| load_atlas(text(dir).as_ref())).and_then(|r| r))
}
/// A battle from a scenario object (see README), or null with `*err` set.
/// # Safety
/// `scenario` is a C string, `err` points to a string pointer.
#[no_mangle]
pub unsafe extern "C" fn ce_new(scenario: *const c_char, err: *mut *mut c_char) -> *mut Battle {
    match guard(|| Battle::from_scenario(&object(text(scenario))?)).and_then(|r| r) {
        Ok(b) => Box::into_raw(Box::new(b)),
        Err(e) => {
            *err = out(e);
            std::ptr::null_mut()
        }
    }
}
/// # Safety
/// `b` is a live battle.
#[no_mangle]
pub unsafe extern "C" fn ce_clone(b: *const Battle) -> *mut Battle {
    Box::into_raw(Box::new((*b).clone()))
}
/// # Safety
/// `b` and `from` are live battles; `b` becomes a copy of `from`.
#[no_mangle]
pub unsafe extern "C" fn ce_copy(b: *mut Battle, from: *const Battle) {
    (*b).clone_from(&*from);
}
/// # Safety
/// `b` is a live battle and is not used afterwards.
#[no_mangle]
pub unsafe extern "C" fn ce_free(b: *mut Battle) {
    drop(Box::from_raw(b));
}
/// # Safety
/// `s` came from this library.
#[no_mangle]
pub unsafe extern "C" fn ce_free_str(s: *mut c_char) {
    if !s.is_null() {
        drop(CString::from_raw(s));
    }
}
/// # Safety
/// `b` is a live battle, `action` a C string.
#[no_mangle]
pub unsafe extern "C" fn ce_act(b: *mut Battle, action: *const c_char) -> *mut c_char {
    error(object(text(action)).and_then(|a| (*b).act(&a)))
}
/// Do an action by its number.
/// # Safety
/// `b` is a live battle.
#[no_mangle]
pub unsafe extern "C" fn ce_play(b: *mut Battle, id: usize) -> *mut c_char {
    error((*b).play_id(id))
}
/// A servant with the newest version of each skill and of the noble phantasm, in the saved-team format,
/// or `{"error": ..}`.
#[no_mangle]
pub extern "C" fn ce_servant(id: i64, limit: i64) -> *mut c_char {
    let g = game();
    let Some(s) = g.servant(id) else {
        return out(serde_json::json!({ "error": format!("servant {id} is not in the game data") }).to_string());
    };
    let hides = g.limit_hides(id, Some(limit));
    let skill = |n: i64| {
        let hidden = |k: i64| hides.iter().any(|h| h.activeSkills.get(&n).is_some_and(|l| l.contains(&k)));
        s.groupedActiveSkills.get(&n).and_then(|l| l.iter().rev().map(|k| k.id).find(|k| !hidden(*k)))
    };
    let td = s.groupedNoblePhantasms.get(&1).and_then(|l| l.iter().rev().map(|t| t.id).find(|t| !hides.iter().any(|h| h.tds.contains(t))));
    out(serde_json::json!({
        "svtId": id, "limitCount": limit, "lv": s.lvMax, "skillIds": [skill(1), skill(2), skill(3)], "skillLvs": [10, 10, 10],
        "tdId": td, "tdLv": 5, "atkFou": 1000, "hpFou": 1000,
    }).to_string())
}
/// Start the battle over with this seed.
/// # Safety
/// `b` is a live battle.
#[no_mangle]
pub unsafe extern "C" fn ce_restart(b: *mut Battle, seed: u64) -> *mut c_char {
    error(Battle::new((*b).quest, (*b).setup.clone(), seed).map(|new| *b = new))
}
/// Change only what chance brings from now on.
/// # Safety
/// `b` is a live battle.
#[no_mangle]
pub unsafe extern "C" fn ce_seed(b: *mut Battle, seed: u64) {
    (*b).dice = Dice::new(seed);
}
/// What the quest needs and is not loaded or not supported, as a JSON list.
/// # Safety
/// `b` is a live battle.
#[no_mangle]
pub unsafe extern "C" fn ce_missing(b: *const Battle) -> *mut c_char {
    out(Value::from((*b).missing()).to_string())
}
/// The whole state as JSON, or `{"error": ..}`.
/// # Safety
/// `b` is a live battle.
#[no_mangle]
pub unsafe extern "C" fn ce_state(b: *const Battle) -> *mut c_char {
    out((*b).state().unwrap_or_else(|e| serde_json::json!({ "error": e })).to_string())
}

// ---------------------------------------------------------------- many battles at once

/// Numbers for the whole battle, for each dealt card, for the 15 cards still in the deck, for each of
/// the 3 allies, 6 enemies and 3 allies in reserve, and for each of their buffs.
pub const GLOBALS: usize = 30;
pub const HAND: usize = 5;
pub const DECK: usize = 15;
pub const UNITS: usize = 12;
pub const UNIT: usize = 47;
pub const BUFFS: usize = 24;
pub const BUFF: usize = 5;
pub const OBS: usize = GLOBALS + 5 * HAND + DECK + UNITS * (UNIT + BUFFS * BUFF);

#[no_mangle]
pub extern "C" fn ce_sizes(sizes: &mut [i32; 9]) {
    *sizes = [ACTIONS, OBS, GLOBALS, HAND, DECK, UNITS, UNIT, BUFFS, BUFF].map(|x| x as i32);
}

/// The number of a function (0), function target (1) or buff type (2) name, as in the observation.
/// # Safety
/// `name` is a C string.
#[no_mangle]
pub unsafe extern "C" fn ce_code(kind: i32, name: *const c_char) -> i32 {
    let name = text(name);
    (match kind {
        0 => parse_func_type(name).value(),
        1 => FuncTargetType::from_name(name).unwrap_or(FuncTargetType::unknown).value(),
        _ => parse_buff_type(name).value(),
    }) as i32
}

fn observe(b: &Battle, o: &mut [i32]) {
    o.fill(0);
    let int = |x: i64| x.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
    let flag = |x: bool| x as i32;
    let master = |i: usize| b.masterSkills.get(i);
    let cooldown = |i: usize| master(i).map_or(-1, |k| int(k.chargeTurn));
    let ready = |i: usize| flag(master(i).is_some_and(|k| k.chargeTurn <= 0) && b.can_use_mystic_code_skill(i));
    let id = |k: Option<&SkillInfo>| k.and_then(|k| k.skill()).map_or(0, |k| int(k.id));
    let level = |k: Option<&SkillInfo>| k.map_or(0, |k| int(k.skill_lv()));
    let g = [
        flag(b.is_battle_finished()), flag(b.is_battle_win()), int(b.waveCount), int(b.quest.max_wave()), int(b.turnCount),
        int(b.totalTurnCount), (b.criticalStars * 1000.0).round() as i32, int(b.playerTargetIndex), int(b.enemyTargetIndex),
        b.nonnull_backup(true).len() as i32, b.nonnull_backup(false).len() as i32, flag(b.isFirstSkillInTurn),
        cooldown(0), cooldown(1), cooldown(2), ready(0), ready(1), ready(2), int(b.commandSpells), b.remainingCards.len() as i32,
        id(master(0)), id(master(1)), id(master(2)), level(master(0)), level(master(1)), level(master(2)),
        int(b.stage.map_or(0, |s| s.turnLimit)), int(b.turn_to_survive()), int(b.enemies_to_end()), flag(b.ends_otherwise()),
    ];
    o[..GLOBALS].copy_from_slice(&g);
    let o = &mut o[GLOBALS..];
    for (i, (h, o)) in b.hand.iter().zip(o.chunks_mut(HAND).take(5)).enumerate() {
        if let Some((s, c)) = b.hand_card(i) {
            // servant's place, card of the servant, card type, critical chance (%), can it be played
            o.copy_from_slice(&[int(h.index / 5), int(h.index % 5), int(c.cardType), int(h.stars * 10), flag(b.can_command_card(s, &c))]);
        }
    }
    let o = &mut o[5 * HAND..];
    for c in b.remainingCards.iter().filter(|c| (0..DECK as i64).contains(*c)) {
        o[*c as usize] = 1;
    }
    let units = (0..3).map(|i| b.onFieldAllies.get(i)).chain((0..6).map(|i| b.onFieldEnemies.get(i))).chain((0..3).map(|i| b.backupAllies.get(i)));
    for (s, o) in units.zip(o[DECK..].chunks_mut(UNIT + BUFFS * BUFF)) {
        let Some(s) = s.copied().flatten() else { continue };
        let v = &b.svts[s];
        let np = b.get_np_card(s);
        let u = [
            1, int(v.svtId), int(v.uniqueId), int(v.level), int(v.hp), int(b.max_hp(s)), int(v.atk()), int(v.np), int(v.npLineCount),
            if v.isPlayer { 0 } else { int(v.enemy().chargeTurn) }, int(b.logical_class_id(s)), int(b.attribute(s).value()),
            int(b.rarity(s)), flag(b.can_select_np(s)), flag(b.can_order_change(s)), flag(b.can_attack(s)),
            np.as_ref().map_or(0, |c| int(c.cardType)), np.as_ref().map_or(0, |c| flag(c.is_all())), int(v.limit_count()),
            int(v.shiftNpcIds.len() as i64 - v.shiftDeckIndex - 1),
        ];
        o[..u.len()].copy_from_slice(&u);
        for i in 0..3 {
            let k = v.skills.get(i).filter(|k| k.skill().is_some());
            o[20 + i] = k.map_or(-1, |k| int(k.chargeTurn));
            o[23 + i] = flag(k.is_some_and(|k| k.chargeTurn <= 0) && b.can_use_skill_ignore_cooldown(s, i as i64));
            o[35 + i] = id(k);
            o[40 + i] = level(k);
        }
        for (c, o) in b.get_cards(s).iter().zip(&mut o[26..31]) {
            *o = int(c.cardType);
        }
        let count = |ty: BuffType| v.buffs.active.iter().filter(|x| b.buffs[**x].buff.ty == ty).count() as i32;
        o[31..34].copy_from_slice(&[count(BuffType::guts), count(BuffType::invincible), count(BuffType::avoidance)]);
        o[34] = v.buffs.active.len() as i32;
        o[38] = np.and_then(|c| c.td).map_or(0, |t| int(t.id));
        o[39] = if v.isPlayer { 0 } else { int(v.enemy().criticalRate) };
        o[43] = int(v.td_lv());
        o[44..47].copy_from_slice(&[flag(b.is_key(s)), int(b.breaks_to_end(s)), int(b.hp_to_end(s))]);
        // The newest buffs, when there are more than fit.
        for (x, o) in v.buffs.active.iter().rev().zip(o[UNIT..].chunks_mut(BUFF)) {
            let x = &b.buffs[*x];
            o.copy_from_slice(&[int(x.buff.id), int(x.buff.ty.value()), int(x.param), int(x.logicTurn), int(x.count)]);
        }
    }
}

/// Status of a battle after a step.
fn status(b: &Battle, r: &Result<(), String>) -> i32 {
    match r {
        Err(_) => -1,
        _ if b.is_battle_win() => 1,
        _ if b.is_battle_finished() => 2,
        _ => 0,
    }
}

struct Shared<T>(*mut T);
unsafe impl<T> Sync for Shared<T> {}
impl<T> Shared<T> {
    fn get(&self) -> *mut T {
        self.0
    }
}

/// Step `n` battles on `threads` threads, each by the number of its action; -1 does nothing and
/// -2 starts the battle over with its number in `seeds` (else unused, may be null).
/// `results` gets 0 going on, 1 won, 2 lost, -1 refused (that battle is unchanged). `obs` (`n * OBS`)
/// and `mask` (`n * ACTIONS`, 1 for each action allowed next) may be null.
/// # Safety
/// `battles` holds `n` different live battles and the arrays have the sizes above.
#[no_mangle]
pub unsafe extern "C" fn ce_step(battles: *const *mut Battle, n: usize, actions: *const i32, seeds: *const u64, results: *mut i32, obs: *mut i32, mask: *mut u8, threads: usize) {
    let (battles, actions) = (std::slice::from_raw_parts(battles, n), std::slice::from_raw_parts(actions, n));
    let ptrs: Vec<Shared<Battle>> = battles.iter().map(|b| Shared(*b)).collect();
    let (seeds, results, obs, mask) = (Shared(seeds as *mut u64), Shared(results), Shared(obs), Shared(mask));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if i >= n {
                return;
            }
            let b = &mut *ptrs[i].get();
            let r = match actions[i] {
                -1 => Ok(()),
                -2 => Battle::new(b.quest, b.setup.clone(), *seeds.get().add(i)).map(|new| *b = new),
                a => b.play_id(a as usize),
            };
            let seen = guard(|| {
                if !obs.get().is_null() {
                    let o = std::slice::from_raw_parts_mut(obs.get().add(i * OBS), OBS);
                    b.peek(|b| observe(b, o));
                }
                if !mask.get().is_null() {
                    b.legal(std::slice::from_raw_parts_mut(mask.get().add(i * ACTIONS), ACTIONS));
                }
            });
            *results.get().add(i) = guard(|| status(b, &r.and(seen))).unwrap_or(-1);
        }
    };
    crate::fast::on_threads(threads.clamp(1, n.max(1)), &work);
}
