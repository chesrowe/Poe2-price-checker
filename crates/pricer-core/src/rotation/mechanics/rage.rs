//! Rage a warcry grants (Raging Cry), and what it is worth to the attacks
//! after it: 1% more attack damage each. PoB is told how much each use has
//! ([`RAGE`]).
//!
//! PoB has no play-out of Rage: it is a number typed in the Configuration,
//! none by default, so Raging Cry was worth nothing in the rotation, and
//! Ches was close to dropping it (2026-12-25) for what is about 1% boss
//! damage for each Rage.
//!
//! The rules, from the gems' text and the game's own Rage text:
//! - "Grants 4 Rage per 5 Power" of the enemies in the warcry's area:
//!   normal ones have 1 Power, magic 2, rare 5, unique 20. Whole fives are
//!   counted, over all of them together.
//! - Rage starts to run out 4 seconds after the last was gained, 5 a
//!   second (both PoB's numbers, with what the build has to change them).
//!   Being hit holds it up too, which isn't counted: the rotation doesn't
//!   know when you're hit.
//!
//! Not counted, each the cautious way round:
//! - Echoing Cry's echoes: whether they grant Rage again isn't known (asked
//!   of Ches the same day). Its halved Power is counted.
//! - Rage from anything but a warcry ("Gain 5 Rage on Melee Hit").
//!
//! A warcry must have the support now to be counted: unlike Combo, every
//! warcry build would otherwise pay for the extra calculations. So the
//! optimizer and the gem suggestions still show nothing for *adding* the
//! first Raging Cry; `compare` and the rotation itself do count it.

use super::*;

/// The Power of an enemy that isn't the one the rotation's numbers are
/// for: a normal monster's.
const NORMAL_POWER: f64 = 1.0;

#[derive(Debug)]
pub(super) struct Rage {
    /// The build's (any step's facts: the maximum and the loss are the
    /// build's, the same on every step).
    max: f64,
    loss: f64,
    delay: f64,
    /// The Rage you had when you last gained some, and when that was.
    had: f64,
    gained: f64,
}

impl Rage {
    /// None when no step's warcry grants Rage, or when a number is typed
    /// in the Configuration: that one then stands for the whole rotation,
    /// as it did before this was played out (a build with other sources of
    /// Rage may well say what they come to).
    pub(super) fn new(numbers: &[StepAnswer]) -> Option<Rage> {
        // By a step's first variant: later ones have the Rage the rotation
        // itself told PoB, which reads as typed in.
        let facts = || {
            numbers
                .iter()
                .filter_map(|a| a.variants.first()?.rage.as_ref())
        };
        if !facts().any(|r| r.per_5_power > 0.0) {
            return None;
        }
        let build = facts().find(|r| !r.typed)?;
        Some(Rage {
            max: build.max.max(0.0),
            loss: build.loss.max(0.0),
            delay: build.delay.max(0.0),
            had: 0.0,
            gained: 0.0,
        })
    }

    /// The Rage left at `now`.
    fn at(&self, now: f64) -> f64 {
        let losing = (now - self.gained - self.delay).max(0.0);
        (self.had - self.loss * losing).max(0.0)
    }
}

impl Mechanic for Rage {
    fn settings(
        &mut self,
        play: &Play<'_>,
        step: usize,
        now: f64,
        _on: &[&str],
        settings: &mut Settings,
    ) {
        // A number the step was given by hand stands.
        if play.steps[step].settings.contains_key(RAGE) {
            return;
        }
        // A use that deals nothing (a warcry, Shroud) has the same numbers
        // whatever your Rage: PoB isn't asked again for it.
        let deals = play.numbers[step]
            .variants
            .first()
            .is_some_and(|n| n.hit.is_some_and(|h| h > 0.0) || !n.ailments.is_empty());
        if !deals {
            return;
        }
        // None is left unsaid, as PoB is first asked: saying 0 would only
        // have it work the same numbers out twice.
        let told = rage_setting(self.at(now), self.had);
        if told > 0 {
            settings.insert(RAGE.into(), told.into());
        }
    }

    fn used(&mut self, play: &mut Play<'_>, u: &Use<'_>) {
        let Some(facts) = u.numbers.rage.as_ref().filter(|r| r.per_5_power > 0.0) else {
            return;
        };
        // On a stacked pack every enemy is in reach (as every area is).
        let r = match u.numbers.radius {
            Some(r) if play.grid => r,
            _ => f64::INFINITY,
        };
        // The enemy the rotation is worked out against has the Power of
        // its rarity: the pack's tough one where there is one, else the
        // main target. The rest count as normal monsters.
        let counted: f64 = play
            .within(pack_layout::PLAYER, r)
            .into_iter()
            .map(|k| {
                let special = if play.tough.is_some() {
                    play.enemies[k].tough
                } else {
                    k == 0
                };
                if special {
                    facts.enemy_power
                } else {
                    NORMAL_POWER
                }
            })
            .sum();
        // "Total power counted by warcries" set outright ("infinite
        // Power", or the Configuration's) stands for all of it.
        let power = facts.power_set.unwrap_or(counted * facts.power_times);
        let gain = (power / 5.0 + 1e-9).floor() * facts.per_5_power;
        if gain > 0.0 {
            self.had = (self.at(u.now) + gain).min(self.max);
            self.gained = u.now;
        }
    }

    /// The Rage the step's uses had, on average (over the whole play-out,
    /// as Darkness's note is).
    fn step_notes(&self, used: &BTreeMap<String, (u32, Settings)>) -> Vec<String> {
        let (mut uses, mut rage) = (0u32, 0.0);
        for (n, s) in used.values() {
            uses += n;
            rage += s.get(RAGE).and_then(|v| v.as_f64()).unwrap_or(0.0) * f64::from(*n);
        }
        if rage <= 0.0 {
            return Vec::new();
        }
        vec![format!("{:.0} Rage on average", rage / f64::from(uses))]
    }
}

/// The Rage a use has, as PoB is asked for it: exact until it starts to
/// run out, then to the nearest 4 of what is left. Rounded because every
/// number asked is a PoB calculation of its own, for each change the
/// optimizer tries, and Rage running out passes through all of them. Off
/// by at most 2 Rage: 2% of that one use's damage, as often over as under.
fn rage_setting(left: f64, had: f64) -> i64 {
    if left >= had - 1e-6 {
        return had.round() as i64;
    }
    ((left / 4.0).round() * 4.0).min(had) as i64
}
