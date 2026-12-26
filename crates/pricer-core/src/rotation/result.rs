//! The helper's answer and what a played-out rotation comes to.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::*;
use crate::pob::CalcBuild;

/// The helper's answer to the `rotation` op.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RotationAnswer {
    #[serde(flatten)]
    pub build: CalcBuild,
    #[serde(default)]
    pub steps: Vec<StepAnswer>,
    /// Settings a step named that this PoB doesn't have (a patch off).
    #[serde(default)]
    pub unknown_settings: Vec<String>,
    /// Every skill, with its parts if it has several.
    #[serde(default)]
    pub skill_parts: Vec<SkillParts>,
}

/// A skill of the build and its parts (Viper's Bite in a later PoB:
/// Strike, Serpent), if it has several.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillParts {
    pub name: String,
    #[serde(default)]
    pub parts: Vec<String>,
}

/// A rotation worked out: the build's skills (for picking steps), and the
/// outcome, or why there is none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RotationWorked {
    pub build: CalcBuild,
    pub result: Option<RotationResult>,
    pub problem: Option<String>,
    /// Each step's skill used alone, by the same timeline: on the main
    /// target, and on the pack.
    pub alone: Vec<(String, f64, f64)>,
    pub unknown_settings: Vec<String>,
    pub skill_parts: Vec<SkillParts>,
    /// PoB's numbers for each step played (the rotation's, the filler's,
    /// the triggered ones), as the play-out used them. Only in the
    /// command line's `--json`: with them and the rotation, a play-out can
    /// be run again anywhere (a test, a machine without PoB), which is how
    /// a wrong count of a triggered step is traced without the build's PoB
    /// at hand (added 2026-12-19, chasing the serpent's count in Shroud
    /// cycles). Left out of the window's state, so empty by default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<StepAnswer>,
}

impl RotationWorked {
    /// No outcome: only the build's skills, and why.
    pub fn without(build: CalcBuild, problem: Option<String>) -> RotationWorked {
        RotationWorked {
            build,
            result: None,
            problem,
            alone: Vec::new(),
            unknown_settings: Vec::new(),
            skill_parts: Vec::new(),
            numbers: Vec::new(),
        }
    }

    /// What PoB has worked out for `rotation`'s steps (`known`, see
    /// [`learn`]), played out; `last` is PoB's last answer (the build's
    /// facts after it).
    pub fn from_known(
        rotation: &Rotation,
        known: &[StepAnswer],
        last: RotationAnswer,
        unknown_settings: Vec<String>,
    ) -> RotationWorked {
        let played = rotation.played_with(&last.build);
        // Before the build's facts are moved. A kind the build has no more
        // is no choice: its order plays the others alone.
        let by_first: Vec<(String, Rotation, Played)> = rotation
            .by_first_trap()
            .into_iter()
            .filter(|(skill, _)| last.build.skill_named(skill).is_some())
            .map(|(skill, r)| {
                let played = r.played_with(&last.build);
                (skill, r, played)
            })
            .collect();
        let mut worked = RotationWorked::without(last.build, None);
        worked.unknown_settings = unknown_settings;
        worked.skill_parts = last.skill_parts;
        match simulate_rotation(rotation, &played, known) {
            Ok(mut r) => {
                // PoB's rounds ran out before every setting a step was used
                // under was worked out. Said here, so the window says it
                // too (only the command line did, until the skill rotation
                // audit, 2026-12-18).
                if !r.missing.is_empty() {
                    r.notes.push(format!(
                        "{} step setting{} weren't worked out by Path of Building in time: those uses count the closest settings' numbers.",
                        r.missing.len(),
                        if r.missing.len() == 1 { "" } else { "s" }
                    ));
                }
                // On a pack, the same rotation on its main enemy alone
                // (the tough one, if it has one): the same steps and
                // numbers, the layout the only change. A failure here
                // only loses the comparison, never the pack's outcome.
                if rotation.pack() > 1 {
                    let mut single = rotation.clone();
                    single.layout = Some(Layout::of(Preset::BossAlone));
                    single.pack = 1;
                    if let Ok(one) = simulate_rotation(&single, &played, known) {
                        r.one_target = Some(OneTarget {
                            dps: one.dps,
                            life: one.kills.as_ref().map(|k| k.tough_life.unwrap_or(k.life)),
                            seconds: one.kills.as_ref().and_then(|k| k.pack_seconds),
                        });
                    }
                }
                // A short fight's number beside the long run's, so what
                // the ramp-up costs shows (and why the DPS isn't what the
                // same rotation read before a length was set).
                if let Some(fight) = &mut r.fight {
                    let long = Rotation {
                        fight: None,
                        ..rotation.clone()
                    };
                    let shown = |of: &Rotation, played: &Played| {
                        simulate_rotation(of, played, known)
                            .ok()
                            .map(|l| if l.pack > 1 { l.pack_dps } else { l.dps })
                    };
                    fight.long_dps = shown(&long, &played);
                    if !played.opener.is_empty() {
                        fight.no_opener_dps = shown(&rotation.without_opener(), &played);
                    }
                    if by_first.len() > 1 {
                        r.opener_first = by_first
                            .iter()
                            .filter_map(|(skill, r, played)| {
                                Some((skill.clone(), shown(r, played)?))
                            })
                            .collect();
                    }
                }
                worked.result = Some(r);
                worked.alone = alone(
                    &played.steps,
                    known,
                    rotation.layout(),
                    rotation.fight_given(),
                );
                worked.numbers = known.to_vec();
            }
            Err(e) => worked.problem = Some(e),
        }
        worked
    }

    /// The parts of the skill `name`, if it has several.
    pub fn parts_of(&self, name: &str) -> &[String] {
        self.skill_parts
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.parts.as_slice())
            .unwrap_or(&[])
    }
}

/// What one step came to over the measured cycles.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StepResult {
    /// Its place among the steps played (the rotation's, the fillers', the
    /// triggered ones): which step it is when outcomes at several lives
    /// are made one ([`super::lives`]). Of no use outside that, so not in
    /// the JSON.
    #[serde(skip)]
    pub place: usize,
    /// Traps of this kind set before the fight ([`Opener`]); 0: a step of
    /// the fight itself.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub before_fight: u32,
    pub label: String,
    /// The skill PoB worked out (its display name).
    pub name: String,
    /// Seconds per use (0 for a triggered step).
    pub use_time: f64,
    pub cooldown: Option<f64>,
    /// Hit damage per use, for the variant used most.
    pub hit: f64,
    /// Damage per second the step's hits deal, over the rotation.
    pub hit_dps: f64,
    /// Damage per second its ailments deal (re-inflicted ones counted to
    /// the step that first inflicted them).
    pub ailment_dps: f64,
    /// It was used with the enemy Poisoned (`Auto`), of its uses.
    pub poisoned_share: f64,
    /// Uses a cycle (fillers counted).
    pub uses_per_cycle: f64,
    /// Damage per second it deals to the whole pack (hits and ailments).
    pub pack_dps: f64,
    /// The conditions it was used under most (what earlier steps left,
    /// its own, the enemy Poisoned), by their names.
    pub conditions: Vec<String>,
    /// The enemies its hit reached a use, on average (on a pack layout:
    /// those within its area; 1 for the main target alone).
    #[serde(default)]
    pub reached: f64,
    /// Its area's radius in metres (PoB's), under the settings it was used
    /// with most; none without an area.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
}

/// The rotation's outcome.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RotationResult {
    /// Damage per second once ailments have built up, on the main target;
    /// with [`fight`](Self::fight), over that fight from its start.
    pub dps: f64,
    /// Enemies in the pack.
    pub pack: u32,
    /// Where they stood: none for a pack on one spot (or one target).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
    /// Damage per second to the whole pack (as `dps` with one enemy).
    pub pack_dps: f64,
    /// Over the first cycle alone (the ramp up).
    pub first_cycle_dps: f64,
    pub cycle_seconds: f64,
    /// Seconds a cycle waits for cooldowns.
    pub waiting: f64,
    pub hit_dps: f64,
    /// By ailment: `Poison`, `Necrotic Poison`, `Bleed`, `Ignite`.
    pub ailment_dps: BTreeMap<String, f64>,
    pub steps: Vec<StepResult>,
    /// Poisons on the target at the end of a cycle: regular, Necrotic.
    pub poisons_at_end: (f64, f64),
    pub notes: Vec<String>,
    /// Settings a step was used under that PoB hasn't worked out yet (by
    /// step): the play-out used the step's first numbers for them.
    pub missing: Vec<(usize, Settings)>,
    /// When the enemies die ([`Rotation::kills`]): how fast they do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kills: Option<Kills>,
    /// Counted over a fight of this length ([`Rotation::fight`]), not in
    /// the long run: every rate here is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fight: Option<FightResult>,
    /// The fight's DPS (the pack's, on a pack) with each kind of the traps
    /// set before it thrown first, when there are several kinds
    /// ([`Rotation::by_first_trap`]). Filled in as `one_target` is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub opener_first: Vec<(String, f64)>,
    /// On a pack: the same rotation on one enemy alone ([`OneTarget`]).
    /// Filled in for the window and the command line
    /// ([`RotationWorked::from_known`]), not by every play-out: the
    /// optimizer plays the rotation thousands of times and never shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub one_target: Option<OneTarget>,
}

impl RotationResult {
    /// Every order of the opener's traps comes to the same (to a part in ten
    /// thousand: which trap poisons first can move the last digits).
    pub fn opener_makes_no_difference(&self) -> bool {
        let all = || self.opener_first.iter().map(|(_, d)| *d);
        match (all().reduce(f64::max), all().reduce(f64::min)) {
            (Some(most), Some(least)) => most - least <= most * 1e-4,
            _ => true,
        }
    }
}

/// The fight a rotation's outcome is counted over.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FightResult {
    /// About how long it lasts: ends a quarter sooner to a quarter later
    /// are averaged.
    pub seconds: f64,
    /// What the damage per second (the pack's, on a pack) comes to in the
    /// long run instead. Filled in as [`RotationResult::one_target`] is,
    /// for whoever shows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub long_dps: Option<f64>,
    /// The same fight without the traps set before it ([`Opener`]), so what
    /// they add shows; none: none are counted. Filled in with `long_dps`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_opener_dps: Option<f64>,
}

/// How fast a rotation whose enemies die kills them, over the same
/// stretch the DPS is measured over.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kills {
    /// Each enemy's life: the rotation's own, in the middle of `lives`.
    pub life: f64,
    /// The least and the most life the outcome is averaged over
    /// ([`super::lives`]); none: played at `life` alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lives: Option<(f64, f64)>,
    /// Enemies killed a second.
    pub killed_per_second: f64,
    /// Seconds to kill a whole pack, on average over the lives (none: no
    /// enemy died).
    pub pack_seconds: Option<f64>,
    /// Plague Bursts a pack (none: no enemy died).
    pub bursts_per_pack: Option<f64>,
    /// The tough enemy's life ([`Rotation::tough`]); none: all alike.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tough_life: Option<f64>,
    /// Seconds from its pack standing fresh to the tough enemy's death,
    /// on average (none: no tough one, or none died).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tough_seconds: Option<f64>,
}

/// The same rotation on one enemy standing alone, to set beside a pack's
/// outcome (Ches, 2026-12-21: "compare the skill rotation DPS on a pack
/// vs single target"). PoB's numbers are the pack's own, so the only
/// difference is the enemies: what the pack adds (spreads, areas, deaths
/// feeding Plague Burst and the serpent) and what it costs (the main
/// target changing as enemies die).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OneTarget {
    /// Damage per second to it, once ailments have built up.
    pub dps: f64,
    /// When the enemies die: its life (the tough one's, if the pack has
    /// one, so it's the same enemy fought alone).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub life: Option<f64>,
    /// When the enemies die: seconds to kill it, on average (none: it
    /// didn't die, or they don't).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
}
