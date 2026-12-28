//! The state of a battle as JSON, and the actions of a scenario. `tools/oracle/trace_test.dart`
//! writes the same from the original.
use crate::battle::*;
use crate::card::Card;
use crate::gamedata::*;
use crate::quest::Quest;
use crate::setup::{Options, Team};
use std::hash::{BuildHasher, Hasher};
use std::sync::Arc;
use crate::skill::SkillInfo;
use crate::valsrc::{as_int, Obj};
use serde_json::{json, Value};

fn card(c: Option<&Card>) -> Value {
    let Some(c) = c else { return Value::Null };
    json!([c.cardType, c.cardIndex, c.cardStrengthen, c.npGain, c.critical, c.td.map(|t| t.id), c.hits, c.traits()])
}

fn skill_id(k: &SkillInfo) -> Option<i64> {
    k.skill().map(|s| s.id)
}

impl Battle {
    fn buff_json(&self, l: &[Bid]) -> Value {
        let one = |b: &Bid| {
            let b = &self.buffs[*b];
            json!([
                b.buff.id, b.addOrder, b.count, b.logicTurn, b.param, b.additionalParam, b.intervalTurn.get(),
                b.ownerUniqueId, b.activatorUniqueId, b.isUsed.get(), b.tdTypeChange.map(|t| t.id), b.check_act(), b.check_field(),
                b.vals.Value
            ])
        };
        l.iter().map(one).collect()
    }

    fn svt_json(&self, s: Option<Sid>) -> Value {
        let Some(s) = s else { return Value::Null };
        let v = &self.svts[s];
        let maxHp = self.max_hp(s);
        let points: Obj = v.curBattlePoints.iter().map(|(k, p)| (k.to_string(), json!([p.0, p.1]))).collect();
        json!({
            "uid": v.uniqueId, "svt": v.svtId, "limit": v.limit_count(), "lv": v.level, "hp": v.hp, "maxHp": maxHp,
            "atk": v.atk(), "np": v.np, "npLine": v.npLineCount, "usedNp": v.usedNpThisTurn, "field": v.fieldIndex,
            "deck": v.deckIndex, "reduced": v.reducedHp, "accum": v.accumulationDamage,
            "skills": v.skills.iter().map(|k| json!([skill_id(k), k.chargeTurn, k.rankUp, k.skill_lv()])).collect::<Vec<_>>(),
            "usable": (0..v.skills.len()).map(|i| self.can_use_skill_ignore_cooldown(s, i as i64)).collect::<Vec<_>>(),
            "passive": self.buff_json(&v.buffs.passive),
            "active": self.buff_json(&v.buffs.active),
            "code": self.buff_json(&v.buffs.commandCode),
            "points": points,
            "shift": [v.shiftDeckIndex, v.shiftLowLimit],
            "cards": self.get_cards(s).iter().map(|c| card(Some(c))).collect::<Vec<_>>(),
            "npCard": card(self.get_np_card(s).as_ref()),
            "canNp": self.can_np(s),
            "selectNp": self.can_select_np(s),
            "orderChange": self.can_order_change(s),
            "traits": self.get_traits(s, &[]),
            "class": self.logical_class_id(s),
            "attribute": self.attribute(s).value(),
            "rarity": self.rarity(s),
            "lastHitBy": v.lastHitBy.map(|h| self.svts[h].uniqueId),
        })
    }

    pub fn state(&self) -> Result<Value, String> {
        guard(|| {
            if self.scripted {
                // Asking marks buffs as used in the app, and the comparison includes that.
                return self.state_json();
            }
            let mut o = self.peek(|b| b.state_json());
            let card = |(i, c): (usize, &HandCard)| self.hand_card(i).map(|(_, card)| json!([c.index / 5, c.index % 5, card.cardType, c.stars * 10]));
            o["hand"] = self.hand.iter().enumerate().map(card).collect();
            o["commandSpells"] = self.commandSpells.into();
            o
        })
    }

    fn state_json(&self) -> Value {
        let svts = |l: &[Option<Sid>]| l.iter().map(|s| self.svt_json(*s)).collect::<Vec<_>>();
        json!({
            "wave": self.waveCount, "turn": self.turnCount, "total": self.totalTurnCount, "stars": self.criticalStars,
            "targets": [self.playerTargetIndex, self.enemyTargetIndex],
            "win": self.is_battle_win(), "finished": self.is_battle_finished(), "first": self.isFirstSkillInTurn,
            "cardDealt": self.cardDealt, "cards": self.currentCards, "cardsLeft": self.remainingCards,
            "master": self.masterSkills.iter().map(|k| json!([skill_id(k), k.chargeTurn, k.skill_lv()])).collect::<Vec<_>>(),
            "canMaster": (0..self.masterSkills.len()).map(|i| self.can_use_mystic_code_skill(i)).collect::<Vec<_>>(),
            "field": self.buff_json(&self.fieldBuffs),
            "traits": self.quest_individuality(),
            "allies": svts(&self.onFieldAllies),
            "enemies": svts(&self.onFieldEnemies),
            "backupAllies": svts(&self.backupAllies),
            "backupEnemies": svts(&self.backupEnemies),
        })
    }

    /// Start the battle of `{quest: [id, phase] | {..}, team: {..}, options: {..}, delegate: {..}}`.
    pub fn from_scenario(o: &Obj) -> Result<Battle, String> {
        let none = Obj::new();
        let opt = opt_obj(o, "options").unwrap_or(&none);
        let off = opt.get("disableEvent").and_then(Value::as_bool).unwrap_or(false);
        let quest = match o.get("quest") {
            Some(Value::Object(q)) => guard(|| Quest::leak(q, off))?,
            q => {
                let q = ints(q).filter(|q| q.len() == 2).ok_or("quest must be [id, phase] or a quest object")?;
                guard(|| Quest::bundled(q[0], q[1], off))?.ok_or_else(|| format!("quest {}/{} is not in the game data", q[0], q[1]))?
            }
        };
        let team = guard(|| Team::from_json(opt_obj(o, "team").unwrap_or(&none)))??;
        let scripted = o.get("scripted").and_then(Value::as_bool).unwrap_or(false);
        let mut options = Options { simulateAi: !scripted, simulateEnemy: !scripted, ..Options::default() };
        options.update(opt)?;
        let mut delegate = Delegate::default();
        delegate.extend(opt_obj(o, "delegate").unwrap_or(&none));
        let seed = o.get("seed").and_then(Value::as_u64).unwrap_or_else(|| std::collections::hash_map::RandomState::new().build_hasher().finish());
        Battle::new(quest, Arc::new(Setup { team, options, delegate, scripted }), seed)
    }

    /// One action as `{kind: arguments}`.
    pub fn act(&mut self, a: &Obj) -> Result<(), String> {
        let (kind, v) = a.iter().next().filter(|_| a.len() == 1).ok_or("an action is an object with one key")?;
        let pos = |v: &Value| v.as_u64().map(|x| x as usize);
        let item = |i: usize| v.get(i).unwrap_or(&Value::Null);
        let bad = || format!("bad arguments for {kind}: {v}");
        match kind.as_str() {
            "skill" => self.activate_svt_skill(pos(item(0)).ok_or_else(bad)?, pos(item(1)).ok_or_else(bad)?),
            "master" => self.activate_mystic_code_skill(pos(v).ok_or_else(bad)?),
            "custom" => {
                let k = match item(0) {
                    Value::Object(o) => guard(|| Skill::leak(o))?,
                    id => {
                        let id = as_int(id).ok_or_else(bad)?;
                        guard(|| game().skill(id))?.ok_or_else(|| format!("skill {id} is not in the game data"))?
                    }
                };
                let actor = as_int(item(2)).and_then(|u| self.servant_data(u, false));
                self.activate_custom_skill(actor, k, as_int(item(1)).unwrap_or(1), item(3).as_bool().unwrap_or(true))
            }
            "cards" => {
                let pick = |c: &Value| {
                    let card = c.get(1).and_then(pos);
                    Some(Pick { svt: pos(c.get(0)?)?, card, critical: c.get(2).and_then(Value::as_bool).unwrap_or(false) })
                };
                let picks: Vec<Pick> = v.as_array().and_then(|l| l.iter().map(pick).collect()).ok_or_else(bad)?;
                self.player_turn(&picks)
            }
            "target" => {
                self.playerTargetIndex = as_int(item(0)).ok_or_else(bad)?;
                self.enemyTargetIndex = as_int(item(1)).ok_or_else(bad)?;
                Ok(())
            }
            "commandSpell" => match v.as_str() {
                Some("hp") => self.command_spell_repair_hp(),
                Some("np") => self.command_spell_release_np(),
                Some("charge") => self.charge_ally_np(),
                _ => Err(bad()),
            },
            "enemyCard" => self.enemy_attack(pos(item(0)).ok_or_else(bad)?, as_int(item(1)), item(2).as_bool().unwrap_or(false)),
            "enemySkill" => self.enemy_skill(pos(item(0)).ok_or_else(bad)?, as_int(item(1)).ok_or_else(bad)?),
            "enemyEnd" => self.end_enemy_actions(),
            "skipWave" => self.skip_wave(),
            "counter" => self.activate_counter(pos(v).ok_or_else(bad)?),
            "resetCd" => {
                self.reset_skill_cd(pos(v));
                Ok(())
            }
            "id" => self.play_id(pos(v).ok_or_else(bad)?),
            "options" => self.options.update(v.as_object().ok_or_else(bad)?),
            "delegate" => {
                self.delegate = Delegate::default();
                self.delegate.extend(v.as_object().ok_or_else(bad)?);
                Ok(())
            }
            _ => Err(format!("unknown action {kind}")),
        }
    }
}

/// FNV-1a over a JSON value; whole numbers and floats of the same value count as equal.
pub fn digest(v: &Value) -> u64 {
    fn eat(h: &mut u64, bytes: &[u8]) {
        for b in bytes {
            *h = (*h ^ *b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    fn walk(h: &mut u64, v: &Value) {
        match v {
            Value::Number(n) => eat(h, &n.as_f64().unwrap().to_bits().to_le_bytes()),
            Value::Array(l) => {
                eat(h, b"[");
                l.iter().for_each(|x| walk(h, x));
                eat(h, b"]");
            }
            Value::Object(o) => {
                let mut keys: Vec<_> = o.keys().collect();
                keys.sort();
                eat(h, b"{");
                for k in keys {
                    eat(h, k.as_bytes());
                    walk(h, &o[k]);
                }
                eat(h, b"}");
            }
            _ => eat(h, v.to_string().as_bytes()),
        }
    }
    let mut h = 0xcbf2_9ce4_8422_2325;
    walk(&mut h, v);
    h
}
