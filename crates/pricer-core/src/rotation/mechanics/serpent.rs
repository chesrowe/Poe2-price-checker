//! Viper's Bite's serpent ([`TriggerKind::Serpent`]): a Bite that turns
//! enough poison Necrotic lures a serpent, which hits twice, every enemy
//! within its bite (1.8 m around the bitten one) taking its hit and a
//! Necrotic Poison. Its area grows with the enemies it has killed.

use super::*;

/// "Serpent gains 5% more Area of Effect for each enemy it has killed in
/// this area, up to 50%" (the gem's Serpent part, from Ches's in-game
/// tooltip, 2026-12-21; PoB-PoE2 doesn't read it).
const MORE_AREA_PER_KILL: f64 = 0.05;
const MORE_AREA_MAX: f64 = 0.5;

#[derive(Debug)]
pub(super) struct Serpent {
    /// The serpent's own steps (one per skill that lures one).
    steps: Vec<usize>,
    /// The enemies the serpent has killed so far "in this area": the
    /// whole play-out, which stands for one map (packs after packs, as
    /// [`Rotation::kills`] plays them), so the growth carries from pack
    /// to pack as it does in game until the map ends.
    kills: u32,
}

impl Serpent {
    /// The mechanic, when the rotation has a serpent.
    pub(super) fn new(triggered: &[Triggered]) -> Option<Serpent> {
        let steps: Vec<usize> = triggered
            .iter()
            .filter(|t| matches!(t.kind, TriggerKind::Serpent { .. }))
            .map(|t| t.step)
            .collect();
        (!steps.is_empty()).then_some(Serpent { steps, kills: 0 })
    }

    /// The serpent's more Area of Effect now, from its kills.
    fn grown(&self) -> f64 {
        (MORE_AREA_PER_KILL * f64::from(self.kills)).min(MORE_AREA_MAX)
    }
}

impl Mechanic for Serpent {
    /// A Viper's Bite on a heavily Poisoned target: "Targets that are
    /// heavily Poisoned are highlighted, and stabbing one of these targets
    /// will lure a massive serpent" (the gem's text; its tooltip: "Predicted
    /// Poison damage to lure serpent: 10% Ailment Threshold"). What counts
    /// is all the poison still to come on the target once the Bite has
    /// turned it ([`Use::heavy`]), Necrotic poisons too: Ches found in game
    /// (2026-12-21) that a second Bite in a row lures the serpent while the
    /// target is still heavily Poisoned. Until then only the poison a Bite
    /// turned counted, so a Bite right after a Bite (nothing regular left
    /// to turn) never lured it. A target with no poison at all lures none,
    /// whatever the threshold. The weights are averages, so a poison that
    /// is there half the time counts half.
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
            // and in game Ches's serpent comes on every Bite (2026-12-20;
            // again 2026-12-21: his Viper Strike always leaves the target
            // heavily poisoned, after an ambush too).
            let threshold = if threshold {
                u.numbers.serpent_threshold.unwrap_or(0.0).max(0.0)
            } else {
                0.0
            };
            if t.by.contains(&step.skill) && step.necrotic && u.heavy > 1e-9 && u.heavy >= threshold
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

    /// An enemy the serpent killed (its hit took the last of the enemy's
    /// life, or its Necrotic Poison dealt the most as the enemy's
    /// ailments did: a kill by a skill's poison is the skill's kill)
    /// grows its area. Assumed, not checked in game: that kills by its
    /// poison count, not only by its two hits.
    fn died(&mut self, _play: &mut Play<'_>, dead: &Target, _now: f64) {
        if dead.killed_by.is_some_and(|k| self.steps.contains(&k)) {
            self.kills = self.kills.saturating_add(1);
        }
    }

    /// The serpent's bite, 5% more area for each of its kills, up to 50%
    /// (a radius of 1.8 m becomes 2.2 m at the most).
    fn more_area(&self, step: usize) -> f64 {
        if self.steps.contains(&step) {
            self.grown()
        } else {
            0.0
        }
    }

    fn notes(&self, play: &Play<'_>, _cycles: usize, notes: &mut Vec<String>) {
        if self.kills > 0 && play.grid {
            notes.push(format!(
                "Viper's Bite's serpent killed {} enemies: its bite reached {:.0}% more area by the end \
                 (5% more for each, up to 50%).",
                self.kills,
                self.grown() * 100.0
            ));
        }
    }
}
