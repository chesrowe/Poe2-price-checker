//! Storms left behind: Batwing Brume (the skill Belmund's Bane grants, Ches
//! 2026-12-26) sets loose a storm of bats that hits every 0.33 s for 12 s
//! while its player uses other skills.
//!
//! Each of its hits lands as a use of the step of its own that takes no
//! time: it hits, poisons, Withers and, as an attack hit that "cannot
//! Impale", Extracts an Impale. The core lands what a mechanic held back
//! after a use ([`Mechanic::released`], made for traps), so the hits that
//! came due while a use took its time land together with the next use, up
//! to a use's length late. Those due during a fight's very last use never
//! land, which leaves the storm's damage a little short, never over.
//!
//! Assumed: the enemy stays in it (a boss does; its area is 2.2 m), and it
//! stands where the main target is as each hit lands.

use super::*;

#[derive(Debug, Default)]
pub(super) struct Storm {
    /// Those standing, the oldest first.
    up: Vec<Standing>,
}

#[derive(Debug, Clone, Copy)]
struct Standing {
    step: usize,
    next: f64,
    ends: f64,
    every: f64,
}

impl Storm {
    /// None when no step leaves one.
    pub(super) fn new(numbers: &[StepAnswer]) -> Option<Self> {
        numbers
            .iter()
            .flat_map(|a| &a.variants)
            .any(|n| n.storm.is_some())
            .then(Storm::default)
    }
}

impl Mechanic for Storm {
    /// The use itself hits nothing: it leaves the storm, once its player
    /// has arrived.
    fn holds(&mut self, play: &Play<'_>, step: usize, n: &StepNumbers) -> bool {
        let Some(s) = n.storm.as_ref().filter(|s| s.every > 0.0) else {
            return false;
        };
        let longer = if play.active().contains(&IN_STEALTH) {
            1.0 + s.from_stealth
        } else {
            1.0
        };
        let from = play.now + use_time(n, &play.steps[step]);
        self.up.push(Standing {
            step,
            next: from + s.every,
            ends: from + s.seconds * longer,
            every: s.every,
        });
        // One too many ends the oldest as the new one appears. Ended, not
        // taken away: what it hit until then may not have landed yet.
        let limit = s.limit.max(1.0) as usize;
        let mut standing: Vec<&mut Standing> = self
            .up
            .iter_mut()
            .filter(|u| u.step == step && u.ends > from)
            .collect();
        let over = standing.len().saturating_sub(limit);
        for old in standing.iter_mut().take(over) {
            old.ends = from;
        }
        true
    }

    fn released(&mut self, play: &Play<'_>) -> Vec<(usize, Option<usize>)> {
        let mut due = Vec::new();
        for u in &mut self.up {
            while u.next <= play.now.min(u.ends) + 1e-9 {
                due.push((u.step, None));
                u.next += u.every;
            }
        }
        self.up.retain(|u| u.next <= u.ends + 1e-9);
        due
    }
}
