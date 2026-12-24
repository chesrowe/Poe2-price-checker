//! Herald of Plague: "While active, killing a Poisoned enemy spreads its
//! Poison to other nearby enemies" (1.5 m at base: the gem's
//! `herald_of_agony_poison_spread_on_kill_radius_base_magnitude_to_grant`
//! 15, PoB's `PoisonProlifRange`, which PoB itself never uses). Only on a
//! rotation whose enemies die.
//!
//! Since patch 1.0.1 (2026-12-23) each poison goes to a set number of
//! them: "Each Poison affecting enemies you kill is Spread to 5 enemies
//! within 1.8 metres" (3 at gem level 1, 5 from 17; PoB's data from 0.28,
//! `skill_spreads_each_poison_X_times_across_available_targets_when_spreading_poisons`).
//! Which ones isn't said: here the nearest, as a pack left standing is
//! mostly within reach anyway. A PoB from before 1.0.1 has no number, and
//! then they all get it, as this did until then.
//!
//! Taken as read, not yet checked in the game (2026-12-20): every poison
//! on the enemy as it dies spreads, each as it is (a Necrotic one stays
//! Necrotic, a regular one regular) for the time it had left, counted to
//! the skill that inflicted it; the reach isn't grown by the build's area
//! modifiers. The gem's "chance to also Hinder them" isn't counted (it
//! slows, it deals nothing).

use super::*;

#[derive(Debug)]
pub(super) struct Herald {
    /// How far the poison spreads, in metres.
    radius: f64,
    /// How many enemies each poison goes to (1.0.1). None: all in reach.
    most: Option<usize>,
}

impl Herald {
    /// None without the Herald (no step's facts have its reach).
    pub(super) fn new(numbers: &[StepAnswer]) -> Option<Herald> {
        numbers
            .iter()
            .flat_map(|a| &a.variants)
            .find_map(|v| Some((v.poison_spread_on_kill?, v.poison_spread_targets)))
            .filter(|(radius, _)| radius.is_finite() && *radius > 0.0)
            .map(|(radius, most)| Herald {
                radius,
                most: most.filter(|m| *m >= 1.0).map(|m| m as usize),
            })
    }
}

impl Mechanic for Herald {
    fn died(&mut self, play: &mut Play<'_>, dead: &Target, now: f64) {
        let at = dead.died.unwrap_or(now);
        let poisons: Vec<Instance> = dead
            .on
            .iter()
            .filter(|i| i.kind == "Poison" && i.ends > at + 1e-12 && i.weight > 1e-9)
            .cloned()
            .collect();
        if poisons.is_empty() {
            return;
        }
        // Those it reaches: on a layout, the enemies within its radius of
        // the one that died; on a stacked pack, all of them (they stand
        // on the same spot).
        let reached = play.within(
            dead.at,
            if play.grid {
                self.radius
            } else {
                f64::INFINITY
            },
        );
        let limit = dead.limits.get("Poison").copied();
        // (`within` lists the nearest first.)
        for k in reached.into_iter().take(self.most.unwrap_or(usize::MAX)) {
            let e = &mut play.enemies[k];
            e.expire(now);
            if let Some(l) = limit {
                e.limits.entry("Poison".into()).or_insert(l);
            }
            e.on.extend(poisons.iter().cloned());
        }
    }
}
