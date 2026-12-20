//! Weapon swaps: a step whose skill PoB works out with the other weapon
//! set than the one in hand swaps the weapons first, which takes PoB's
//! weapon swap time (the enemies' ailments ticking on meanwhile).

use super::*;

#[derive(Debug, Default)]
pub(super) struct WeaponSwap {
    /// The weapon set in hand (None until the first step that says).
    in_hand: Option<u32>,
    /// Seconds spent swapping weapons, and the swap time seen.
    swapping: f64,
    swap_time: Option<f64>,
}

impl Mechanic for WeaponSwap {
    fn before_use(&mut self, play: &Play<'_>, step: usize) -> f64 {
        let Some(n) = play.numbers[step].variants.first() else {
            return 0.0;
        };
        let Some(set) = n
            .weapon_set
            .filter(|s| s.is_finite() && *s >= 1.0)
            .map(|s| s.round() as u32)
        else {
            return 0.0;
        };
        let mut t = 0.0;
        if self.in_hand.is_some_and(|w| w != set) {
            t = n
                .swap_time
                .filter(|t| t.is_finite() && *t >= 0.0)
                .unwrap_or(WEAPON_SWAP_SECONDS);
            self.swap_time = Some(t);
            self.swapping += t;
        }
        self.in_hand = Some(set);
        t
    }

    /// Swapping weapons is counted in each cycle's time: said, as nothing
    /// else on the result shows it.
    fn notes(&self, _play: &Play<'_>, cycles: usize, notes: &mut Vec<String>) {
        if let Some(t) = self.swap_time.filter(|_| self.swapping > 1e-9) {
            notes.push(format!(
                "Swapping weapons ({t:.2} s each time, Path of Building's weapon swap speed) takes {:.2} s of each cycle.",
                self.swapping / cycles as f64
            ));
        }
    }
}
