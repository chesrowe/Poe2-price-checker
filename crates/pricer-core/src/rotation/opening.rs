//! Opening Blows: hits on an enemy that still has most of its life.
//!
//! "A Hit is considered an Opening Blow if the enemy hit is above a
//! certain life threshold", looked at before the hit's own damage: 65% of
//! its life for a normal enemy, 80% magic, 90% rare, 95% unique (the
//! game's glossary as poe2k.com and wikily.gg have it, read 2026-12-22;
//! not yet checked in game).
//!
//! PoB has it as one Configuration tick ("Is the hit an Opening Blow?"),
//! off unless ticked, and then on for every hit. So "Opening Blows deal
//! 60% increased Damage" (First Approach, which Ches asked about,
//! 2026-12-22) counted either for nothing or for far too much, and the
//! passive suggestions, the tree's tooltips and the optimizer all scored
//! it 0. The rotation knows each enemy's life when its enemies die, so it
//! decides the tick itself, enemy by enemy: the second Virulent Burst on
//! a pack is still an Opening Blow on the enemies the first hit left
//! nearly whole, and no longer one on the enemy being stabbed. That is
//! why it isn't one of the `mechanics`: one use can need two of PoB's
//! answers at once, which only the core's landing ([`Play::land`]) can
//! deal out.
//!
//! An enemy that never dies ([`Rotation::kills`] off) has no life to
//! measure, and stands for a long fight: nothing on it is an Opening
//! Blow. On a boss that is close to right, as it is under 95% within the
//! first few hits.
//!
//! Left out: "increased Opening Blow Threshold" (one unique's line, which
//! PoB doesn't read either), and the hits inside one use of a skill that
//! hits several times are taken together, at the life before the first.

use super::*;

/// PoB's "Is the hit an Opening Blow?".
pub const OPENING_BLOW: &str = "conditionOpeningBlow";

const NORMAL: f64 = 0.65;
const RARE: f64 = 0.90;
const UNIQUE: f64 = 0.95;

/// The share of its life an enemy must still have for a hit on it to be
/// an Opening Blow: the pack's enemies, and its tough one
/// ([`Rotation::tough`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Thresholds {
    pub(super) each: f64,
    pub(super) tough: f64,
}

impl Thresholds {
    /// `enemy` is the kind the rotation fights (none: a map's normal
    /// monsters, as [`Rotation::kills`] has PoB take them). The tough one
    /// is "a rare or a boss": the boss on "Boss + adds", else a rare, and
    /// never less than what the others are.
    pub(super) fn new(enemy: Option<Enemy>, preset: Preset) -> Thresholds {
        let each = match enemy {
            None | Some(Enemy::Normal) => NORMAL,
            Some(Enemy::Rare) => RARE,
            Some(Enemy::Boss | Enemy::Pinnacle) => UNIQUE,
        };
        let tough = if matches!(preset, Preset::BossAndAdds) {
            UNIQUE
        } else {
            RARE
        };
        Thresholds {
            each,
            tough: tough.max(each),
        }
    }
}
