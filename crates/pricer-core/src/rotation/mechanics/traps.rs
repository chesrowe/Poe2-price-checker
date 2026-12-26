//! Traps: "Traps cannot be triggered while you are in Stealth", so a
//! trap thrown in Stealth waits and goes off once Stealth ends, under
//! the settings then (no longer Ambushing), after the hit of the use
//! that ended it (an ambushing Viper Strike lands first). Out of Stealth
//! a trap goes off as it lands, the enemy standing on it.
//!
//! The traps set before the fight ([`Play::open`]) wait the same way: they
//! go off with the first use that isn't made in Stealth. So a rotation that
//! begins with Shroud and Ethereal Knives (which keeps Stealth) has them go
//! off after the Viper Strike that breaks it, as Ches plays it.
//!
//! In the order they were placed: "If multiple Traps would Trigger at the
//! same time (such as when you break Stealth), they Trigger in the order in
//! which they were placed with a short delay between each" (the game's Trap
//! text). The delay isn't counted, its length isn't given. The first three
//! are told their place ([`TRAP_ORDER`]) for the passives that ask it.

use super::*;

#[derive(Debug, Default)]
pub(super) struct Traps {
    /// Traps waiting for Stealth to end (their steps), the first thrown
    /// first.
    set: Vec<usize>,
    /// The rotation enters Stealth somewhere, so its player has it to set
    /// traps from before the fight. Without it they still wait for the boss
    /// to wake, but no Stealth is broken and no place in the order counts.
    stealthy: bool,
}

impl Traps {
    /// None when no step throws a trap (one of the fight's, or one set
    /// before it).
    pub(super) fn new(steps: &[Step], numbers: &[StepAnswer]) -> Option<Traps> {
        numbers
            .iter()
            .any(|a| a.variants.iter().any(|v| v.trap))
            .then(|| Traps {
                set: Vec::new(),
                stealthy: steps
                    .iter()
                    .any(|s| s.effects.iter().any(|e| e.setting == IN_STEALTH)),
            })
    }
}

impl Mechanic for Traps {
    fn holds(&mut self, play: &Play<'_>, step: usize, n: &StepNumbers) -> bool {
        let held = n.trap && !play.steps[step].free && play.active().contains(&IN_STEALTH);
        if held {
            self.set.push(step);
        }
        held
    }

    fn lying(&mut self, traps: &[usize]) {
        self.set.extend(traps);
    }

    fn released(&mut self, play: &Play<'_>) -> Vec<(usize, Option<usize>)> {
        if self.set.is_empty() || play.active().contains(&IN_STEALTH) {
            return Vec::new();
        }
        std::mem::take(&mut self.set)
            .into_iter()
            .enumerate()
            .map(|(k, step)| (step, self.stealthy.then_some(k + 1)))
            .collect()
    }

    fn notes(&self, _play: &Play<'_>, _cycles: usize, notes: &mut Vec<String>) {
        notes.push(
            "Traps are thrown without breaking Stealth and go off once it ends (the game's \"Traps cannot be triggered while you are in Stealth\"); out of Stealth they go off as they land, the enemy standing on them.".into(),
        );
    }
}
