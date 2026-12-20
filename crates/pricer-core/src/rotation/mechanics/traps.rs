//! Traps: "Traps cannot be triggered while you are in Stealth", so a
//! trap thrown in Stealth waits and goes off once Stealth ends, under
//! the settings then (no longer Ambushing), after the hit of the use
//! that ended it (an ambushing Viper Strike lands first). Out of Stealth
//! a trap goes off as it lands, the enemy standing on it.

use super::*;

#[derive(Debug, Default)]
pub(super) struct Traps {
    /// Traps thrown in Stealth, waiting for it to end (their steps).
    set: Vec<usize>,
}

impl Traps {
    /// None when no step that takes time throws a trap.
    pub(super) fn new(steps: &[Step], numbers: &[StepAnswer]) -> Option<Traps> {
        steps
            .iter()
            .zip(numbers)
            .any(|(s, a)| !s.free && a.variants.iter().any(|v| v.trap))
            .then(Traps::default)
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

    fn released(&mut self, play: &Play<'_>) -> Vec<usize> {
        if self.set.is_empty() || play.active().contains(&IN_STEALTH) {
            return Vec::new();
        }
        std::mem::take(&mut self.set)
    }

    fn notes(&self, _play: &Play<'_>, _cycles: usize, notes: &mut Vec<String>) {
        notes.push(
            "Traps are thrown without breaking Stealth and go off once it ends (the game's \"Traps cannot be triggered while you are in Stealth\"); out of Stealth they go off as they land, the enemy standing on them.".into(),
        );
    }
}
