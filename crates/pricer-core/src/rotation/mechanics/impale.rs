//! Impale (PoE2's, through the app's `impale` patch: PoB-PoE2 has none):
//! hits that Impale leave stored damage on the enemy, and attack hits
//! that can't Impale Extract it. See [`ImpaleNumbers`].

use super::*;

/// The Impales themselves are on the enemies ([`Target`]); this keeps only
/// what your hits did.
#[derive(Debug, Default)]
pub(super) struct Impale {
    /// The hits of the last 8 seconds that may have Extracted an Impale:
    /// when, and the chance each did. For [`IMPALE_EXTRACTED`] (Weak
    /// Points). Any enemy's: the line asks what your hits did, not to whom.
    extracted: Vec<(f64, f64)>,
    /// The same hits, as how many Impales each took, off every enemy
    /// together: what Torturer's Thrill counts ("per Impale you have
    /// extracted in the past 8 seconds").
    taken: Vec<(f64, f64)>,
    /// Whether any step Impales: only then is PoB told how many are on the
    /// enemy ([`IMPALES_ON_ENEMY`]). Without one, a number typed in the
    /// Configuration stands.
    counts: bool,
}

impl Impale {
    pub(super) fn new(numbers: &[StepAnswer]) -> Self {
        Impale {
            counts: numbers
                .iter()
                .flat_map(|a| &a.variants)
                .any(|n| n.impales.is_some()),
            ..Impale::default()
        }
    }

    /// The Impales Extracted in the past 8 seconds.
    fn taken_lately(&self, now: f64) -> f64 {
        self.taken
            .iter()
            .filter(|(at, _)| now - at <= IMPALE_EXTRACTED_SECONDS)
            .map(|(_, n)| n)
            .sum()
    }
}

impl Mechanic for Impale {
    /// [`IMPALE_EXTRACTED`], when it is more likely than not. A hit is
    /// worked out before it lands, so the one that Extracts the first
    /// Impale isn't under it yet, as "have Extracted" says.
    fn conditions(&self, now: f64, on: &mut Vec<&'static str>) {
        if recently::likely(self.extracted.iter(), now, IMPALE_EXTRACTED_SECONDS) {
            on.push(IMPALE_EXTRACTED);
        }
    }

    /// How many Impales are on the main target ([`impales_told`]), for
    /// lines "per Impale on target": Festering Wounds' Poison, Blighted
    /// Barbs' Curses. Not told when the step was given a number by hand.
    fn settings(
        &mut self,
        play: &Play<'_>,
        step: usize,
        _now: f64,
        _on: &[&str],
        settings: &mut Settings,
    ) {
        if self.counts && !play.steps[step].settings.contains_key(IMPALES_ON_ENEMY) {
            let on: f64 = play.enemies[0].impales.iter().map(|i| i.weight).sum();
            settings.insert(IMPALES_ON_ENEMY.into(), impales_told(on).into());
        }
    }

    /// A use that Impales leaves its Impales on each enemy it reached.
    fn landed(&mut self, play: &mut Play<'_>, u: &Use<'_>, landing: &Landing) {
        if let Some(imp) = &u.numbers.impales {
            let extracted = self.taken_lately(u.now);
            for &k in &landing.targets {
                play.enemies[k].impale(imp, extracted, u.step);
            }
        }
    }

    /// An attack hit that can't Impale Extracts one Impale from each enemy
    /// it hits (or [`StepNumbers::extracts`], when lines add more: "Hits
    /// that can inflict Impale cannot Extract it"). One hit a use: a dual
    /// wielding strike's second hand isn't counted. An Extracted Impale's
    /// stored damage is dealt to its enemy, and is counted to the step
    /// that Impaled (what the Impale is worth is that skill's), as hit
    /// damage. It is part of the Extracting hit, so it is also what this
    /// hook answers: that hit's poison is worked out with it
    /// ([`Target::inflict`]; that poison is counted to the hitting step).
    /// A Spectral one explodes for 60% of it on that enemy and every other
    /// one in reach of 1.5 m; on an enemy already Poisoned every Extraction
    /// erupts for 20% the same way, and leaves a Festering Wound on each
    /// enemy the eruption hits ([`Target::wound`]). Those two are secondary
    /// damage, not the hit's, so they add nothing to its poison.
    /// The stored damage is "unscalable" and counted as it is:
    /// the enemy's armour and resistances aren't taken off.
    fn adds(&mut self, play: &mut Play<'_>, u: &Use<'_>, targets: &[usize]) -> Vec<f64> {
        let (n, now) = (u.numbers, u.now);
        // (A use that does both strikes with two weapons, one of which
        // Impales: driver.lua says so only then.)
        if !n.attack_hit {
            return Vec::new();
        }
        let mut added = Vec::with_capacity(targets.len());
        // The most any one enemy gave up: averages, so under one Impale is
        // the chance that there was one.
        let mut most: f64 = 0.0;
        let mut all = 0.0;
        for &k in targets {
            let mut to_hit = 0.0;
            let mut taken = 0.0;
            // Asked before this use's own poison lands: the hit Extracts,
            // and only then Poisons.
            let poisoned = play.enemies[k].poisoned(now);
            let around = play.enemies[k].at;
            for got in play.enemies[k].extract(n.extracts.unwrap_or(1.0)) {
                let own = got.magnitude * got.weight;
                to_hit += own;
                taken += got.weight;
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
                    if poisoned {
                        play.enemies[j].wound(got.weight, now);
                    }
                }
            }
            added.push(to_hit);
            most = most.max(taken);
            all += taken;
        }
        if most > 1e-9 {
            self.extracted.push((now, most.min(1.0)));
            self.taken.push((now, all));
        }
        for list in [&mut self.extracted, &mut self.taken] {
            list.retain(|(at, _)| now - at <= IMPALE_EXTRACTED_SECONDS);
        }
        added
    }
}

/// A Spectral Impale's explosion and an Extraction's eruption on a
/// Poisoned enemy reach "all other targets within 1.5 metres".
const IMPALE_SPLASH_METRES: f64 = 1.5;
