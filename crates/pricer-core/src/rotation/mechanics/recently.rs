//! What the rotation did lately, as PoB's conditions: an ailment
//! inflicted in the past 8 seconds (the Shadow's Weak Points, through the
//! app's `ailment_recently` patch), a Critical Hit in the past 4 seconds,
//! a hit with a projectile attack in the past 8 seconds; and one count:
//! the Poisons inflicted in the past 4 seconds (Escalating Toxins).

use super::*;

/// The uses that may have done each thing lately.
#[derive(Debug, Default)]
pub(super) struct Recently {
    /// Each use that may have landed an ailment on the main target: when,
    /// and the chance it did. Kept as chances, not "landed or not", because
    /// a 40% poison chance used twice a second surely lands one every few
    /// seconds though no single use does (the build-math audit: such a
    /// skill never counted as having inflicted an ailment lately, so PoB
    /// never worked it out under the Shadow's Weak Points).
    ailments_landed: Vec<(f64, f64)>,
    /// When a projectile attack last hit (none yet: never).
    last_projectile_hit: Option<f64>,
    /// The main target's hits of the last 4 seconds that could crit: when,
    /// and each one's chance to have crit ([`Recently::crit_lately`]).
    crits_landed: Vec<(f64, f64)>,
    /// The Poisons each use of the last 4 seconds inflicted: when, and how
    /// many ([`Recently::poisons_lately`]).
    poisons_landed: Vec<(f64, f64)>,
}

/// "More likely than not" over chances: the condition is on or off for a
/// use (PoB is asked for one or the other), so it flips where it is more
/// likely than not that at least one of them happened.
pub(super) fn likely<'a>(
    chances: impl Iterator<Item = &'a (f64, f64)>,
    now: f64,
    within: f64,
) -> bool {
    let missed: f64 = chances
        .filter(|(at, _)| now - at <= within)
        .map(|(_, chance)| 1.0 - chance)
        .product();
    1.0 - missed >= 0.5
}

impl Recently {
    /// Whether an ailment was inflicted on the main target in the past
    /// 8 seconds: more likely than not, over every use in that time, as
    /// it was when one use had to land half an ailment on average.
    fn ailment_lately(&self, now: f64) -> bool {
        likely(self.ailments_landed.iter(), now, AILMENT_RECENTLY_SECONDS)
    }

    /// Whether you've dealt a Critical Hit in the last 4 seconds
    /// ([`CRIT_RECENTLY`]): more likely than not, over every use that hit
    /// the main target in that time. A blend of the two answers by the
    /// chance would be closer for a build near the middle, but PoB is
    /// asked for the condition on or off, and every other condition the
    /// rotation plays out flips the same way; what matters most is that a
    /// build that crits often isn't credited "haven't crit recently" all
    /// the time, nor one that never crits "have".
    fn crit_lately(&self, now: f64) -> bool {
        likely(self.crits_landed.iter(), now, RECENTLY)
    }

    /// The Poisons you've inflicted in the last 4 seconds, as PoB is told
    /// them ([`POISONS_RECENTLY`]): to the nearest
    /// [`POISONS_RECENTLY_STEP`], at most [`POISONS_RECENTLY_MAX`].
    ///
    /// What counts, by the line's words ("each Poison you have inflicted
    /// Recently"; read, not yet checked in the game, 2026-12-23): every
    /// Poison a use lands, on any enemy of the pack and dead ones too (it
    /// says inflicted, not on the target), Necrotic or not. Left out, as
    /// no text says you inflict them anew: poisons Viper's Bite turns
    /// ("transformed"), those a gas cloud or Herald of Plague spreads, and
    /// Lethal Venom's ("re-inflicted ... after expiring", which could be
    /// read either way: the cautious one).
    ///
    /// A use counts those before it, not its own: whether the first Poison
    /// of a hit already lengthens the second isn't known, and it matters
    /// only below the maximum.
    fn poisons_lately(&self, now: f64) -> i64 {
        let count: f64 = self
            .poisons_landed
            .iter()
            .filter(|(at, _)| now - at <= RECENTLY)
            .map(|(_, n)| n)
            .sum();
        let told = (count / POISONS_RECENTLY_STEP).round() * POISONS_RECENTLY_STEP;
        told.min(POISONS_RECENTLY_MAX) as i64
    }
}

impl Mechanic for Recently {
    fn conditions(&self, now: f64, on: &mut Vec<&'static str>) {
        if self.ailment_lately(now) {
            on.push(AILMENT_RECENTLY);
        }
        if self
            .last_projectile_hit
            .is_some_and(|at| now - at <= HIT_PROJECTILE_SECONDS)
        {
            on.push(HIT_PROJECTILE_RECENTLY);
        }
        if self.crit_lately(now) {
            on.push(CRIT_RECENTLY);
        }
    }

    fn settings(
        &mut self,
        play: &Play<'_>,
        step: usize,
        now: f64,
        _on: &[&str],
        settings: &mut Settings,
    ) {
        // A number the step was given by hand stands.
        if !play.steps[step].settings.contains_key(POISONS_RECENTLY) {
            settings.insert(POISONS_RECENTLY.into(), self.poisons_lately(now).into());
        }
    }

    fn hit(&mut self, _play: &mut Play<'_>, u: &Use<'_>) -> Vec<Fire> {
        let hit = u.numbers.hit.unwrap_or(0.0).max(0.0);
        if u.numbers.projectile && hit > 0.0 {
            self.last_projectile_hit = Some(u.now);
        }
        // A use that hits can crit: its chance counts for "crit recently"
        // on the uses after it (triggered ones too: a Virulent Burst or a
        // serpent's crit is yours as much as the attack's). Only the last
        // 4 seconds' are kept.
        if let Some(c) = u.numbers.crit_chance.filter(|c| hit > 0.0 && *c > 0.0) {
            self.crits_landed.push((u.now, c.min(1.0)));
        }
        self.crits_landed.retain(|(at, _)| u.now - at <= RECENTLY);
        Vec::new()
    }

    fn landed(&mut self, _play: &mut Play<'_>, u: &Use<'_>, landing: &Landing) {
        if landing.main_chance > 1e-9 {
            self.ailments_landed.push((u.now, landing.main_chance));
        }
        // Only the last 8 seconds' uses count (a long play-out would keep
        // thousands otherwise).
        self.ailments_landed
            .retain(|(at, _)| u.now - at <= AILMENT_RECENTLY_SECONDS);
        if landing.poisons > 1e-9 {
            self.poisons_landed.push((u.now, landing.poisons));
        }
        self.poisons_landed.retain(|(at, _)| u.now - at <= RECENTLY);
    }
}
