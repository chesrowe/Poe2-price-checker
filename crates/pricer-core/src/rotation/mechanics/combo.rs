//! Combo: a skill supported by Culmination gains one each time you strike
//! with another melee attack, up to 10, and expends them all when it is
//! used, dealing more damage for each. PoB is told how many each use
//! expends ([`COMBO`]).
//!
//! The rules, from the gem's text and poe2db's Combo page (2026-12-24;
//! not checked in the game):
//! - "Supported Skills gain Combo when you successfully Strike targets with
//!   other Melee Attacks": the skill's own uses give it none. One a use is
//!   counted, however many enemies or hits it lands: the page doesn't say,
//!   and one is the cautious reading.
//! - Triggered attacks (Virulent Burst, a serpent) build none: they aren't
//!   strikes you make. Cautious again.
//! - "Skills lose all Combo if they do not gain any Combo for 6 seconds."
//! - "Combo can only be built while using the same weapon as the Combo
//!   Skill is bound to, and will be lost if you Swap Weapons."
//!
//! Every melee skill used has its count kept, not only one that has
//! Culmination now: the optimizer and the gem suggestions work a try out
//! under the settings the rotation is used with as it is, so a count kept
//! only for a skill that has the support would show it adding nothing
//! until it was bought. On a build with nothing that asks for Combo it
//! costs nothing (driver.lua's `heard`).

use super::*;

/// One skill's Combo.
#[derive(Debug, Default)]
struct Pool {
    count: u32,
    /// When it last gained one.
    gained: f64,
    /// The weapon set its skill is used with, where PoB says.
    set: Option<u32>,
    /// What its last use expended: what that use sets off of the same
    /// skill (Viper's Bite's serpent) comes with it.
    expended: u32,
}

#[derive(Debug)]
pub(super) struct Combo {
    /// Each melee skill the rotation uses, by its step key (steps of one
    /// skill share a count as they share a cooldown).
    pools: BTreeMap<String, Pool>,
}

fn weapon_set(n: &StepNumbers) -> Option<u32> {
    n.weapon_set
        .filter(|s| s.is_finite() && *s >= 1.0)
        .map(|s| s.round() as u32)
}

/// A melee attack you use yourself: it can have Combo, and builds others'.
fn strikes(step: &Step, n: &StepNumbers) -> bool {
    n.melee && !step.free
}

impl Combo {
    /// None when nothing here is a melee attack: every step then keeps
    /// the "none" it starts with ([`Step::settings_with`]).
    pub(super) fn new(steps: &[Step], numbers: &[StepAnswer]) -> Option<Combo> {
        let mut pools = BTreeMap::new();
        for (step, answer) in steps.iter().zip(numbers) {
            // Melee or not, and its weapon set, are the skill's, the same
            // whatever the settings: the first variant says.
            if let Some(n) = answer.variants.first().filter(|n| strikes(step, n)) {
                pools.entry(step_key(step)).or_insert_with(|| Pool {
                    set: weapon_set(n),
                    ..Pool::default()
                });
            }
        }
        (!pools.is_empty()).then_some(Combo { pools })
    }
}

impl Mechanic for Combo {
    fn settings(
        &mut self,
        play: &Play<'_>,
        step: usize,
        now: f64,
        _on: &[&str],
        settings: &mut Settings,
    ) {
        let s = &play.steps[step];
        // A number the step was given by hand stands.
        if s.settings.contains_key(COMBO) {
            return;
        }
        let own = play.numbers[step]
            .variants
            .first()
            .is_some_and(|n| n.own_combo);
        if own {
            // Not said at all, so that the Configuration's holds.
            settings.remove(COMBO);
            return;
        }
        let Some(pool) = self.pools.get_mut(&step_key(s)) else {
            return;
        };
        let count = if s.free {
            pool.expended
        } else {
            if now - pool.gained > COMBO_SECONDS {
                pool.count = 0;
            }
            pool.count
        };
        settings.insert(COMBO.into(), count.into());
    }

    fn used(&mut self, play: &mut Play<'_>, u: &Use<'_>) {
        let step = &play.steps[u.step];
        if step.free {
            return;
        }
        let set = weapon_set(u.numbers);
        let builds = strikes(step, u.numbers) && u.numbers.hit.unwrap_or(0.0) > 0.0;
        let own = step_key(step);
        for (key, pool) in &mut self.pools {
            if *key == own {
                pool.expended = std::mem::take(&mut pool.count);
                continue;
            }
            // Used with the other set's weapons (a trap thrown from set 2
            // too): this skill's Combo went with the swap.
            if let (Some(a), Some(b)) = (set, pool.set)
                && a != b
            {
                pool.count = 0;
                continue;
            }
            if builds {
                // Lost before this one, if the last was too long ago (the
                // skill may not have been used since, to notice).
                if u.now - pool.gained > COMBO_SECONDS {
                    pool.count = 0;
                }
                pool.count = (pool.count + 1).min(COMBO_MAX);
                pool.gained = u.now;
            }
        }
    }
}
