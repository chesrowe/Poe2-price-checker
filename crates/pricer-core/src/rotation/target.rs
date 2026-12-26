//! One enemy: the ailments on it, its Impales, its life, and how they tick.

use std::collections::BTreeMap;

use super::*;

/// An ailment on the target.
#[derive(Debug, Clone)]
pub(super) struct Instance {
    pub(super) kind: String,
    /// How many (averages make fractions).
    pub(super) weight: f64,
    /// PoB's damage per second for one, as the strongest of `pob_stacks`
    /// overlapping ([`AilmentNumbers::each_dps`]).
    pub(super) each_dps: f64,
    /// One application's own, at the average roll
    /// ([`AilmentNumbers::single_dps`]; `each_dps` if PoB had none).
    pub(super) single_dps: f64,
    /// The overlap PoB's `each_dps` is for (0: none known, `each_dps` is
    /// one application's).
    pub(super) pob_stacks: f64,
    pub(super) duration: f64,
    pub(super) ends: f64,
    pub(super) necrotic: bool,
    /// The step that inflicted it.
    pub(super) source: usize,
    pub(super) reinflict: Option<Reinflict>,
    /// Spread by a gas cloud (one at a time on a target).
    pub(super) gas: bool,
    pub(super) withering: Withering,
}

/// How an ailment's damage goes by the Withered on its enemy.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Withering {
    /// [`AilmentNumbers::withered`], and [`WitheredNumbers::told`].
    pub(super) each: f64,
    pub(super) told: f64,
}

impl Withering {
    /// What the ailment's damage is multiplied by with `on` Withered.
    fn times(&self, on: f64) -> f64 {
        (1.0 + self.each * (on - self.told)).max(0.0)
    }
}

/// What one use's ailments came to on one enemy ([`Target::inflict`]).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Inflicted {
    /// The chance that at least one landed.
    pub(super) chance: f64,
    /// The Poisons it inflicted, on average, Necrotic ones too ("Inflicts
    /// Necrotic Poison": they are Poisons). One past the poison limit
    /// counts, as it is inflicted though it deals nothing; one that
    /// "Cannot inflict non-Necrotic Poison" refuses doesn't.
    pub(super) poisons: f64,
}

/// Impales on an enemy, by the step that inflicted them.
#[derive(Debug, Clone)]
pub(super) struct Impale {
    /// How many (averages make fractions).
    pub(super) weight: f64,
    pub(super) magnitude: f64,
    pub(super) spectral: bool,
    pub(super) source: usize,
}

/// The target: its ailments, and the limit on each kind.
#[derive(Default)]
pub(super) struct Target {
    pub(super) on: Vec<Instance>,
    /// Its Impales, the strongest first. They're taken as lasting until
    /// Extracted: the game's text gives Impale no duration of its own.
    pub(super) impales: Vec<Impale>,
    /// Its Festering Wounds, as (when they run out, how many: averages
    /// make fractions), the soonest to run out first.
    pub(super) wounds: Vec<(f64, f64)>,
    /// Its Withered, as (when they run out, how many), the soonest to run
    /// out first; the aura that adds to them, and when it next does.
    pub(super) withered: Vec<(f64, f64)>,
    pub(super) wither_aura: Option<WitherAura>,
    pub(super) wither_next: f64,
    /// When it joined the fight.
    pub(super) born: f64,
    pub(super) limits: BTreeMap<String, f64>,
    /// Damage dealt, by source step and by ailment name.
    pub(super) by_step: Vec<f64>,
    pub(super) by_kind: BTreeMap<String, f64>,
    /// Its life, when the rotation's enemies die ([`Rotation::kills`]);
    /// none: it never dies.
    pub(super) life: Option<f64>,
    /// The share of `life` it must still have for a hit on it to be an
    /// Opening Blow ([`Thresholds`]: by its rarity).
    pub(super) opens_at: f64,
    /// All the damage it has taken (hits and ailments), against `life`.
    pub(super) taken: f64,
    /// When it died (it takes nothing more from then on).
    pub(super) died: Option<f64>,
    /// It is the pack's tough one ([`Rotation::tough`]): its `life` is
    /// already the tougher one; this only marks whose death to time.
    pub(super) tough: bool,
    /// The step that killed it, when one is known: the hit that took the
    /// last of its life ([`Target::take_hit_by`]), or the ailment that
    /// dealt the most in the moment its ailments did ([`Target::pass`]).
    /// Viper's Bite's serpent grows with the enemies it has killed
    /// (added 2026-12-21, from the gem's Serpent text Ches showed).
    pub(super) killed_by: Option<usize>,
    /// Its Plague (Bursting Plague), and the share of each step's poisons'
    /// damage per second that builds it (0: a step without the support),
    /// up to `plague_cap` of its life.
    pub(super) plague: f64,
    pub(super) plague_share: Vec<f64>,
    pub(super) plague_cap: f64,
    /// What it had taken (by step, by ailment) when it became the main
    /// target, after the one before it died: only what it takes as the
    /// main target counts as the main target's ([`Play::mark`]).
    pub(super) main_base: Vec<f64>,
    pub(super) main_kinds_base: BTreeMap<String, f64>,
    /// Where it stands, in metres ([`crate::pack_layout`]).
    pub(super) at: Point,
    /// Parried until then, by the use that hit it ([`PARRIED`]).
    pub(super) parried: f64,
    /// Which enemy it is, over the whole play-out: a use's targets are
    /// kept by this while what it sets off (an Empowered burst) may kill
    /// some, moving the rest along the pack.
    pub(super) id: u64,
}

pub(super) fn kind_name(i: &Instance) -> String {
    if i.necrotic {
        format!("Necrotic {}", i.kind)
    } else {
        i.kind.clone()
    }
}

/// How far up its roll range the strongest of `n` overlapping ailments
/// is, with `limit` of them counted (PoB's ailmentRollAverage, as a share):
/// the middle unless more overlap than count.
pub(super) fn roll_up(n: f64, limit: f64) -> f64 {
    if n > limit && limit.is_finite() {
        (n - (limit - 1.0) / 2.0) / (n + 1.0)
    } else {
        0.5
    }
}

/// `i`'s damage per second as one of the `n` overlapping that `limit`
/// counts the strongest of ([`Target::rates`]); PoB's number is for its
/// `pob_stacks` overlapping under the limit `pob_limit` (the same, but
/// for a gas cloud's spread: the single strongest of the overlap).
pub(super) fn strongest_of(i: &Instance, n: f64, limit: f64, pob_limit: f64) -> f64 {
    let pob = roll_up(i.pob_stacks, pob_limit) - 0.5;
    if pob <= 1e-9 {
        // PoB's number is one application's (no overlap past the limit
        // when used over and over): nothing to move along.
        return i.each_dps;
    }
    let here = roll_up(n, limit) - 0.5;
    (i.single_dps + (i.each_dps - i.single_dps) * here / pob).max(0.0)
}

impl Target {
    /// Each instance's share of its weight that deals damage now: all of a
    /// Necrotic one; the strongest of the rest, up to the limit.
    pub(super) fn counted(&self) -> Vec<f64> {
        let mut share = vec![0.0; self.on.len()];
        let mut order: Vec<usize> = (0..self.on.len()).collect();
        order.sort_by(|&a, &b| self.on[b].each_dps.total_cmp(&self.on[a].each_dps));
        let mut used: BTreeMap<&str, f64> = BTreeMap::new();
        for i in order {
            let inst = &self.on[i];
            if inst.necrotic {
                share[i] = inst.weight;
                continue;
            }
            let limit = self
                .limits
                .get(&inst.kind)
                .copied()
                .unwrap_or(f64::INFINITY);
            let u = used.entry(inst.kind.as_str()).or_insert(0.0);
            let take = inst.weight.min((limit - *u).max(0.0));
            *u += take;
            share[i] = take;
        }
        share
    }

    /// Each instance's damage per second for one of it, now. One that
    /// always counts (Necrotic: turned, re-inflicted, spread) is one
    /// application at the average roll. One the limit picks from is the
    /// strongest of those overlapping, as PoB has it: PoB shifts the roll
    /// towards the top by how many overlap ("only top applications
    /// apply", CalcOffence's ailmentRollAverage: (n - (limit - 1) / 2) /
    /// (n + 1) of the way up past the limit, the middle at or under it).
    /// PoB's number is for the skill used over and over (`pob_stacks`
    /// overlapping); the overlap here is what the rotation plays out, so
    /// the number is moved along that same line from one application
    /// (the middle) to PoB's (its overlap). The damage is linear in the
    /// roll, so this is PoB's own rule at the rotation's overlap. Until the
    /// skill rotation audit (2026-12-18) every instance counted PoB's
    /// strongest-of-the-overlap number, Necrotic ones too, all of which
    /// count: about 1.5x too much for each of Ches's Necrotic poisons.
    ///
    /// The overlap is counted per step that inflicted them (since
    /// 2026-12-20): PoB's top-shifted roll is for one skill's own
    /// applications overlapping, and a weaker poison from another skill
    /// never becomes the strongest, so it can't push this one's roll up.
    /// Counting every poison of the kind let Cloud of Vipers' rare 373/s
    /// poison count as a second roll of Viper Strike's 11,445/s one on
    /// Ches's build (Atsak's Sight read +31% on packs, about +2% real).
    ///
    /// Festering Wounds make every Poison on the enemy deal more, those
    /// already there too: they are on the enemy, not on the hit.
    pub(super) fn rates(&self) -> Vec<f64> {
        let wounded = 1.0 + WOUND_POISON * self.wounds.iter().map(|w| w.1).sum::<f64>();
        let withers = self.withers();
        let mut overlap: BTreeMap<(&str, usize), f64> = BTreeMap::new();
        for i in self.on.iter().filter(|i| !i.necrotic) {
            *overlap.entry((i.kind.as_str(), i.source)).or_insert(0.0) += i.weight;
        }
        self.on
            .iter()
            .map(|i| {
                let more =
                    if i.kind == "Poison" { wounded } else { 1.0 } * i.withering.times(withers);
                if i.necrotic {
                    return i.single_dps * more;
                }
                let limit = self.limits.get(&i.kind).copied().unwrap_or(f64::INFINITY);
                let n = overlap
                    .get(&(i.kind.as_str(), i.source))
                    .copied()
                    .unwrap_or(0.0);
                strongest_of(i, n, limit, limit) * more
            })
            .collect()
    }

    /// Whether a hit on it now would be an Opening Blow: it has a life,
    /// and still that much of it.
    pub(super) fn opens(&self) -> bool {
        self.life
            .is_some_and(|l| l - self.taken >= self.opens_at * l)
    }

    /// The damage its poisons (regular and Necrotic) have still to deal
    /// from `now`, each as it counts now ([`Target::counted`],
    /// [`Target::rates`]) until it runs out: how heavily Poisoned it is.
    /// Viper's Bite lures its serpent on a "heavily Poisoned" target, and
    /// Ches found in game (2026-12-21) that a second Bite in a row brings
    /// it too while the target still is, though the first Bite left no
    /// regular poison to turn: so it is all the poison on it that counts,
    /// not only what a Bite turns.
    pub(super) fn poison_to_come(&self, now: f64) -> f64 {
        let share = self.counted();
        let rates = self.rates();
        self.on
            .iter()
            .zip(share)
            .zip(rates)
            .filter(|((i, _), _)| i.kind == "Poison")
            .map(|((i, s), r)| s * r * (i.ends - now).max(0.0))
            .sum()
    }

    /// How many Poisons are on it, as an average: every one, Necrotic or
    /// not, those past the limit too ("the more Poisons are on the target"
    /// asks what is on it, not what deals damage).
    pub(super) fn poisons(&self) -> f64 {
        self.on
            .iter()
            .filter(|i| i.kind == "Poison")
            .map(|i| i.weight)
            .sum()
    }

    pub(super) fn regular_poison(&self) -> f64 {
        self.on
            .iter()
            .filter(|i| i.kind == "Poison" && !i.necrotic)
            .map(|i| i.weight)
            .sum()
    }

    /// Whether the enemy counts as Poisoned now: more likely than not.
    /// Weights are averages (a 10% chance leaves a tenth of a poison), so
    /// each instance is taken as its chance of being there, and the enemy
    /// is Poisoned when at least one more likely than not is. Until the
    /// skill rotation audit (2026-12-18) any trace counted: one use of a
    /// 10% poison chance made every later use "on a Poisoned enemy". The
    /// same "more likely than not" flips [`Play::ailment_lately`].
    pub(super) fn poisoned(&mut self, now: f64) -> bool {
        self.expire(now);
        let none: f64 = self
            .on
            .iter()
            .filter(|i| i.kind == "Poison")
            .map(|i| 1.0 - i.weight.clamp(0.0, 1.0))
            .product();
        1.0 - none >= 0.5
    }

    /// Ailments that have run out by `now` go, some coming back as
    /// Necrotic (from when each ran out).
    pub(super) fn expire(&mut self, now: f64) {
        self.wounds.retain(|w| w.0 > now + 1e-12);
        self.withered.retain(|w| w.0 > now + 1e-12);
        let mut back = Vec::new();
        self.on.retain(|i| {
            if i.ends > now + 1e-12 {
                return true;
            }
            if let (false, "Poison", Some(r)) = (i.necrotic, i.kind.as_str(), i.reinflict) {
                back.push(Instance {
                    weight: i.weight * r.chance,
                    duration: r.seconds,
                    ends: i.ends + r.seconds,
                    necrotic: true,
                    reinflict: None,
                    ..i.clone()
                });
            }
            false
        });
        let any = !back.is_empty();
        self.on.extend(back.into_iter().filter(|i| i.weight > 1e-9));
        if any {
            // One re-inflicted can itself have run out already.
            self.expire(now);
        }
    }

    /// Time passes from `now` to `until`: ailments deal damage, expire,
    /// and are re-inflicted.
    pub(super) fn pass(&mut self, mut now: f64, until: f64) {
        // A dead enemy deals itself no more damage; it's taken off the
        // pack when the play-out next looks (Play::resolve_deaths).
        if self.died.is_some() {
            return;
        }
        self.expire(now);
        while now < until {
            self.wither_by_aura(now);
            let next = self
                .on
                .iter()
                .map(|i| i.ends)
                // The rates change as a Festering Wound runs out.
                .chain(self.wounds.iter().map(|w| w.0))
                // And as Withered comes and goes.
                .chain(self.withered.iter().map(|w| w.0))
                .chain(self.wither_aura.iter().map(|_| self.wither_next))
                .filter(|&e| e > now && e < until)
                .fold(until, f64::min);
            let share = self.counted();
            let rates = self.rates();
            let mut dt = next - now;
            // An enemy that dies part way: its ailments deal damage only
            // until then. The rates hold over the slice (nothing runs out
            // in it), so the moment its life runs out is exact.
            let total: f64 = rates.iter().zip(&share).map(|(r, s)| r * s).sum();
            let mut dies = false;
            if let Some(life) = self.life
                && total > 0.0
                && self.taken + total * dt >= life
            {
                dt = ((life - self.taken) / total).clamp(0.0, dt);
                dies = true;
            }
            // The killer, when it dies in this slice: the ailment dealing
            // the most in it (every ailment on it took its life together;
            // the biggest share is the game's "killed by" as near as a
            // play-out of averages can say).
            let mut most: Option<(usize, f64)> = None;
            for ((inst, s), rate) in self.on.iter().zip(share).zip(rates) {
                let dealt = rate * s * dt;
                if dealt > 0.0 && most.is_none_or(|(_, m)| dealt > m) {
                    most = Some((inst.source, dealt));
                }
                if dealt > 0.0 {
                    self.by_step[inst.source] += dealt;
                    *self.by_kind.entry(kind_name(inst)).or_insert(0.0) += dealt;
                    self.taken += dealt;
                    // "Poisoned enemies gain Plague over time": each
                    // second, the supported skill's poison adds its share
                    // of its damage per second, as the damage it deals
                    // (Necrotic ones too: a poison the supported skill
                    // inflicted stays its poison when Viper's Bite turns
                    // it, and so do Lethal Venom's re-inflicted ones;
                    // assumed, not checked in game). Its damage counted
                    // here is after the enemy's resistance, as PoB's
                    // poison DPS is: the game's text says "Damage per
                    // Second", which the tooltip shows the same way.
                    if inst.kind == "Poison" {
                        let s = self.plague_share.get(inst.source).copied().unwrap_or(0.0);
                        self.plague += dealt * s;
                    }
                }
            }
            if let Some(life) = self.life {
                self.plague = self.plague.min(self.plague_cap * life);
            }
            if dies {
                self.died = Some(now + dt);
                self.killed_by = most.map(|(k, _)| k);
                return;
            }
            now = next;
            self.expire(now);
        }
    }

    /// A hit of `damage` lands on it now: it dies if its life runs out.
    /// The hit's step isn't known here (an Impale's extraction, Plague
    /// Burst, Whispers' share): no step is named as its killer.
    pub(super) fn take_hit(&mut self, damage: f64, now: f64) {
        self.take_hit_by(damage, now, None);
    }

    /// A hit of `damage` from step `by` lands on it now: it dies if its
    /// life runs out, `by` its killer.
    pub(super) fn take_hit_by(&mut self, damage: f64, now: f64, by: Option<usize>) {
        if self.died.is_some() || damage <= 0.0 {
            return;
        }
        self.taken += damage;
        if self.life.is_some_and(|l| self.taken >= l) {
            self.died = Some(now);
            self.killed_by = by;
        }
    }

    /// A use's ailments land on the target at `now`: the chance that at
    /// least one did (each ailment's average per use taken as its chance,
    /// so 1 for a use that surely lands one), and how many Poisons did.
    ///
    /// `added` is damage the hit had on top of PoB's number for it: the
    /// Impales it Extracted ("its Damage is added directly to the
    /// pre-mitigation Damage of the Attack Hit"). Poison is worked out from
    /// the hit's pre-mitigation Physical and Chaos damage, so it grows by
    /// the same share. Until 2026-12-24 only the hit itself was given the
    /// Impale's damage, which hid nearly all of what Impales are worth to a
    /// poison build: Ches saw in play that a full stack of them, then Viper
    /// Strike, destroys a boss, where the rotation called it a loss.
    pub(super) fn inflict(
        &mut self,
        numbers: &StepNumbers,
        added: f64,
        source: usize,
        now: f64,
    ) -> Inflicted {
        self.expire(now);
        let mut missed = 1.0;
        let mut poisons = 0.0;
        for a in &numbers.ailments {
            if a.per_use <= 0.0 || a.each_dps <= 0.0 || a.duration <= 0.0 {
                continue;
            }
            let necrotic = a.kind == "Poison" && a.necrotic == Some(true);
            let mut weight = a.per_use;
            if !necrotic {
                if let Some(limit) = a.limit {
                    self.limits.insert(a.kind.clone(), limit);
                }
                // Only while none is on the target: one use's first hit
                // lands it, the rest can't.
                if a.kind == "Poison" && numbers.one_regular_poison {
                    weight = weight.min(1.0) * (1.0 - self.regular_poison().min(1.0));
                }
            }
            missed *= 1.0 - weight.clamp(0.0, 1.0);
            if a.kind == "Poison" {
                poisons += weight;
            }
            let gas = necrotic && a.gas == Some(true);
            let duration = if gas {
                a.duration + a.cloud.filter(|c| c.is_finite() && *c > 0.0).unwrap_or(0.0)
            } else {
                a.duration
            };
            if gas && weight > 1e-9 {
                // One from gas clouds at a time. The game's text doesn't say
                // which of two: taken as the one with more damage left to
                // deal, as the strongest counts wherever the game allows
                // only one of a debuff. Until 2026-12-26 the newest always
                // won, which threw away Careful Planning's 50% on a first
                // Poison Trap as soon as a second went off.
                let single = a.single_dps.filter(|d| *d > 0.0).unwrap_or(a.each_dps);
                let left = |i: &Instance| i.weight * i.single_dps * (i.ends - now);
                // A hair's difference is the same cloud again: the new one.
                if self
                    .on
                    .iter()
                    .any(|i| i.gas && left(i) > weight * single * duration * (1.0 + 1e-9))
                {
                    continue;
                }
                self.on.retain(|i| !i.gas);
            }
            if weight > 1e-9 {
                // The added damage doesn't roll (it is stored), so it moves
                // both numbers by the same amount.
                let more = a.per_damage.unwrap_or(0.0).max(0.0) * added.max(0.0);
                self.on.push(Instance {
                    kind: a.kind.clone(),
                    weight,
                    each_dps: a.each_dps + more,
                    single_dps: a.single_dps.filter(|d| *d > 0.0).unwrap_or(a.each_dps) + more,
                    pob_stacks: a.stacks.unwrap_or(0.0),
                    duration,
                    ends: now + duration,
                    necrotic,
                    source,
                    // A gas poison isn't re-inflicted (Lethal Venom's 50%
                    // chance is for a Necrotic Poison ending: a gas one
                    // would only take a cloud's slot again).
                    reinflict: if gas { None } else { numbers.reinflict },
                    gas,
                    withering: Withering {
                        each: a.withered.unwrap_or(0.0),
                        told: numbers.withered.as_ref().map_or(0.0, |w| w.told),
                    },
                });
            }
        }
        Inflicted {
            chance: 1.0 - missed,
            poisons,
        }
    }

    /// How many Necrotic Poisons are on it, as an average: what
    /// Necrosectomy's "per Necrotic Poison on target" counts.
    pub(super) fn necrotic_poisons(&self) -> f64 {
        self.on
            .iter()
            .filter(|i| i.kind == "Poison" && i.necrotic)
            .map(|i| i.weight)
            .sum()
    }

    /// A use leaves its Impales, each stronger for the Necrotic Poisons on
    /// this enemy now and for the `extracted` Impales taken lately
    /// ([`PerCount`]); past the limit ([`IMPALE_LIMIT`], or the
    /// use's own when lines raise it) the weakest go.
    ///
    /// Counted as the Impale is inflicted, not as it is Extracted: an
    /// Impale stores its damage then, and Magnitude is what sets how much
    /// it stores. So Impales thrown before the first Necrotic Poison get
    /// nothing from the line. That is a reading of the game's text, not
    /// yet checked in the game (docs/manual-checks.md).
    pub(super) fn impale(&mut self, n: &ImpaleNumbers, extracted: f64, source: usize) {
        if n.per_use <= 1e-12 || n.magnitude <= 0.0 {
            return;
        }
        // Both are "increased": they add up.
        let stronger = n
            .necrotic
            .as_ref()
            .map_or(0.0, |l| l.of(self.necrotic_poisons()))
            + n.extracted.as_ref().map_or(0.0, |l| l.of(extracted));
        self.impales.push(Impale {
            weight: n.per_use,
            magnitude: n.magnitude + stronger,
            spectral: n.spectral,
            source,
        });
        self.impales
            .sort_by(|a, b| b.magnitude.total_cmp(&a.magnitude));
        // The newest use's limit stands for the user's: one build's
        // Impales, so every use has the same, the lines being global.
        let mut room = n.limit.unwrap_or(IMPALE_LIMIT).max(1.0);
        for i in &mut self.impales {
            i.weight = i.weight.min(room);
            room -= i.weight;
        }
        self.impales.retain(|i| i.weight > 1e-12);
    }

    /// `hits` attack hits Extract one Impale each, the strongest first
    /// ("Each extraction removes one, prioritizing stronger ones"): what
    /// came off, as Impales of the weight taken.
    pub(super) fn extract(&mut self, hits: f64) -> Vec<Impale> {
        let mut left = hits;
        let mut out = Vec::new();
        for i in &mut self.impales {
            if left <= 1e-12 {
                break;
            }
            let take = i.weight.min(left);
            left -= take;
            i.weight -= take;
            out.push(Impale {
                weight: take,
                ..i.clone()
            });
        }
        self.impales.retain(|i| i.weight > 1e-12);
        out
    }

    /// How many Withered are on it, as an average.
    pub(super) fn withers(&self) -> f64 {
        self.withered.iter().map(|w| w.1).sum()
    }

    /// `count` Withered land on it, each for `seconds`; past the limit
    /// ([`WITHERED_LIMIT`]) the ones soonest to run out make room.
    pub(super) fn wither(&mut self, count: f64, seconds: f64, now: f64) {
        if count <= 1e-12 {
            return;
        }
        self.expire(now);
        self.withered
            .push((now + seconds, count.min(WITHERED_LIMIT)));
        // The aura's last longer than a hit's, so the newest needn't run
        // out last.
        self.withered.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut over = self.withers() - WITHERED_LIMIT;
        for w in &mut self.withered {
            let gone = w.1.min(over.max(0.0));
            w.1 -= gone;
            over -= gone;
        }
        self.withered.retain(|w| w.1 > 1e-12);
    }

    /// The aura's Withered due by `now`.
    fn wither_by_aura(&mut self, now: f64) {
        let Some(aura) = self.wither_aura.clone() else {
            return;
        };
        while self.wither_next <= now + 1e-12 {
            let seconds = if aura.endless {
                f64::INFINITY
            } else {
                aura.seconds
            };
            self.wither(1.0, seconds, now);
            self.wither_next += aura.every;
        }
        // Full for good: nothing left to look out for, and one event fewer
        // in every stretch of a long play-out.
        if aura.endless
            && self.withers() >= WITHERED_LIMIT - 1e-9
            && self.withered.iter().all(|w| w.0.is_infinite())
        {
            self.wither_aura = None;
        }
    }

    /// `count` Festering Wounds land on it; past the limit
    /// ([`WOUND_LIMIT`]) the ones soonest to run out make room.
    pub(super) fn wound(&mut self, count: f64, now: f64) {
        if count <= 1e-12 {
            return;
        }
        self.expire(now);
        // Every wound lasts as long, so the newest runs out last and the
        // list stays in order.
        self.wounds
            .push((now + WOUND_SECONDS, count.min(WOUND_LIMIT)));
        let mut over = self.wounds.iter().map(|w| w.1).sum::<f64>() - WOUND_LIMIT;
        for w in &mut self.wounds {
            let gone = w.1.min(over.max(0.0));
            w.1 -= gone;
            over -= gone;
        }
        self.wounds.retain(|w| w.1 > 1e-12);
    }

    /// The target's regular poisons become Necrotic, refreshed. Returns
    /// the damage those turned have still to deal (each at one
    /// application's rate, as a Necrotic one counts: [`Target::rates`],
    /// over its refreshed duration): the "total predicted damage" of the
    /// Necrotic Poison inflicted, which Viper's Bite's serpent asks for.
    pub(super) fn turn_necrotic(&mut self, now: f64) -> f64 {
        let mut predicted = 0.0;
        let withers = self.withers();
        for i in &mut self.on {
            if i.kind == "Poison" && !i.necrotic {
                i.necrotic = true;
                i.ends = now + i.duration;
                predicted += i.single_dps * i.withering.times(withers) * i.weight * i.duration;
            }
        }
        predicted
    }
}
