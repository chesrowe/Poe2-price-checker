//! Traps set before the boss wakes ([`Opener`]).
//!
//! Ches throws his traps while the boss's intro plays (2026-12-23): it can't
//! be hurt then, the traps lie there without going off (confirmed by him
//! from play), and they go off once it is active and he is out of Stealth:
//! with the attack that breaks it, or at once when the boss sees him first
//! ([`super::mechanics`]'s `traps`). So their throwing costs no fight time.
//! A trap step in the rotation is something else: it takes its throw
//! and two weapon swaps out of every cycle, and comes round again.
//!
//! It's a switch of its own rather than part of every boss fight (Ches,
//! 2026-12-26): some intros are too short for more than one trap or any, so
//! how many is the player's to say, and the outcome shows the DPS without
//! them too ([`FightResult::no_opener_dps`]).
//!
//! Their order counts too, as Careful Planning, Prospero's Pact and
//! Devastating Devices give the first, second and third trap to go off
//! something each: the outcome compares throwing either kind first
//! ([`RotationResult::opener_first`]; Ches, 2026-12-26: "to see if it'd be
//! better to have a poison trap or a shrapnel trap first").
//!
//! Only counted in a fight of a set length ([`Rotation::fight_given`]). What
//! happens once is nothing in the long run, and enemies that die are a
//! map's packs, with no intro.

use serde::{Deserialize, Serialize};

use super::*;
use crate::pob::CalcBuild;

/// The most traps of one skill an opener can have: past any trap limit
/// (7, and a few more from a trap's modifiers and Clever Construction).
pub const OPENER_MAX: u32 = 20;
/// The most trap skills in one: the game has nine ([`THROWN_TRAPS`]).
pub(super) const OPENER_SKILLS_MAX: usize = 9;

/// The skills that throw a trap (PoB 0.28's gems of the type ThrowsTrap).
/// By name because the window lists them before Path of Building has worked
/// any out ([`StepNumbers::trap`] comes with its numbers). Not by the word:
/// Dart Traps are set off by hazards, not thrown.
pub const THROWN_TRAPS: &[&str] = &[
    "Shrapnel Trap",
    "Poison Trap",
    "Cluster Trap",
    "Concussive Trap",
    "Electrocution Trap",
    "Fire Trap",
    "Freezing Trap",
    "Null Trap",
    "Weaver's Trap",
];

/// The traps set before the boss wakes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opener {
    /// Not counted for now, the numbers kept: the switch to see the fight
    /// with and without them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    /// The kinds, the one thrown first first ([`in_turn`]).
    pub traps: Vec<OpenerTrap>,
}

/// How many of one trap.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenerTrap {
    pub skill: String,
    pub count: u32,
}

impl Opener {
    /// How many of `skill`.
    pub fn count(&self, skill: &str) -> u32 {
        self.traps
            .iter()
            .find(|t| t.skill == skill)
            .map_or(0, |t| t.count)
    }

    /// Sets how many of `skill` (0: none, and it's forgotten).
    pub fn set(&mut self, skill: &str, count: u32) {
        let count = count.min(OPENER_MAX);
        match self.traps.iter_mut().find(|t| t.skill == skill) {
            Some(t) => t.count = count,
            None => self.traps.push(OpenerTrap {
                skill: skill.to_owned(),
                count,
            }),
        }
        self.traps.retain(|t| t.count > 0);
    }

    /// Makes `skill` the one thrown first, the others after it as they
    /// were. Nothing if it isn't among them.
    pub fn throw_first(&mut self, skill: &str) {
        if let Some(at) = self.traps.iter().position(|t| t.skill == skill) {
            self.traps[..=at].rotate_right(1);
        }
    }

    /// All its traps.
    pub fn total(&self) -> u32 {
        self.traps.iter().map(|t| t.count).sum()
    }

    /// `Shrapnel Trap x4, Poison Trap x3`.
    pub fn label(&self) -> String {
        self.traps
            .iter()
            .map(|t| format!("{} x{}", t.skill, t.count))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// From the command line, as [`Opener::label`] writes it (a trap
    /// without a number is one).
    pub fn parse(text: &str) -> Result<Opener, String> {
        let mut opener = Opener::default();
        for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (name, count) = match part.rsplit_once(" x") {
                Some((name, n)) => (
                    name.trim(),
                    n.trim()
                        .parse()
                        .ok()
                        .filter(|n| (1..=OPENER_MAX).contains(n))
                        .ok_or_else(|| format!("{part:?}: 1 to {OPENER_MAX} of a trap"))?,
                ),
                None => (part, 1),
            };
            let skill = THROWN_TRAPS
                .iter()
                .find(|t| t.eq_ignore_ascii_case(name))
                .ok_or_else(|| {
                    format!("{name:?} isn't a thrown trap ({})", THROWN_TRAPS.join(", "))
                })?;
            opener.set(skill, count);
        }
        if opener.traps.is_empty() {
            return Err("names no trap".into());
        }
        Ok(opener)
    }
}

impl Rotation {
    /// The traps set before the boss wakes, when they count: switched on,
    /// some of them, in a boss fight with a length.
    pub fn opener_given(&self) -> Option<&Opener> {
        self.opener
            .as_ref()
            .filter(|o| !o.off && o.total() > 0 && self.fight_given().is_some())
    }

    /// The same rotation with each kind of its opener's traps thrown first,
    /// by the kind: what to compare to pick one. Empty with one kind or
    /// none, where there's no choice.
    pub fn by_first_trap(&self) -> Vec<(String, Rotation)> {
        let kinds = self.opener_given().map_or(&[][..], |o| &o.traps);
        if kinds.len() < 2 {
            return Vec::new();
        }
        // By the list, so the comparison doesn't jump about as one is picked.
        THROWN_TRAPS
            .iter()
            .filter(|t| kinds.iter().any(|k| k.skill == **t))
            .map(|t| {
                let mut r = self.clone();
                if let Some(o) = &mut r.opener {
                    o.throw_first(t);
                }
                ((*t).to_owned(), r)
            })
            .collect()
    }

    /// What the outcome sets beside this rotation for its opener: it without
    /// the traps, in the long run (they don't count there either), and with
    /// each kind of them first. Each with the steps to play it
    /// by, which are this rotation's own in the same places, so PoB's
    /// answers for one serve them all. But not only those: without the traps
    /// (or in another order) a step is used under counts of Poisons it isn't
    /// here, which PoB must be asked too, or the nearest it has worked out
    /// stands in (Ches's fight without traps read 2% high, 2026-12-26).
    pub fn beside_opener(&self, build: &CalcBuild) -> Vec<(Rotation, Played)> {
        if self.opener_given().is_none() {
            return Vec::new();
        }
        let long = Rotation {
            fight: None,
            ..self.clone()
        };
        [self.without_opener(), long]
            .into_iter()
            .map(|r| (r, self.played_with(build)))
            .chain(
                self.by_first_trap()
                    .into_iter()
                    .map(|(_, r)| (r.clone(), r.played_with(build))),
            )
            .collect()
    }

    /// The same with its opener not counted.
    pub fn without_opener(&self) -> Rotation {
        Rotation {
            opener: None,
            ..self.clone()
        }
    }
}

/// The order traps are thrown in, `counts` of each: one of each in turn
/// while there are any left, as the one key that alternates them does. It
/// decides which are the oldest past the limit, and which go off on an
/// enemy already Poisoned.
pub(super) fn in_turn(counts: &[(usize, u32)]) -> Vec<usize> {
    let most = counts.iter().map(|(_, n)| *n).max().unwrap_or(0);
    (0..most)
        .flat_map(|round| {
            counts
                .iter()
                .filter(move |(_, n)| round < *n)
                .map(|(step, _)| *step)
        })
        .collect()
}

impl Play<'_> {
    /// The boss wakes: the traps set before, thrown in the order `thrown`,
    /// lie there from now ([`Mechanic::lying`] sets them off). Every one is
    /// under its step's numbers, worked out with the weapon set it's thrown from. That a trap
    /// keeps those once you've swapped back is believed (Ches, and a
    /// player's forum post), not confirmed: said in the notes.
    pub(super) fn open(&mut self, thrown: &[usize]) {
        // "Trap Limit": one more and the oldest is gone. The limit of the
        // set they're thrown from; whether swapping back to a set with a
        // lower one removes any isn't known.
        let limit = thrown
            .iter()
            .filter_map(|&i| self.numbers[i].variants[0].trap_limit)
            .filter(|l| l.is_finite() && *l >= 1.0)
            .reduce(f64::max)
            .map_or(thrown.len(), |l| l.round() as usize);
        let gone = thrown.len().saturating_sub(limit);
        if gone > 0 {
            self.opener_notes.push(format!(
                "Only the last {limit} of the {} traps count: that's your Trap Limit.",
                thrown.len()
            ));
        }
        let lying = &thrown[gone..];
        for &i in lying {
            self.uses[i] += 1;
        }
        self.each(|m, _| m.lying(lying));
        // Their cooldowns (which don't recover in Stealth). Throwing started some unknown time ago, so what
        // is left is taken at its most: the last ones thrown, as many as the
        // skill stores, come back one after another from now. (Used one by
        // one, `spend_use` would chain all seven, longer than the game's
        // cooldown can ever be.)
        let mut steps: Vec<usize> = thrown.to_vec();
        steps.sort_unstable();
        steps.dedup();
        for i in steps {
            let n = &self.numbers[i].variants[0];
            let Some(cd) = n.cooldown.filter(|c| *c > 0.0) else {
                continue;
            };
            let stored = stored_uses(n);
            let count = thrown.iter().filter(|&&j| j == i).count().min(stored);
            let mut uses = vec![0.0; stored - count];
            uses.extend((1..=count).map(|k| self.now + cd * k as f64));
            self.ready.insert(step_key(&self.steps[i]), uses);
        }
        // A thrown trap with the other weapon set in hand: whose bonuses it
        // has when it goes off isn't settled, so it's said.
        let set = |i: usize| self.numbers[i].variants[0].weapon_set;
        let fights_with = (0..self.steps.len())
            .filter(|i| !thrown.contains(i) && !self.steps[*i].free)
            .find_map(set);
        if fights_with.is_some()
            && lying
                .iter()
                .any(|&i| set(i).is_some_and(|s| Some(s) != fights_with))
        {
            self.opener_notes.push(
                "The traps set before the fight count with the weapon set they're thrown from, as though they keep its bonuses after you swap back. That isn't confirmed in the game yet.".into(),
            );
        }
    }
}
