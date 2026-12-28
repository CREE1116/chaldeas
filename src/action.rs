//! Every choice of the player as one number, and which of them are allowed now.
use crate::battle::*;
use crate::enums::*;
use crate::gamedata::Skill;
use std::collections::VecDeque;

/// Places to pick a card from: five dealt cards, then the noble phantasms of the three servants.
pub const SLOTS: usize = 8;
/// Three different slots in order.
pub const CARDS: usize = SLOTS * (SLOTS - 1) * (SLOTS - 2);
/// `servant * 27 + skill * 9 + target * 3 + choice`
pub const SKILL: usize = CARDS;
/// `skill * 9 + target * 3 + choice`; for a change of members the target is the one on the field and
/// the choice the one on the bench.
pub const MASTER: usize = SKILL + 81;
/// `kind * 3 + target`; kind 0 restores HP, 1 fills the NP gauge.
pub const SPELL: usize = MASTER + 27;
/// Aim at the enemy in this place.
pub const TARGET: usize = SPELL + 6;
/// Play the turn with what there is; only when fewer than three cards can be picked.
pub const END: usize = TARGET + 6;
pub const ACTIONS: usize = END + 1;

/// The three slots of a card action.
pub fn slots(mut id: usize) -> [usize; 3] {
    let mut free: Vec<usize> = (0..SLOTS).collect();
    [(SLOTS - 1) * (SLOTS - 2), SLOTS - 2, 1].map(|n| {
        let s = free.remove(id / n);
        id %= n;
        s
    })
}

/// What a skill asks the player.
#[derive(Default)]
struct Asks {
    target: bool,
    swap: bool,
    /// Indices of `SelectAddInfo` buttons that can be chosen.
    buttons: Option<Vec<i64>>,
    td: Option<BuffType>,
}

impl Battle {
    fn asks(&self, k: &Skill, lv: i64, act: Option<Sid>) -> Asks {
        let mut a = Asks::default();
        for f in &k.functions {
            use FuncTargetType::*;
            a.target |= matches!(f.funcTargetType, ptOne | ptOneOther | ptOneAnotherRandom | playerAttackPreselectTargetPtOne);
            a.swap |= f.funcType == FuncType::replaceMember;
            if let Some(b) = f.buff().filter(|b| b.ty == BuffType::tdTypeChange) {
                a.td = Some(b.ty);
            }
        }
        let info = k.script.and_then(|s| s.SelectAddInfo.as_ref()).and_then(|l| l.get(usize::try_from(lv - 1).ok()?));
        a.buttons = info.map(|l| {
            let ok = |i: &usize| l[*i].iter().all(|(c, v)| self.check_script_cond(act, *c, *v));
            (0..l.len()).filter(ok).map(|i| i as i64).collect()
        });
        a
    }

    fn skill_legal(&self, k: &Skill, lv: i64, act: Option<Sid>, target: usize, choice: usize) -> bool {
        let a = self.asks(k, lv, act);
        let ally = self.onFieldAllies.get(target).copied().flatten();
        if a.swap {
            let bench = self.backupAllies.get(choice).copied().flatten();
            return [ally, bench].into_iter().all(|s| s.is_some_and(|s| self.can_order_change(s)));
        }
        if if a.target { ally.is_none() } else { target != 0 } {
            return false;
        }
        match (&a.buttons, a.td) {
            (Some(l), _) => l.contains(&(choice as i64)),
            (_, Some(ty)) => {
                let s = if a.target { ally } else { act };
                choice < s.map_or(0, |s| self.td_change_options(s, ty).len()).max(1)
            }
            _ => choice == 0,
        }
    }

    fn slot_open(&self, i: usize) -> bool {
        if i < SLOTS - 3 {
            self.hand_card(i).is_some()
        } else {
            self.onFieldAllies.get(i + 3 - SLOTS).copied().flatten().is_some_and(|s| self.can_select_np(s))
        }
    }

    /// Fill `mask[id]` with 1 for the actions allowed now, 0 for the others.
    pub fn legal(&self, mask: &mut [u8]) {
        self.peek(|b| b.fill_mask(mask))
    }

    fn fill_mask(&self, mask: &mut [u8]) {
        mask.fill(0);
        if self.is_battle_finished() {
            return;
        }
        let open: [bool; SLOTS] = std::array::from_fn(|i| self.slot_open(i));
        for (i, m) in mask[..CARDS].iter_mut().enumerate() {
            *m = slots_of(i).iter().all(|s| open[*s as usize]) as u8;
        }
        mask[END] = (open.iter().filter(|o| **o).count() < 3) as u8;
        for (s, a) in self.onFieldAllies.iter().take(3).enumerate() {
            let Some(a) = *a else { continue };
            for (i, k) in self.svts[a].skills.iter().take(3).enumerate() {
                let Some(skill) = k.skill().filter(|_| k.chargeTurn <= 0 && self.can_use_skill_ignore_cooldown(a, i as i64)) else { continue };
                for x in 0..9 {
                    mask[SKILL + s * 27 + i * 9 + x] = self.skill_legal(skill, k.skill_lv(), Some(a), x / 3, x % 3) as u8;
                }
            }
        }
        for (i, k) in self.masterSkills.iter().take(3).enumerate() {
            let Some(skill) = k.skill().filter(|_| k.chargeTurn <= 0 && self.can_use_mystic_code_skill(i)) else { continue };
            for x in 0..9 {
                mask[MASTER + i * 9 + x] = self.skill_legal(skill, k.skill_lv(), None, x / 3, x % 3) as u8;
            }
        }
        for (t, a) in self.onFieldAllies.iter().take(3).enumerate() {
            let Some(a) = a.filter(|_| self.commandSpells > 0) else { continue };
            mask[SPELL + t] = (self.svts[a].hp < self.max_hp(a)) as u8;
            mask[SPELL + 3 + t] = !self.svts[a].is_np_full() as u8;
        }
        for (t, e) in self.onFieldEnemies.iter().take(6).enumerate() {
            mask[TARGET + t] = (e.is_some() && self.enemyTargetIndex != t as i64) as u8;
        }
    }

    /// Do the action with this number.
    pub fn play_id(&mut self, id: usize) -> Result<(), String> {
        if self.scripted {
            return Err("a scripted battle takes named actions only".into());
        }
        let mut mask = [0; ACTIONS];
        guard(|| self.legal(&mut mask))?;
        if mask.get(id) != Some(&1) {
            return Err(format!("action {id} is not allowed now"));
        }
        self.delegate = Delegate::default();
        match id {
            0..SKILL => self.play_slots(&slots(id)),
            SKILL..MASTER => {
                let x = id - SKILL;
                let s = self.onFieldAllies[x / 27].unwrap();
                let k = &self.svts[s].skills[x / 9 % 3];
                self.answer(k.skill(), k.skill_lv(), Some(s), x / 3 % 3, x % 3);
                self.activate_svt_skill(x / 27, x / 9 % 3)
            }
            MASTER..SPELL => {
                let x = id - MASTER;
                let k = &self.masterSkills[x / 9];
                self.answer(k.skill(), k.skill_lv(), None, x / 3 % 3, x % 3);
                self.activate_mystic_code_skill(x / 9)
            }
            SPELL..TARGET => {
                self.playerTargetIndex = ((id - SPELL) % 3) as i64;
                if id < SPELL + 3 { self.command_spell_repair_hp() } else { self.command_spell_release_np() }
            }
            TARGET..END => {
                self.enemyTargetIndex = (id - TARGET) as i64;
                Ok(())
            }
            _ => {
                let open: Vec<usize> = self.peek(|b| (0..SLOTS).filter(|i| b.slot_open(*i)).collect());
                self.play_slots(&open)
            }
        }
    }

    fn play_slots(&mut self, l: &[usize]) -> Result<(), String> {
        let pick = |i: &usize| match self.hand.get(*i).filter(|_| *i < SLOTS - 3) {
            Some(c) => Pick { svt: (c.index / 5) as usize, card: Some((c.index % 5) as usize), critical: false },
            None => Pick { svt: *i + 3 - SLOTS, card: None, critical: false },
        };
        let picks: Vec<Pick> = l.iter().map(pick).collect();
        self.player_turn(&picks)
    }

    /// Prepare the answers to what the skill will ask.
    fn answer(&mut self, k: Option<&Skill>, lv: i64, act: Option<Sid>, target: usize, choice: usize) {
        let Some(k) = k else { return };
        let a = self.peek(|b| b.asks(k, lv, act));
        if a.swap {
            self.delegate.replaceMember.push_back((target as i64, choice as i64));
            return;
        }
        if a.target {
            self.playerTargetIndex = target as i64;
        }
        if a.buttons.is_some() {
            self.delegate.skillActSelect.push_back(Some(choice as i64));
        }
        let s = if a.target { self.onFieldAllies[target] } else { act };
        if let (Some(ty), Some(s)) = (a.td, s) {
            // The same answer for every function of the skill that asks.
            self.delegate.tdTypeChange = nth(&self.td_change_options(s, ty), choice as i64).map_or(VecDeque::new(), |c| [c; 6].into());
        }
    }
}

/// `slots` from a table: a mask asks for all of them.
fn slots_of(id: usize) -> [u8; 3] {
    static T: std::sync::LazyLock<Vec<[u8; 3]>> = std::sync::LazyLock::new(|| (0..CARDS).map(|i| slots(i).map(|s| s as u8)).collect());
    T[id]
}

#[test]
fn every_order_of_three_slots_has_one_number() {
    let l: std::collections::BTreeSet<_> = (0..CARDS).map(slots).collect();
    assert_eq!(l.len(), CARDS);
    assert!(l.iter().all(|s| s[0] != s[1] && s[1] != s[2] && s[0] != s[2]));
}
