//! Withered, building up on each enemy as the fight goes on.
//!
//! The game: "Withered: 5% increased Damage over Time taken" a stack, 10
//! at most on an enemy. Withering Presence puts one on every enemy in your
//! Presence every second or two; the Shadow's Blighted Blade ("50% chance
//! to Wither on Hit for 4 seconds with Ambushing Dagger Skills") and
//! Instilled Venom ("10% chance to Wither on Hit for 4 seconds per Necrotic
//! Poison on targets") put them on with hits.
//!
//! PoB works each skill out with one steady number of stacks (the app's
//! `withered` patch: as many as the aura keeps up, all 10 with Cospri's
//! Will). A steady number is wrong both ways in a short fight: the aura
//! takes 15 s to reach 10, longer than a boss of Ches's lives, and stacks
//! from hits, which get there sooner, had nothing left to add. So the play
//! out keeps each enemy's own stacks ([`Target::withered`]) and moves the
//! damage over time PoB gave from its number to the enemy's
//! ([`Withering::times`]). Asking PoB again for every number, as is done
//! for the Poisons on the enemy, would be up to ten more calculations a
//! step; Withered only adds to one sum ("increased Damage over Time
//! taken"), so the driver says what a stack is worth instead.
//!
//! Guesses, none checked in the game (docs/manual-checks.md): the aura
//! doesn't Wither a boss before it can be hurt, a new enemy waits half the
//! aura's time for its first stack on average, and a stack past the tenth
//! replaces the one soonest to run out.
//! A number typed in the Configuration stands: the driver then sends
//! nothing here.

use super::*;

#[derive(Debug, Default)]
pub(super) struct Withered {
    /// Withering Presence's, when the build has it.
    aura: Option<WitherAura>,
    /// The most stacks the main target had.
    most: f64,
}

impl Withered {
    /// None when nothing in the build Withers.
    pub(super) fn new(numbers: &[StepAnswer]) -> Option<Self> {
        let mut all = numbers
            .iter()
            .flat_map(|a| &a.variants)
            .filter_map(|n| n.withered.as_ref())
            .peekable();
        all.peek()?;
        Some(Withered {
            // The build's, so the same on every step that has it.
            aura: all.find_map(|w| w.aura.clone()).filter(|a| a.every > 0.0),
            most: 0.0,
        })
    }
}

impl Mechanic for Withered {
    /// A fresh enemy has no Withered yet, and is in your Presence at once.
    fn fresh(&self, target: &mut Target) {
        target.wither_aura = self.aura.clone();
        // It joins at any moment between two of the aura's, so waits half
        // the time on average.
        target.wither_next = target.born + self.aura.as_ref().map_or(0.0, |a| a.every / 2.0);
    }

    /// The hit Withers before its own Poison lands: a hit's Poison can't
    /// raise the chance of the hit that inflicts it. (Which of the hit's
    /// Poison and Withered comes first makes no difference to the damage,
    /// as that goes by what is on the enemy while it ticks.)
    fn adds(&mut self, play: &mut Play<'_>, u: &Use<'_>, targets: &[usize]) -> Vec<f64> {
        if let Some(w) = u.numbers.withered.as_ref().filter(|w| w.hits > 0.0) {
            for &k in targets {
                let e = &mut play.enemies[k];
                let chance = (w.chance + w.chance_per_necrotic * e.necrotic_poisons()).min(1.0);
                let lasts = if w.endless { f64::INFINITY } else { w.seconds };
                e.wither(w.hits * chance, lasts, u.now);
            }
            // Looked at now as well as in `passed`: by then the oldest may
            // have run out.
            self.most = self.most.max(play.enemies[0].withers());
        }
        Vec::new()
    }

    fn passed(&mut self, play: &mut Play<'_>, _until: f64) {
        if let Some(e) = play.enemies.first() {
            self.most = self.most.max(e.withers());
        }
    }

    fn notes(&self, _play: &Play<'_>, _cycles: usize, notes: &mut Vec<String>) {
        if self.most >= 0.5 {
            notes.push(format!(
                "Withered builds up during the fight: up to {:.0} on the enemy",
                self.most
            ));
        }
    }
}
