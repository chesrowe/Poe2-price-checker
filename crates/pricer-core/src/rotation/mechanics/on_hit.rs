//! Skills triggered by a hit whenever their cooldown is up
//! ([`TriggerKind::OnHit`]: Impaling Blade).

use super::*;

#[derive(Debug)]
pub(super) struct OnHit;

impl OnHit {
    pub(super) fn wanted(triggered: &[Triggered]) -> bool {
        triggered.iter().any(|t| t.kind == TriggerKind::OnHit)
    }
}

impl Mechanic for OnHit {
    fn triggers(&mut self, play: &mut Play<'_>, u: &Use<'_>) -> Vec<Fire> {
        let skill = &play.steps[u.step].skill;
        let hits = u.numbers.hit.unwrap_or(0.0) > 0.0;
        let mut fire = Vec::new();
        for (k, t) in play.triggered.iter().enumerate() {
            if t.kind == TriggerKind::OnHit
                && t.by.contains(skill)
                && hits
                && play.ready_at(t.step) <= play.now + 1e-12
            {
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
