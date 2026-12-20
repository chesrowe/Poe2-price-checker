//! Viper's Bite's serpent ([`TriggerKind::Serpent`]): a Bite that turns
//! enough poison Necrotic lures a serpent, which hits twice.

use super::*;

#[derive(Debug)]
pub(super) struct Serpent;

impl Serpent {
    pub(super) fn wanted(triggered: &[Triggered]) -> bool {
        triggered
            .iter()
            .any(|t| matches!(t.kind, TriggerKind::Serpent { .. }))
    }
}

impl Mechanic for Serpent {
    /// Only a use that turns poison: the gem's "Inflicting Necrotic
    /// Poison with total predicted damage of at least 10% of target's
    /// Ailment Threshold lures a serpent". Turning nothing (no regular
    /// poison on the target) lures none, whatever the threshold. The
    /// weights are averages, so a poison that is there half the time
    /// counts half: the serpent comes when what is expected to be turned
    /// reaches the threshold.
    fn triggers(&mut self, play: &mut Play<'_>, u: &Use<'_>) -> Vec<Fire> {
        let step = &play.steps[u.step];
        let mut fire = Vec::new();
        for (k, t) in play.triggered.iter().enumerate() {
            let TriggerKind::Serpent { hits, threshold } = t.kind else {
                continue;
            };
            // The threshold only when the rotation asks for it
            // (Rotation::serpent_threshold): PoB's is the configured
            // enemy's (a boss by default), far above a pack's monsters',
            // and in game Ches's serpent comes on every Bite (2026-12-20).
            let threshold = if threshold {
                u.numbers.serpent_threshold.unwrap_or(0.0).max(0.0)
            } else {
                0.0
            };
            if t.by.contains(&step.skill)
                && step.necrotic
                && u.turned > 1e-9
                && u.turned >= threshold
            {
                fire.push(Fire {
                    order: k,
                    step: t.step,
                    times: hits,
                });
            }
        }
        fire
    }
}
