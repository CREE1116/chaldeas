//! Port of app/battle/functions/damage.dart and the formulas in app/battle/utils/battle_utils.dart.
//! `Float` in Dart rounds every step to 32 bits, which is what `f32` does here.
use crate::battle::*;
use crate::buff::BuffCheck;
use crate::card::*;
use crate::enums::*;
use crate::gamedata::*;
use crate::indiv;
use crate::svt::{Act, Ask, Hit, Order};
use crate::vals::DataVals;

/// Optional arguments of `Damage.damage` that change the result.
#[derive(Clone, Copy, Debug)]
pub struct Hits {
    pub chainPos: i64,
    pub chainType: Chain,
    pub firstCardType: i64,
    pub shouldTrigger: bool,
    pub shouldDamageRelease: bool,
}

impl Default for Hits {
    fn default() -> Hits {
        Hits { chainPos: 1, chainType: Chain::None, firstCardType: 0, shouldTrigger: true, shouldDamageRelease: true }
    }
}

/// `toModifierFloat`
fn m(v: i64) -> f32 {
    to_mod(v) as f32
}
fn f(v: i64) -> f32 {
    v as f32
}
fn floor(v: f32) -> i64 {
    if !v.is_finite() {
        throw("floor of a number that is not finite");
    }
    v.floor() as i64
}

/// What the three formulas share.
#[derive(Clone, Copy)]
struct Common {
    isNp: bool,
    chainPos: i64,
    card: i64,
    firstCard: i64,
    chain: Chain,
    critical: bool,
}

impl Common {
    fn info(&self) -> Result<&'static CardInfo, String> {
        game().card_info(self.card, Some(if self.isNp { 1 } else { self.chainPos }))
    }
    /// The card whose first-card bonus applies.
    fn first(&self, mighty: i64) -> Result<Option<&'static CardInfo>, String> {
        if self.isNp || !game().has_card(self.firstCard) || self.firstCard == BLANK {
            return Ok(None);
        }
        game().card_info(if self.chain.is_mighty() { mighty } else { self.firstCard }, Some(1)).map(Some)
    }
}

struct DamageParams {
    attack: i64,
    damageRate: i64,
    damageRateModifier: i64,
    totalHits: i64,
    npSpecificAttackRate: i64,
    attackerClass: i64,
    classAdvantage: i64,
    attributeAdvantage: i64,
    cardBuff: i64,
    cardResist: i64,
    attackBuff: i64,
    defenseBuff: i64,
    damageBuff: i64,
    damageDefBuff: i64,
    criticalDamageBuff: i64,
    criticalDamageDefBuff: i64,
    npDamageBuff: i64,
    npDamageDefBuff: i64,
    specialDamageBuff: i64,
    specialDefenseBuff: i64,
    damageAdditionBuff: i64,
    damageReceiveAdditionBuff: i64,
    random: i64,
}

/// `calculateDamage`
fn calculate_damage(c: &Common, p: &DamageParams) -> Result<i64, String> {
    let k = &game().consts;
    let class = game().classInfo.get(&p.attackerClass).ok_or("invalid class")?;
    let card = c.info()?;
    let first = c.first(BUSTER)?.map_or(0.0, |i| m(i.addAtk));
    let critical = if c.critical { m(k.criticalAttackRate) } else { 1.0 };
    let extra = if !is_extra(c.card) {
        1000
    } else if c.chain.is_same_color() {
        k.extraAttackRateGrand
    } else {
        k.extraAttackRateSingle
    };
    let buster_chain =
        if !c.isNp && is_buster(c.card) && c.chain.is_same_color() { m(k.chainbonusBusterRate) * f(p.attack) } else { 0.0 };
    let damage_rate = m(p.damageRate) * m(p.damageRateModifier);
    let damage = m(p.damageBuff) - m(p.damageDefBuff);
    let crit_damage = if c.critical { m(p.criticalDamageBuff) - m(p.criticalDamageDefBuff) } else { 0.0 };
    let np_damage = if c.isNp { m(p.npDamageBuff) - m(p.npDamageDefBuff) } else { 0.0 };
    let hits = (p.totalHits as f64 / 100.0) as f32;
    let total = f(p.attack)
        * damage_rate
        * (first + m(card.adjustAtk) * (1.0 + m(p.cardBuff) - m(p.cardResist)).max(0.0))
        * m(class.attackRate)
        * m(p.classAdvantage)
        * m(p.attributeAdvantage)
        * m(p.random)
        * m(k.attackRate)
        * (1.0 + m(p.attackBuff) - m(p.defenseBuff)).max(0.0)
        * critical
        * m(extra)
        * (1.0 - m(p.specialDefenseBuff)).max(0.0)
        * (1.0 + damage + crit_damage + np_damage).max(0.001)
        * (1.0 + m(p.specialDamageBuff)).max(0.001)
        * m(p.npSpecificAttackRate)
        * hits
        + f(p.damageAdditionBuff)
        + f(p.damageReceiveAdditionBuff)
        + buster_chain;
    if !total.is_finite() {
        return Err("damage is not finite".into());
    }
    Ok(total.max(0.0).floor() as i64)
}

struct AttackNp {
    attackerNpCharge: i64,
    defenderNpRate: i64,
    cardAttackNpRate: i64,
    cardBuff: i64,
    cardResist: i64,
    npGainBuff: i64,
}

/// `calculateAttackNpGain`
fn attack_np(c: &Common, p: &AttackNp, overkill: bool) -> Result<i64, String> {
    let k = &game().consts;
    let first = c.first(ARTS)?.map_or(0.0, |i| m(i.addTdGauge));
    let critical = if c.critical { m(k.criticalTdPointRate) } else { 1.0 };
    let before = f(p.attackerNpCharge)
        * critical
        * m(p.defenderNpRate)
        * (first + m(c.info()?.adjustTdGauge) * (1.0 + m(p.cardBuff) - m(p.cardResist)).max(0.0))
        * m(p.npGainBuff)
        * m(p.cardAttackNpRate);
    Ok(floor(f(floor(before)) * if overkill { m(k.overKillNpRate) } else { 1.0 }))
}

struct DefendNp {
    defenderNpGainRate: i64,
    attackerNpRate: i64,
    cardDefNpRate: i64,
    npGainBuff: i64,
    defenseNpGainBuff: i64,
}

/// `calculateDefendNpGain`
fn defend_np(p: &DefendNp, overkill: bool) -> i64 {
    let before = f(p.defenderNpGainRate) * m(p.attackerNpRate) * m(p.npGainBuff) * m(p.defenseNpGainBuff) * m(p.cardDefNpRate);
    floor(f(floor(before)) * if overkill { m(game().consts.overKillNpRate) } else { 1.0 })
}

struct Star {
    attackerStarGen: i64,
    defenderStarRate: i64,
    cardDropStarRate: i64,
    cardBuff: i64,
    cardResist: i64,
    starGenBuff: i64,
    enemyStarGenResist: i64,
}

/// `calculateStar`
fn star(c: &Common, p: &Star, overkill: bool) -> Result<i64, String> {
    let k = &game().consts;
    let first = c.first(QUICK)?.map_or(0, |i| i.addCritical);
    let gain = f(c.info()?.adjustCritical) * (1.0 + m(p.cardBuff) - m(p.cardResist)).max(0.0);
    let raw = f(p.attackerStarGen) + f(first) + gain + f(p.defenderStarRate) + f(p.starGenBuff) - f(p.enemyStarGenResist)
        + f(if c.critical { k.criticalStarRate } else { 0 });
    let (rate, add) = if overkill { (m(k.overKillStarRate), k.overKillStarAdd) } else { (1.0, 0) };
    Ok(clamp(to_int((raw * m(p.cardDropStarRate) * rate + f(add)) as f64), 0, k.starRateMax))
}

fn ok<T>(r: Result<T, String>) -> T {
    r.unwrap_or_else(|e| throw(e))
}

/// `getOverwriteRate`
fn overwrite_rate(l: Option<&'static Vec<OverwriteRate>>, n: i64) -> Option<&'static OverwriteRate> {
    l?.iter().find(|d| match d.condType.as_str() {
        "TargetNumEqual" => n == d.condValue,
        "TargetNumBelow" => n <= d.condValue,
        "TargetNumAbove" => n >= d.condValue,
        _ => false,
    })
}

impl Battle {
    fn damage_roll(&self) -> i64 {
        let k = &game().consts;
        k.attackRateRandomMin + self.dice.roll(k.attackRateRandomMax - k.attackRateRandomMin)
    }

    fn attack_triggers(&mut self, act: Sid, targets: &[Sid], card: &Card, after: bool) {
        use BuffAction::*;
        let (code_main, code, cmd_main, cmd, atk_main, atk_all) = if after {
            (
                functionCommandcodeattackAfterMainOnly,
                functionCommandcodeattackAfter,
                functionCommandattackAfterMainOnly,
                functionCommandattackAfter,
                functionAttackAfterMainOnly,
                functionAttackAfter,
            )
        } else {
            (
                functionCommandcodeattackBeforeMainOnly,
                functionCommandcodeattackBefore,
                functionCommandattackBeforeMainOnly,
                functionCommandattackBefore,
                functionAttackBeforeMainOnly,
                functionAttackBefore,
            )
        };
        for &t in targets {
            let main = self.is_main_target(t);
            let q = Act { opponent: Some(t), card: Some(card), order: Order::PassiveFirst, ..Act::default() };
            let pick = |l: &[(bool, BuffAction)]| l.iter().filter(|x| x.0).map(|x| x.1).collect::<Vec<_>>();
            self.activate_buffs(act, &pick(&[(main, code_main), (true, code)]), q);
            self.activate_buffs(act, &pick(&[(!card.isTD && main, cmd_main), (!card.isTD, cmd), (main, atk_main), (true, atk_all)]), q);
        }
    }

    /// `Damage.damage`
    pub fn damage(&mut self, func: Option<&'static BaseFunc>, v: &DataVals, act: Sid, targets: &[Sid], card: &Card, h: Hits) {
        use FuncType::*;
        let ty = func.map(|f| f.funcType);
        if !self.rate_ok(v) {
            return;
        }
        if h.shouldTrigger {
            self.attack_triggers(act, targets, card, false);
        }
        let player = self.svts[act].isPlayer;
        let detail = card.detail;
        let over = overwrite_rate(detail.and_then(|d| d.overwriteRates.as_ref()), targets.len() as i64);
        let rate = |o: fn(&OverwriteRate) -> Option<i64>, d: fn(&CardDetail) -> Option<i64>| {
            over.and_then(o).or_else(|| detail.and_then(d)).unwrap_or(1000)
        };
        let common = Common {
            isNp: card.isTD,
            chainPos: h.chainPos,
            card: card.cardType,
            firstCard: h.firstCardType,
            chain: h.chainType,
            critical: card.critical,
        };
        for &t in targets {
            let relation = game().class_relation(self.logical_class_id(act), self.logical_class_id(t));
            let relation = self.overwrite_relation(act, relation, t, card, false);
            let relation = self.overwrite_relation(t, relation, act, card, true);

            let mut hp_ratio = 0;
            if let (Some(damageNpHpratioHigh | damageNpHpratioLow), Some(x)) = (ty, v.Target) {
                let r = self.svts[act].hp as f64 / self.max_hp(act) as f64;
                hp_ratio = to_int(if ty == Some(damageNpHpratioLow) { 1.0 - r } else { r } * x as f64);
            }
            let specific = self.specific_attack_rate(ty, v, act, t);

            // Everything about the attacker, in the order Dart reads it.
            let by = |a: BuffAction| (a, Ask { opponent: Some(t), card: Some(card), ..Ask::default() });
            let mine = |b: &mut Battle, a: BuffAction| {
                let (a, q) = by(a);
                b.get_buff_value(act, a, q)
            };
            let mut p = DamageParams {
                attack: self.svts[act].atk() + card.cardStrengthen,
                totalHits: card.hits.iter().sum(),
                damageRate: if card.isTD { some(v.Value, "Value") + hp_ratio } else { rate(|o| o.damageRate, |d| d.damageRate) },
                damageRateModifier: self.damage_rate_modifier(card, t),
                npSpecificAttackRate: specific,
                attackerClass: self.logical_class_id(act),
                classAdvantage: relation,
                attributeAdvantage: game().attribute_relation(self.attribute(act), self.attribute(t)),
                cardBuff: mine(self, BuffAction::commandAtk),
                attackBuff: mine(self, BuffAction::atk),
                damageBuff: mine(self, BuffAction::damage)
                    + mine(self, BuffAction::damageIndividuality)
                    + mine(self, BuffAction::damageIndividualityActiveonly)
                    + mine(self, BuffAction::damageEventPoint),
                criticalDamageBuff: if card.critical { mine(self, BuffAction::criticalDamage) } else { 0 },
                npDamageBuff: if card.isTD { mine(self, BuffAction::npdamage) } else { 0 },
                specialDamageBuff: mine(self, BuffAction::damageSpecial),
                damageAdditionBuff: mine(self, BuffAction::givenDamage),
                random: if self.scripted { self.options.random } else { self.damage_roll() },
                cardResist: 1000,
                defenseBuff: 1000,
                damageDefBuff: 0,
                criticalDamageDefBuff: 0,
                npDamageDefBuff: 0,
                specialDefenseBuff: 0,
                damageReceiveAdditionBuff: 0,
            };
            let server = |b: &Battle, s: Sid| b.svts[s].niceEnemy.filter(|_| !b.svts[s].isPlayer);
            let (mut np, mut stars, mut def) = (None, None, None);
            if player {
                np = Some(AttackNp {
                    attackerNpCharge: card.npGain,
                    defenderNpRate: server(self, t).map_or(0, |e| e.tdRate),
                    cardAttackNpRate: rate(|o| o.attackNpRate, |d| d.attackNpRate),
                    cardBuff: mine(self, BuffAction::commandNpAtk),
                    npGainBuff: mine(self, BuffAction::dropNp),
                    cardResist: 1000,
                });
                stars = Some(Star {
                    attackerStarGen: self.svts[act].nice_svt().starGen,
                    defenderStarRate: server(self, t).map_or(0, |e| e.starRate),
                    cardDropStarRate: rate(|o| o.dropStarRate, |d| d.dropStarRate),
                    cardBuff: mine(self, BuffAction::commandStarAtk),
                    starGenBuff: mine(self, BuffAction::criticalPoint),
                    cardResist: 1000,
                    enemyStarGenResist: 0,
                });
            }
            if !player || self.svts[t].isPlayer {
                // An ally hitting an ally keeps the default gain parameters.
                def = Some(DefendNp { defenderNpGainRate: 0, attackerNpRate: 0, cardDefNpRate: 1000, npGainBuff: 1000, defenseNpGainBuff: 1000 });
            }
            if !player {
                let q = Ask { opponent: Some(act), card: Some(card), defend: true, ..Ask::default() };
                let gain = self.get_buff_value(t, BuffAction::dropNp, q);
                let (a, d) = (self.get_traits(act, &card.traits()), self.get_traits(t, &[]));
                def = Some(DefendNp {
                    defenderNpGainRate: self.svts[t].defence_np_gain(),
                    attackerNpRate: self.svts[act].enemy().tdAttackRate,
                    cardDefNpRate: rate(|o| o.defenseNpRate, |d| d.defenseNpRate),
                    npGainBuff: gain,
                    defenseNpGainBuff: self.buff_value_fixed(t, BuffAction::dropNpDamage, &a, Some(&d), Some(act)),
                });
            }

            let skip = self.should_skip_damage(act, t, card);
            let pierce_def = self.has_buff(act, BuffAction::pierceDefence, by(BuffAction::none).1);
            let pierce_sub = self.has_buff(act, BuffAction::pierceSubdamage, by(BuffAction::none).1);
            let theirs = |b: &mut Battle, a: BuffAction| {
                b.get_buff_value(t, a, Ask { opponent: Some(act), card: Some(card), skipDamage: skip, ..Ask::default() })
            };
            p.cardResist = theirs(self, BuffAction::commandDef);
            let def_action = if ty == Some(damageNpPierce) || pierce_def { BuffAction::defencePierce } else { BuffAction::defence };
            p.defenseBuff = theirs(self, def_action);
            p.damageDefBuff = theirs(self, BuffAction::damageDef);
            if card.critical {
                p.criticalDamageDefBuff = theirs(self, BuffAction::criticalDamageDef);
            }
            if card.isTD {
                p.npDamageDefBuff = theirs(self, BuffAction::npdamageDef);
            }
            p.specialDefenseBuff = theirs(self, BuffAction::specialdefence);
            p.damageReceiveAdditionBuff =
                theirs(self, if pierce_sub { BuffAction::receiveDamagePierce } else { BuffAction::receiveDamage });
            p.damageReceiveAdditionBuff += theirs(self, BuffAction::specialReceiveDamage);
            let np_resist = theirs(self, BuffAction::commandNpDef);
            let star_resist = theirs(self, BuffAction::commandStarDef);
            let star_taken = theirs(self, BuffAction::criticalStarDamageTaken);
            if let (Some(n), Some(s)) = (&mut np, &mut stars) {
                n.cardResist = np_resist;
                s.cardResist = star_resist;
                s.enemyStarGenResist = star_taken;
            }

            let multi = self.multi_attack(act, card, t);
            let mut total = calculate_damage(&common, &p).unwrap_or(0);
            if self.scripted && self.options.tailoredExecution {
                total = self.delegate.damage_random(total);
            }
            let mut absorb = false;
            if !skip {
                absorb = self.has_buff(t, BuffAction::reactiveDamageGainHp, Ask::default());
                total = self.fixed_defence_damage(t, total);
            }
            let hp = self.svts[t].hp;
            if ty == Some(damageNpSafe) && hp > 0 && total >= hp {
                total = hp - 1;
            }

            // `_calc`
            let times = multi.filter(|n| *n > 0).unwrap_or(1);
            let hits: Vec<i64> = card.hits.iter().flat_map(|x| std::iter::repeat_n(*x, times as usize)).collect();
            let sum: i64 = hits.iter().sum();
            let mut left = total;
            let mut star_sum = 0;
            for (i, pct) in hits.iter().enumerate() {
                if !skip {
                    let d = if i + 1 < hits.len() {
                        if sum == 0 {
                            throw("the card's hits add up to 0");
                        }
                        total * pct / sum
                    } else {
                        left
                    };
                    left -= d;
                    let before = self.svts[t].hp;
                    if absorb {
                        self.heal(t, d);
                    } else {
                        self.svts[t].hp -= d;
                    }
                    if t != act {
                        self.proc_accumulation(t, before);
                    }
                }
                let from = self.svts[act].uniqueId;
                let s = &mut self.svts[t];
                s.actionHistory.push(Hit { from });
                let overkill = s.hp < 0 || (!card.isTD && s.reducedHp > s.hp);
                if let (Some(n), Some(s)) = (&np, &stars) {
                    let gain = ok(attack_np(&common, n, overkill));
                    self.svts[act].change_np(gain);
                    let n = ok(star(&common, s, overkill));
                    // Each hit drops whole stars; the app counts the average.
                    star_sum += if self.scripted { n } else { n / 1000 * 1000 + if self.chance(n % 1000) { 1000 } else { 0 } };
                }
                if self.svts[t].isPlayer {
                    let gain = defend_np(def.as_ref().unwrap(), overkill);
                    self.svts[t].change_np(gain);
                }
            }
            let s = &mut self.svts[t];
            s.reducedHp += total - left;
            s.attacked = true;

            s.lastHitBy = Some(act);
            s.lastHitByCard = Some(Box::new(card.clone()));
            s.lastHitByFunc = func;
            if self.should_skip_lethal(act, t, card) {
                self.set_hp(t, hp);
            }
            // The log line reads the maximum HP, which marks its buffs as used.
            self.max_hp(t);
            self.change_star(to_mod(star_sum));
            if h.shouldDamageRelease {
                for passive in [false, true] {
                    let b = &self.svts[t].buffs;
                    let l = if passive { &b.passive } else { &b.active };
                    let gone = |b: &Bid| self.buffs[*b].check_act() && self.buffs[*b].buff.script.DamageRelease == Some(1);
                    let keep: Vec<Bid> = l.iter().copied().filter(|b| !gone(b)).collect();
                    let b = &mut self.svts[t].buffs;
                    *if passive { &mut b.passive } else { &mut b.active } = keep;
                }
            }
            self.set_ok(t);
        }
        if h.shouldTrigger {
            self.attack_triggers(act, targets, card, true);
        }
    }

    /// The supereffective part of NP damage
    fn specific_attack_rate(&mut self, ty: Option<FuncType>, v: &DataVals, act: Sid, t: Sid) -> i64 {
        use FuncType::*;
        let (Some(target), Some(ty)) = (v.Target, ty) else { return 1000 };
        let correction = || some(v.Correction, "Correction");
        let hit = match ty {
            damageNpRare => {
                let who = if target == 1 { act } else { t };
                some(v.TargetRarityList.as_ref(), "TargetRarityList").contains(&self.rarity(who))
            }
            damageNpIndividualSum => {
                let who = if target == 1 { t } else { act };
                let want = some(v.TargetList.as_ref(), "TargetList");
                let mut n = self.buffs_with_traits(who, want, false, v.isIgnoreIndivUnreleaseable, false).len() as i64
                    + self.count_trait(who, want);
                if n <= 0 {
                    return 1000;
                }
                if let Some(max) = v.ParamAddMaxCount.filter(|m| *m > 0) {
                    n = n.min(max);
                }
                return some(v.Value2, "Value2") + n * correction();
            }
            damageNpIndividual => indiv::check_partial(Some(&self.get_traits(t, &[])), Some(&[target])),
            damageNpAndOrCheckIndividuality => self.and_or_check(t, v),
            damageNpStateIndividualFix => {
                indiv::check_partial(Some(&self.buff_traits(t, false, false, v.isIncludeIgnoreIndividuality)), Some(&[target]))
            }
            damageNpBattlePointPhase => {
                let phase = clamp(self.battle_point_phase(act, target), 0, self.battle_point_max_phase(act, target));
                let rate = v.x.DamageRateBattlePointPhase.iter().flatten().find(|p| p.0 == phase).map(|p| p.1);
                return rate.unwrap_or_else(|| some(v.Value2, "Value2") + correction() * phase);
            }
            _ => false,
        };
        if hit { correction() } else { 1000 }
    }
    fn and_or_check(&self, t: Sid, v: &DataVals) -> bool {
        let one = [v.AndCheckIndividualityList.clone().unwrap_or_default()];
        let any = v.AndOrCheckIndividualityList.as_deref().unwrap_or(&one);
        if any.iter().all(|l| l.is_empty()) {
            return true;
        }
        let traits = self.get_traits(t, &[]);
        any.iter().any(|l| !l.is_empty() && indiv::check_all(Some(&traits), Some(l)))
    }

    fn damage_rate_modifier(&self, card: &Card, t: Sid) -> i64 {
        let Some(d) = card.detail.filter(|_| !card.isTD && card.is_all()) else { return 1000 };
        let slide = d.positionDamageRatesSlideType.unwrap_or(SlideType::None);
        if slide == SlideType::None {
            return 1000;
        }
        let mut l = self.nonnull_side(self.svts[t].isPlayer);
        let mut rates = d.positionDamageRates.clone().unwrap_or_default();
        if slide == SlideType::Back {
            l.reverse();
            rates.reverse();
        }
        l.iter().position(|x| *x == t).and_then(|i| rates.get(i).copied()).unwrap_or(1000)
    }

    /// `overwriteFixedDefenceDamage`
    fn fixed_defence_damage(&mut self, t: Sid, total: i64) -> i64 {
        let b = self.valid_buffs(t).into_iter().find(|b| self.buffs[*b].buff.ty == BuffType::overwriteFixedDefenceDamage);
        let Some(b) = b else { return total };
        if self.buffs[b].vals.DefenceDamageHigher.is_some_and(|h| h > total) {
            return total;
        }
        let traits = self.get_traits(t, &[]);
        if !self.buff_active_no_roll(b, &traits, BuffCheck::default()) {
            return total;
        }
        let v = self.buff_value(b, t, None, false);
        self.set_used(b, t, true);
        v
    }

    fn not_pierced(&self, l: &[Vec<i64>], b: Bid) -> bool {
        let traits = self.buffs[b].traits();
        l.iter().any(|want| indiv::check_all(Some(&traits), Some(want)))
    }

    fn should_skip_damage(&mut self, act: Sid, t: Sid, card: &Card) -> bool {
        use BuffAction::*;
        let mine = || Ask { opponent: Some(t), card: Some(card), ..Ask::default() };
        let theirs = || Ask { opponent: Some(act), card: Some(card), ..Ask::default() };
        if self.has_buff(t, avoidanceIndividuality, theirs()) {
            return true;
        }
        if let Some(p) = self.get_buff(act, pierceSpecialInvincible, mine(), true) {
            let Some(l) = self.buffs[p].buff.script.NotPierceIndividuality.as_ref() else {
                let _ = self.has_buff(t, specialInvincible, theirs())
                    || self.has_buff(t, invincible, theirs())
                    || self.has_buff(t, avoidance, theirs());
                return false;
            };
            let special = self.get_buff(t, specialInvincible, theirs(), true);
            if special.is_some_and(|b| self.not_pierced(l, b)) {
                return true;
            }
            let inv = self.get_buff(t, invincible, theirs(), false);
            if let Some(b) = inv {
                if self.not_pierced(l, b) {
                    self.set_used(b, t, true);
                    return !self.has_buff(act, pierceInvincible, mine());
                }
                if special.is_none() {
                    self.set_used(b, t, true);
                }
            }
            if let Some(b) = self.get_buff(t, avoidance, theirs(), false) {
                if self.not_pierced(l, b) {
                    self.set_used(b, t, true);
                    return !self.has_buff(act, pierceInvincible, mine()) && !self.has_buff(act, breakAvoidance, mine());
                }
                if special.is_none() && inv.is_none() {
                    self.set_used(b, t, true);
                }
            }
            return false;
        }
        if self.has_buff(t, specialInvincible, theirs()) {
            if !self.has_buff(act, pierceInvincible, mine()) {
                self.has_buff(act, breakAvoidance, mine());
            }
            return true;
        }
        if self.has_buff(act, pierceInvincible, mine()) {
            if !self.has_buff(t, invincible, theirs()) {
                self.has_buff(t, avoidance, theirs());
            }
            return false;
        }
        if self.has_buff(t, invincible, theirs()) {
            self.has_buff(act, breakAvoidance, mine());
            return true;
        }
        let breaks = self.has_buff(act, breakAvoidance, mine());
        let avoids = self.has_buff(t, avoidance, theirs());
        !breaks && avoids
    }

    fn should_skip_lethal(&mut self, act: Sid, t: Sid, card: &Card) -> bool {
        use BuffAction::*;
        if self.svts[t].hp > 0 {
            return false;
        }
        let mine = || Ask { opponent: Some(t), card: Some(card), ..Ask::default() };
        let Some(b) = self.get_buff(t, avoidanceAttackDeathDamage, Ask { opponent: Some(act), card: Some(card), ..Ask::default() }, true) else {
            return false;
        };
        if let Some(p) = self.get_buff(act, pierceSpecialInvincible, mine(), true) {
            let l = self.buffs[p].buff.script.NotPierceIndividuality.as_ref();
            if !l.is_some_and(|l| self.not_pierced(l, b)) {
                return false;
            }
        }
        !self.has_buff(act, pierceInvincible, mine()) && !self.has_buff(act, breakAvoidance, mine())
    }
}
