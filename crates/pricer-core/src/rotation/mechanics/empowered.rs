//! Empowered attacks ([`TriggerKind::AfterAmbush`]): an Ambushing use of
//! Viper Strike Empowers the next few melee attacks to trigger Virulent
//! Burst on hit.

use super::*;

#[derive(Debug)]
pub(super) struct Empowered {
    /// For each of the rotation's triggered steps (by its place in the
    /// list), the Empowered attacks left: only those of kind
    /// [`TriggerKind::AfterAmbush`] ever have any.
    left: Vec<u32>,
}

impl Empowered {
    /// None when nothing is triggered after an Ambush.
    pub(super) fn new(triggered: &[Triggered]) -> Option<Empowered> {
        triggered
            .iter()
            .any(|t| matches!(t.kind, TriggerKind::AfterAmbush { .. }))
            .then(|| Empowered {
                left: vec![0; triggered.len()],
            })
    }

    /// A melee use spends one Empowered attack of each Ambush trigger
    /// that has some left, its burst used now.
    fn spend(&mut self, triggered: &[Triggered]) -> Vec<Fire> {
        let mut fire = Vec::new();
        for (k, t) in triggered.iter().enumerate() {
            if matches!(t.kind, TriggerKind::AfterAmbush { .. }) && self.left[k] > 0 {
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

impl Mechanic for Empowered {
    /// A use that turns poison Necrotic and is Empowered ([`Use::early`]):
    /// its Virulent Burst lands with its hit, before the turn, so the
    /// Bite turns the burst's regular poison with the rest. Played after
    /// the turn (until 2026-12-19), the burst's weak poison stayed on the
    /// target, Lethal Venom's one-regular-poison rule refused the next
    /// Viper Strike's, and the Bite after it turned too little to lure
    /// the serpent: 2 of 4 Bites in a Shroud cycle, where Ches sees every
    /// Bite after a Viper Strike bring it in game. Only for a turning use:
    /// a Viper Strike's own poison lands first, and its burst's (weaker)
    /// is the one refused, as before. The ambushing use itself isn't
    /// Empowered: it sets the count, in [`Mechanic::triggers`].
    fn hit(&mut self, play: &mut Play<'_>, u: &Use<'_>) -> Vec<Fire> {
        if !u.early || !u.numbers.melee {
            return Vec::new();
        }
        self.spend(play.triggered)
    }

    fn triggers(&mut self, play: &mut Play<'_>, u: &Use<'_>) -> Vec<Fire> {
        let skill = &play.steps[u.step].skill;
        let mut fire = Vec::new();
        for (k, t) in play.triggered.iter().enumerate() {
            let TriggerKind::AfterAmbush { attacks } = t.kind else {
                continue;
            };
            if !u.early && u.numbers.melee && !play.steps[u.step].free && self.left[k] > 0 {
                self.left[k] -= 1;
                fire.push(Fire {
                    order: k,
                    step: t.step,
                    times: 1,
                });
            }
            if t.by.contains(skill) && u.ambushing {
                // The ambushing skill's own count, from its gem's level
                // (PoB, through the `vipers` patch): 3, 4 from gem level
                // 10, 5 from 20. Until 2026-12-19 always 3, where Ches
                // saw 4 in game.
                self.left[k] = u
                    .numbers
                    .empowers
                    .filter(|e| e.is_finite() && *e >= 0.0)
                    .map(|e| e.round() as u32)
                    .unwrap_or(attacks);
            }
        }
        fire
    }
}
