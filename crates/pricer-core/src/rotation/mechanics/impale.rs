//! Impale (PoE2's, through the app's `impale` patch: PoB-PoE2 has none):
//! hits that Impale leave stored damage on the enemy, and attack hits
//! that can't Impale Extract it. See [`ImpaleNumbers`].

use super::*;

/// Stateless: the Impales are on the enemies ([`Target`]).
#[derive(Debug)]
pub(super) struct Impale;

impl Mechanic for Impale {
    /// A use on `landing.targets`: it leaves its Impales
    /// on each, or, an attack hit that can't Impale, Extracts one from
    /// each (or [`StepNumbers::extracts`], when lines add more: "Hits that
    /// can inflict Impale cannot Extract it"). One hit a use: a dual
    /// wielding strike's second hand isn't counted. An Extracted Impale's
    /// stored damage is dealt to its enemy, and is counted to the step
    /// that Impaled (what the Impale is worth is that skill's), as hit
    /// damage: it is added to the Extracting hit. A Spectral one explodes
    /// for 60% of it on that enemy and every other one in reach of 1.5 m;
    /// on a Poisoned enemy every Extraction erupts for 20% the same way.
    /// The stored damage is "unscalable" and counted as it is:
    /// the enemy's armour and resistances aren't taken off.
    fn landed(&mut self, play: &mut Play<'_>, u: &Use<'_>, landing: &Landing) {
        let (n, now) = (u.numbers, u.now);
        if let Some(imp) = &n.impales {
            for &k in &landing.targets {
                play.enemies[k].impale(imp, u.step);
            }
            return;
        }
        if !n.attack_hit {
            return;
        }
        for &k in &landing.targets {
            let poisoned = play.enemies[k].poisoned(now);
            let around = play.enemies[k].at;
            for got in play.enemies[k].extract(n.extracts.unwrap_or(1.0)) {
                let own = got.magnitude * got.weight;
                let mut splash = 0.0;
                if got.spectral {
                    splash += SPECTRAL_EXPLOSION * own;
                }
                if poisoned {
                    splash += POISON_ERUPTION * own;
                }
                // Those the splash reaches: every enemy within 1.5 m of
                // the one Extracted from (it too). On a stacked pack, the
                // whole pack, as before the grid.
                let splashed = if splash > 0.0 {
                    play.within(around, IMPALE_SPLASH_METRES)
                } else {
                    Vec::new()
                };
                // The main target takes its own Impale's damage when it is
                // the one Extracted from, and the splash when in reach.
                let main = if k == 0 { own } else { 0.0 }
                    + if splashed.contains(&0) { splash } else { 0.0 };
                play.hits[got.source] += main;
                play.pack_hits[got.source] += own + splash * splashed.len() as f64;
                // When the enemies die: the one Extracted from takes its
                // own, every one in reach the splash.
                play.enemies[k].take_hit(own, now);
                for j in splashed {
                    play.enemies[j].take_hit(splash, now);
                }
            }
        }
    }
}

/// A Spectral Impale's explosion and an Extraction's eruption on a
/// Poisoned enemy reach "all other targets within 1.5 metres".
const IMPALE_SPLASH_METRES: f64 = 1.5;
