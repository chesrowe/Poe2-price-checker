//! Impale (PoE2's, through the app's `impale` patch: PoB-PoE2 has none):
//! hits that Impale leave stored damage on the enemy, and attack hits
//! that can't Impale Extract it. See [`ImpaleNumbers`].

use super::*;

/// Stateless: the Impales are on the enemies ([`Target`]).
#[derive(Debug)]
pub(super) struct Impale;

impl Mechanic for Impale {
    /// A use on the first `landing.reach` enemies: it leaves its Impales
    /// on each, or, an attack hit that can't Impale, Extracts one from
    /// each (or [`StepNumbers::extracts`], when lines add more: "Hits that
    /// can inflict Impale cannot Extract it"). One hit a use: a dual
    /// wielding strike's second hand isn't counted. An Extracted Impale's
    /// stored damage is dealt to its enemy, and is counted to the step
    /// that Impaled (what the Impale is worth is that skill's), as hit
    /// damage: it is added to the Extracting hit. A Spectral one explodes
    /// for 60% of it on that enemy and every other one in reach of 1.5 m;
    /// on a Poisoned enemy every Extraction erupts for 20% the same way.
    /// The pack is taken as standing within those 1.5 m, as for the
    /// serpent. The stored damage is "unscalable" and counted as it is:
    /// the enemy's armour and resistances aren't taken off.
    fn landed(&mut self, play: &mut Play<'_>, u: &Use<'_>, landing: &Landing) {
        let (n, now, reach) = (u.numbers, u.now, landing.reach);
        if let Some(imp) = &n.impales {
            for e in &mut play.enemies[..reach] {
                e.impale(imp, u.step);
            }
            return;
        }
        if !n.attack_hit {
            return;
        }
        let pack = play.enemies.len();
        for k in 0..reach {
            let poisoned = play.enemies[k].poisoned(now);
            for got in play.enemies[k].extract(n.extracts.unwrap_or(1.0)) {
                let own = got.magnitude * got.weight;
                let mut splash = 0.0;
                if got.spectral {
                    splash += SPECTRAL_EXPLOSION * own;
                }
                if poisoned {
                    splash += POISON_ERUPTION * own;
                }
                // The main target takes its own Impale's damage when it is
                // the one Extracted from, and every splash.
                let main = if k == 0 { own } else { 0.0 } + splash;
                play.hits[got.source] += main;
                play.pack_hits[got.source] += own + splash * pack as f64;
                // When the enemies die: the one Extracted from takes its
                // own, every one the splash.
                play.enemies[k].take_hit(own, now);
                if splash > 0.0 {
                    for e in &mut play.enemies {
                        e.take_hit(splash, now);
                    }
                }
            }
        }
    }
}
