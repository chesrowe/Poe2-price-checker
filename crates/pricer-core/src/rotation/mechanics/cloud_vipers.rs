//! Skills that act in a gas cloud while it lasts
//! ([`TriggerKind::InCloud`]: Cloud of Vipers' vipers bite in Pestilent
//! Volley's cloud).

use super::*;

#[derive(Debug)]
pub(super) struct CloudVipers;

impl CloudVipers {
    pub(super) fn wanted(triggered: &[Triggered]) -> bool {
        triggered
            .iter()
            .any(|t| matches!(t.kind, TriggerKind::InCloud { .. }))
    }
}

impl Mechanic for CloudVipers {
    /// A use on a Poisoned target leaves a cloud: one bite every use time
    /// while the cloud lasts, the first as it forms. Scheduled
    /// ([`Play::later`]), not all used now: until the skill rotation audit
    /// (2026-12-18) the cloud's 16 bites all landed the moment the Volley
    /// did, so their poisons overlapped and ran out together, and the
    /// poison limit counted one of them for its duration instead of one
    /// after another for the cloud's 8 s.
    fn triggers(&mut self, play: &mut Play<'_>, u: &Use<'_>) -> Vec<Fire> {
        let skill = play.steps[u.step].skill.clone();
        for t in play.triggered.iter() {
            let TriggerKind::InCloud { seconds } = t.kind else {
                continue;
            };
            let every = play.numbers[t.step]
                .variants
                .first()
                .and_then(|v| v.use_time)
                .filter(|u| u.is_finite() && *u > 0.0);
            if let (true, true, Some(every)) = (t.by.contains(&skill), u.poisoned, every) {
                let times = (seconds / every).round() as u32;
                for b in 0..times {
                    play.later.push((play.now + b as f64 * every, t.step));
                }
            }
        }
        Vec::new()
    }
}
