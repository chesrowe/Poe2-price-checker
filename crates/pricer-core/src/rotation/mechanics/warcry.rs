//! Attacks Empowered by a warcry ([`TriggerKind::AfterWarcry`]): after
//! Intimidate, the next melee attacks each trigger a Shockwave on hit.

use super::*;

#[derive(Debug)]
pub(super) struct Warcry {
    /// The Empowered attacks left, for each triggered step (by its place
    /// in the list).
    left: Vec<u32>,
}

impl Warcry {
    /// None when no warcry's shockwave is triggered.
    pub(super) fn new(triggered: &[Triggered]) -> Option<Warcry> {
        triggered
            .iter()
            .any(|t| matches!(t.kind, TriggerKind::AfterWarcry { .. }))
            .then(|| Warcry {
                left: vec![0; triggered.len()],
            })
    }
}

impl Mechanic for Warcry {
    fn triggers(&mut self, play: &mut Play<'_>, u: &Use<'_>) -> Vec<Fire> {
        let step = &play.steps[u.step];
        let mut fire = Vec::new();
        for (k, t) in play.triggered.iter().enumerate() {
            let TriggerKind::AfterWarcry { attacks } = t.kind else {
                continue;
            };
            if t.by.contains(&step.skill) {
                self.left[k] = attacks;
            } else if u.numbers.melee && !step.free && self.left[k] > 0 {
                self.left[k] -= 1;
                fire.push(Fire {
                    order: k,
                    step: t.step,
                    times: 1,
                });
            }
        }
        fire
    }
}
