//! The next passive points: each passive the build's tree can reach within
//! a few points, with what Path of Building says allocating it (and the
//! passives on the way) gives, ranked per point spent. The numbers come
//! from PoB's own calculation, run in the `pob-calc` helper on the PoB
//! build; nothing is read from the game, and nothing is allocated.
//!
//! This module holds the pure parts: the helper's answer, each passive's
//! changes, and the orders the list can be sorted in.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::pob::{CalcBuild, CalcLine, dps_number, thousands};

/// How far the tree is searched by default, in points (PoB's own power
/// report looks five deep).
pub const DEFAULT_DEPTH: u32 = 5;
/// The most points away a passive may be.
pub const MAX_DEPTH: u32 = 10;

/// The helper's answer: the passives within reach, and the build's facts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PassivesInfo {
    #[serde(default)]
    pub nodes: Vec<NextPassive>,
    /// How many points away the search went.
    #[serde(default)]
    pub depth: Option<u32>,
    /// Passive points the build has spent (ascendancy aside).
    #[serde(default)]
    pub used: Option<u32>,
    /// The character's level in the build.
    #[serde(default)]
    pub level: Option<u32>,
    /// PoB's power stats some passive changes (Poison DPS, Armour...), in
    /// PoB's order: what the list can also be ranked by.
    #[serde(default)]
    pub stat_list: Vec<crate::trader::StatChoice>,
    /// Those stats' values now, higher better (PoB's heat map's reading).
    #[serde(default, deserialize_with = "map_or_empty_list")]
    pub stat_base: BTreeMap<String, f64>,
    /// How "Have you Crit Recently?" was decided for the list: PoB only has
    /// a Configuration tick for it (off unless ticked), which credited "if
    /// you haven't dealt a Critical Hit Recently" (Moment of Truth) to a
    /// build that crits all the time (Ches, 2026-12-19). None: an answer
    /// from before the helper decided it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crit_recently: Option<CritRecently>,
    /// The build's skill rotation DPS (main target) as it is, when the list
    /// was worked out with the rotation (Rank by "Skill rotation"): each
    /// passive's `rotation_after` is against it. None: not asked, or it
    /// couldn't be worked out (`rotation_problem` says why).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation_base: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation_problem: Option<String>,
    /// The rotation was worked out for small passives too (else for
    /// notables and keystones only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rotation_small: bool,
    /// The rotation was worked out for what each small passive adds itself
    /// (`NextPassive::own`), as the tree's glow needs; also true with
    /// `rotation_small`, which works out the way to them too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rotation_small_own: bool,
    /// The build's kept skill rotations' names (the Skill rotation
    /// window's picked one first), for the Next passives window's own
    /// rotation picker beside Rank by (Ches, 2026-12-21: it only followed
    /// the Skill rotation window's pick, with no way to choose there).
    /// Filled in by the app, not PoB; empty when the rotation wasn't asked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rotations: Vec<String>,
    /// Which of them the numbers were worked out with (the one asked for,
    /// or the picked one when it's gone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation_name: Option<String>,
    #[serde(flatten)]
    pub build: CalcBuild,
}

/// How the passives list decided "Have you Crit Recently?" for the main
/// skill used on its own: the chance one use crits (crit chance times
/// chance to hit), the uses in the game's "recently" (4 seconds at the
/// skill's speed), and whether a crit in that time is more likely than
/// not, so the list was worked out with the condition on. The skill
/// rotation decides it the same way, use by use
/// (`rotation::CRIT_RECENTLY`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CritRecently {
    pub chance: f64,
    pub uses: f64,
    /// Worked out as having crit recently. False also when the build's
    /// own Configuration already had it ticked (`ticked`).
    pub assumed: bool,
    /// The build's Configuration has it ticked already.
    pub ticked: bool,
}

impl CritRecently {
    /// A line for the window, when the list was worked out as having crit
    /// recently: why, in numbers.
    pub fn note(&self) -> Option<String> {
        self.assumed.then(|| {
            format!(
                "Counted as having crit recently: {:.0}% a use, {:.1} uses in 4 s",
                self.chance * 100.0,
                self.uses
            )
        })
    }
}

/// Which small passives have their skill rotation DPS worked out: the
/// rotation is slow (a PoB pass per step and setting), so no more than
/// what's on screen needs. Notables and keystones always have it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SmallRotation {
    /// None: the list alone, small passives not shown.
    #[default]
    No,
    /// What each adds itself: the tree's glow, which lights the small
    /// passives that give the damage.
    Own,
    /// That and with the way to it: the list shows them.
    WithWay,
}

/// What a passive adds itself, for the tree's glow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwnGain {
    /// In the stat's own unit (DPS, EHP).
    pub gain: f64,
    /// The gain with the passives on the way, and the points that takes;
    /// `None` a point away, or when it wasn't worked out.
    pub with_way: Option<(f64, u32)>,
}

/// The least change in percent worth telling (what rounds to 0.0% isn't).
const WORTH: f64 = 0.05;

/// The damage over time stats a build may be told by, and their names.
pub const AILMENT_STATS: [(&str, &str); 3] = [
    ("PoisonDPS", "Poison DPS"),
    ("BleedDPS", "Bleed DPS"),
    ("IgniteDPS", "Ignite DPS"),
];

impl PassivesInfo {
    /// Why poison, bleed or ignite DPS isn't offered to rank by: no
    /// passive in reach changes it, which mostly means PoB works out none
    /// for the skill (no chance to inflict it yet). `None` when all are.
    pub fn missing_ailments_note(&self) -> Option<String> {
        let missing: Vec<&str> = AILMENT_STATS
            .iter()
            .filter(|(id, _)| !self.stat_list.iter().any(|s| s.stat == *id))
            .map(|(_, label)| *label)
            .collect();
        if missing.is_empty() {
            return None;
        }
        Some(format!(
            "No passive within reach changes {}: Path of Building works out none for \
             this skill, usually because the build has no chance to inflict it yet \
             (see the Calcs window).",
            join_or(&missing)
        ))
    }

    /// A stat's label (`Poison DPS`), or its id when PoB gave none.
    pub fn stat_label<'a>(&'a self, stat: &'a str) -> &'a str {
        self.stat_list
            .iter()
            .find(|s| s.stat == stat)
            .map_or(stat, |s| s.label.as_str())
    }

    /// A passive's change in a stat: in percent of its value now, or the
    /// value itself when it is 0 now (a build with no poison yet).
    pub fn stat_change(&self, node: &NextPassive, stat: &str) -> f64 {
        let Some(after) = node.stats_after.get(stat) else {
            return 0.0;
        };
        let before = self.stat_base.get(stat).copied().unwrap_or(0.0);
        if before.abs() > 1e-9 {
            (after / before - 1.0) * 100.0 * before.signum()
        } else {
            *after
        }
    }

    /// `+3.2% Poison DPS`, or `+12 Poison DPS` from nothing.
    pub fn stat_change_text(&self, node: &NextPassive, stat: &str) -> Option<(String, bool)> {
        let after = node.stats_after.get(stat)?;
        let before = self.stat_base.get(stat).copied().unwrap_or(0.0);
        let label = self.stat_label(stat);
        let change = self.stat_change(node, stat);
        if change.abs() < 0.05 {
            return None;
        }
        let sign = if change >= 0.0 { "+" } else { "-" };
        let text = if before.abs() > 1e-9 {
            format!("{sign}{:.1}% {label}", change.abs())
        } else {
            format!("{sign}{} {label}", dps_number(after.abs()))
        };
        Some((text, change > 0.0))
    }

    /// The passive's score by `by`, per point spent.
    pub fn rank(&self, node: &NextPassive, by: &RankBy) -> f64 {
        match by {
            RankBy::Stat(stat) => self.stat_change(node, stat) / node.points.max(1) as f64,
            RankBy::Rotation => self.rotation_pct(node).unwrap_or(0.0) / node.points.max(1) as f64,
            other => node.rank(&self.build, other),
        }
    }

    /// The skill rotation's DPS change in percent from taking the passive
    /// (and the way to it), when the list was worked out with the rotation.
    pub fn rotation_pct(&self, node: &NextPassive) -> Option<f64> {
        pct(self.rotation_base, node.rotation_after)
    }

    /// `48,000 -> 49,480`, the rotation's DPS before and after.
    pub fn rotation_before_after(&self, node: &NextPassive) -> Option<String> {
        Some(format!(
            "Rotation DPS {} -> {}",
            dps_number(self.rotation_base?),
            dps_number(node.rotation_after?)
        ))
    }

    /// Whether the passive itself adds to what `by` ranks, the passives on
    /// the way aside. One that doesn't is never the best next point: its
    /// way without it gives the same for a point less. (Ches, 2026-12-22:
    /// A Debt to Darkness was his 2nd best passive though it did nothing
    /// for him; the four small passives before it did.) An answer without
    /// the passive's own numbers is given the benefit of the doubt.
    pub fn adds_itself(&self, node: &NextPassive, by: &RankBy) -> bool {
        // A point away its own numbers are those it's ranked by, which
        // `ranked` checks already.
        node.points <= 1
            || node
                .alone()
                .is_none_or(|alone| self.rank(&alone, by) >= WORTH)
    }

    /// What each passive that adds to `by` adds itself, by its id: what the
    /// tree glows by. Only damage, defence (EHP) and the skill rotation
    /// are shown on the tree; anything else gives nothing.
    pub fn own_gains(&self, by: &RankBy) -> BTreeMap<u32, OwnGain> {
        let base = match by {
            RankBy::Damage => self.build.dps,
            RankBy::Defence => self.build.ehp,
            RankBy::Rotation => self.rotation_base,
            RankBy::Both | RankBy::Stat(_) => None,
        };
        let Some(base) = base else {
            return BTreeMap::new();
        };
        let gain = |n: &NextPassive| {
            let after = match by {
                RankBy::Damage => n.dps_after,
                RankBy::Defence => n.ehp_after,
                _ => n.rotation_after,
            };
            after.map(|a| a - base)
        };
        self.nodes
            .iter()
            .filter_map(|n| {
                let id = u32::try_from(n.id?).ok()?;
                let own = if n.points <= 1 {
                    gain(n)
                } else {
                    gain(&n.alone()?)
                }?;
                // What rounds to nothing stays dark, as the list leaves it
                // out: +0.004 DPS lit two passives on Ches's build. Any
                // gain counts where there was none before.
                (own > 1e-9 && own >= base * WORTH / 100.0).then_some((
                    id,
                    OwnGain {
                        gain: own,
                        with_way: gain(n).filter(|_| n.points > 1).map(|g| (g, n.points)),
                    },
                ))
            })
            .collect()
    }

    /// Whether the rotation's numbers are in (else a list ranked by it
    /// must be asked for again, with the rotation's steps).
    pub fn has_rotation(&self) -> bool {
        self.rotation_base.is_some()
    }

    /// The changes a row shows: the stat ranked by first, when it's one
    /// of PoB's others, then DPS, EHP, life and ES.
    pub fn changes(&self, node: &NextPassive, by: &RankBy) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        if let RankBy::Stat(stat) = by
            && let Some(c) = self.stat_change_text(node, stat)
        {
            out.push(c);
        }
        // The rotation's change first when ranked by it (the number the
        // order comes from), whenever it was worked out.
        if let Some(r) = self.rotation_pct(node).filter(|r| r.abs() >= 0.05) {
            let sign = if r >= 0.0 { "+" } else { "-" };
            out.push((format!("{sign}{:.1}% rotation", r.abs()), r > 0.0));
        }
        // One skill's DPS beside the rotation's only contradicts it (Ches,
        // 2026-12-22: "THAT DPS not some other DPS"), so it is left out.
        let one_dps = *by == RankBy::Rotation && self.has_rotation();
        if one_dps {
            let defences = NextPassive {
                dps_after: None,
                ..node.clone()
            };
            out.extend(defences.changes(&self.build));
        } else {
            out.extend(node.changes(&self.build));
        }
        out
    }
}

/// A passive within reach, and what taking it (and the passives on the
/// way) gives.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NextPassive {
    #[serde(default)]
    pub id: Option<u64>,
    pub name: String,
    /// `Normal`, `Notable` or `Keystone`, as PoB names them.
    #[serde(default)]
    pub kind: String,
    /// The passive's own lines.
    #[serde(default)]
    pub stats: Vec<String>,
    /// The points it costs: the passive and every unallocated one on the way.
    #[serde(default = "one")]
    pub points: u32,
    /// The passives on the way to it, nearest the target first.
    #[serde(default)]
    pub via: Vec<OnTheWay>,
    #[serde(default)]
    pub dps_after: Option<f64>,
    #[serde(default)]
    pub life_after: Option<f64>,
    #[serde(default)]
    pub energy_shield_after: Option<f64>,
    #[serde(default)]
    pub ehp_after: Option<f64>,
    /// PoB's comparison lines (`+4.2% Total DPS`...), as its tree's tooltip
    /// gives them for the passive and the path to it.
    #[serde(default)]
    pub lines: Vec<CalcLine>,
    /// PoB's power stats it changes, and their values after (higher
    /// better); a stat not here doesn't change.
    #[serde(default, deserialize_with = "map_or_empty_list")]
    pub stats_after: BTreeMap<String, f64>,
    /// The skill rotation's DPS (main target) with it taken, when the list
    /// was worked out with the rotation (`PassivesInfo::rotation_base`).
    /// Small passives only when the list shows them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation_after: Option<f64>,
    /// What the passive gives by itself, without the passives on the way
    /// (the numbers above count those). `None` a point away, where the two
    /// are the same, or when PoB couldn't work it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<OwnOutcome>,
}

/// The build's numbers with one passive and nothing on the way to it: the
/// same fields as [`NextPassive`]'s, which read alike.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnOutcome {
    pub dps_after: Option<f64>,
    pub life_after: Option<f64>,
    pub energy_shield_after: Option<f64>,
    pub ehp_after: Option<f64>,
    #[serde(deserialize_with = "map_or_empty_list")]
    pub stats_after: BTreeMap<String, f64>,
    /// Small passives' only when asked ([`SmallRotation`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation_after: Option<f64>,
}

/// A map, or `[]`: PoB's JSON writer can't tell an empty Lua table that
/// was meant as a map from a list.
pub(crate) fn map_or_empty_list<'de, D>(d: D) -> Result<BTreeMap<String, f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum MapOrList {
        Map(BTreeMap<String, f64>),
        List(Vec<serde_json::Value>),
    }
    match MapOrList::deserialize(d)? {
        MapOrList::Map(m) => Ok(m),
        MapOrList::List(l) if l.is_empty() => Ok(BTreeMap::new()),
        MapOrList::List(_) => Err(serde::de::Error::custom("expected a map of stats")),
    }
}

/// `a`, `a or b`, `a, b or c`.
fn join_or(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

fn one() -> u32 {
    1
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OnTheWay {
    pub name: String,
    #[serde(default)]
    pub kind: String,
}

/// What the list is sorted by: each a gain per point spent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RankBy {
    /// Damage and effective hit pool, as much of each.
    #[default]
    Both,
    /// The build's damage stat (Full DPS, or what PoB tells it by).
    Damage,
    Defence,
    /// One of PoB's power stats, by its id: `PoisonDPS`, `BleedDPS`,
    /// `Armour`... (`PassivesInfo::stat_list`).
    Stat(String),
    /// The build's kept skill rotation's DPS on the main target (the Skill
    /// rotation window's), each passive worked out as the optimizer's
    /// rotation goal works a try out. Ches asked for it (2026-12-20) after
    /// PoB's own numbers ranked Moment of Truth first: the rotation plays
    /// out what PoB only has ticks for (Ambushing, crit recently...).
    Rotation,
}

impl RankBy {
    pub const MAIN: [RankBy; 4] = [
        RankBy::Both,
        RankBy::Damage,
        RankBy::Defence,
        RankBy::Rotation,
    ];

    pub fn label(&self) -> &str {
        match self {
            RankBy::Both => "Damage and defence",
            RankBy::Damage => "Damage",
            RankBy::Defence => "Defence",
            RankBy::Rotation => "Skill rotation DPS",
            RankBy::Stat(stat) => stat,
        }
    }

    /// From a word (`both`, `damage`, `defence`) or a PoB stat id, as the
    /// config and the command line give it; empty: `Both`.
    pub fn parse(s: &str) -> RankBy {
        match s.trim() {
            "" | "both" => RankBy::Both,
            "damage" => RankBy::Damage,
            "defence" | "defense" => RankBy::Defence,
            "rotation" => RankBy::Rotation,
            stat => RankBy::Stat(stat.to_owned()),
        }
    }

    /// The word `parse` reads back.
    pub fn word(&self) -> &str {
        match self {
            RankBy::Both => "both",
            RankBy::Damage => "damage",
            RankBy::Defence => "defence",
            RankBy::Rotation => "rotation",
            RankBy::Stat(stat) => stat,
        }
    }
}

/// A change in percent, when there is a number to compare with.
fn pct(before: Option<f64>, after: Option<f64>) -> Option<f64> {
    let (b, a) = (before?, after?);
    (b > 0.0 && a.is_finite()).then_some((a / b - 1.0) * 100.0)
}

impl NextPassive {
    /// The passive as if it were a point away: its own numbers, so that
    /// every reading of a passive (rank, changes) reads them the same way.
    /// `None` when they weren't worked out.
    pub fn alone(&self) -> Option<NextPassive> {
        let own = self.own.as_ref()?;
        Some(NextPassive {
            id: self.id,
            name: self.name.clone(),
            kind: self.kind.clone(),
            points: 1,
            dps_after: own.dps_after,
            life_after: own.life_after,
            energy_shield_after: own.energy_shield_after,
            ehp_after: own.ehp_after,
            stats_after: own.stats_after.clone(),
            rotation_after: own.rotation_after,
            ..NextPassive::default()
        })
    }

    /// The damage change in percent, against the build's.
    pub fn dps_pct(&self, build: &CalcBuild) -> Option<f64> {
        pct(build.dps, self.dps_after)
    }

    /// The effective hit pool's change in percent; life and energy shield
    /// together when PoB gave no EHP.
    pub fn ehp_pct(&self, build: &CalcBuild) -> Option<f64> {
        pct(build.ehp, self.ehp_after).or_else(|| {
            let before = build.life.unwrap_or(0.0) + build.energy_shield.unwrap_or(0.0);
            let after = self.life_after.or(build.life).unwrap_or(0.0)
                + self
                    .energy_shield_after
                    .or(build.energy_shield)
                    .unwrap_or(0.0);
            pct(Some(before), Some(after))
        })
    }

    pub fn life_change(&self, build: &CalcBuild) -> Option<f64> {
        Some(self.life_after? - build.life?)
    }

    pub fn energy_shield_change(&self, build: &CalcBuild) -> Option<f64> {
        Some(self.energy_shield_after? - build.energy_shield?)
    }

    /// What the list is sorted by: the gain per point spent (a PoB stat's
    /// needs the [`PassivesInfo`]: `PassivesInfo::rank`).
    pub fn rank(&self, build: &CalcBuild, by: &RankBy) -> f64 {
        let dps = self.dps_pct(build).unwrap_or(0.0);
        let ehp = self.ehp_pct(build).unwrap_or(0.0);
        let gain = match by {
            RankBy::Both => dps + ehp,
            RankBy::Damage => dps,
            RankBy::Defence => ehp,
            // Both need the PassivesInfo: `PassivesInfo::rank`.
            RankBy::Stat(_) | RankBy::Rotation => 0.0,
        };
        gain / self.points.max(1) as f64
    }

    /// Whether allocating it changes anything PoB counts.
    pub fn does_something(&self, build: &CalcBuild) -> bool {
        let moved = |v: Option<f64>| v.is_some_and(|v| v.abs() >= 0.05);
        moved(self.dps_pct(build))
            || moved(self.ehp_pct(build))
            || self.life_change(build).is_some_and(|v| v.abs() >= 0.5)
            || self
                .energy_shield_change(build)
                .is_some_and(|v| v.abs() >= 0.5)
    }

    /// `+4.2% DPS`, `+1.3% EHP`, `+45 life`, `+30 ES`: the changes worth a
    /// glance, in that order.
    pub fn changes(&self, build: &CalcBuild) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        let word = match build.dps_stat.as_deref() {
            Some("CombinedAvg" | "AverageDamage") => "damage",
            _ => "DPS",
        };
        let signed_pct = |v: f64| format!("{}{:.1}%", if v >= 0.0 { "+" } else { "-" }, v.abs());
        if let Some(v) = self.dps_pct(build).filter(|v| v.abs() >= 0.05) {
            out.push((format!("{} {word}", signed_pct(v)), v > 0.0));
        }
        if let Some(v) = pct(build.ehp, self.ehp_after).filter(|v| v.abs() >= 0.05) {
            out.push((format!("{} EHP", signed_pct(v)), v > 0.0));
        }
        let signed = |v: f64| format!("{}{}", if v >= 0.0 { "+" } else { "-" }, thousands(v.abs()));
        if let Some(v) = self.life_change(build).filter(|v| v.abs() >= 0.5) {
            out.push((format!("{} life", signed(v)), v > 0.0));
        }
        if let Some(v) = self.energy_shield_change(build).filter(|v| v.abs() >= 0.5) {
            out.push((format!("{} ES", signed(v)), v > 0.0));
        }
        out
    }

    /// PoB's comparison lines, less those whose change rounds to nothing
    /// (`+0.0 Mana Leech per second (+33.3%)`).
    pub fn useful_lines(&self) -> impl Iterator<Item = &CalcLine> {
        self.lines.iter().filter(|l| {
            let number: String = l
                .text
                .trim_start_matches(['+', '-'])
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
                .filter(|c| *c != ',')
                .collect();
            number.parse::<f64>().is_ok_and(|v| v != 0.0) || number.is_empty()
        })
    }

    /// `143,455 -> 149,480`, the damage before and after.
    pub fn dps_before_after(&self, build: &CalcBuild) -> Option<String> {
        Some(format!(
            "{} -> {}",
            dps_number(build.dps?),
            dps_number(self.dps_after?)
        ))
    }

    /// `2 points (via Spell Damage)` or `1 point`.
    pub fn cost_text(&self) -> String {
        let points = if self.points == 1 {
            "1 point".to_owned()
        } else {
            format!("{} points", self.points)
        };
        let named: Vec<&str> = self
            .via
            .iter()
            .map(|v| v.name.as_str())
            .filter(|n| !n.is_empty())
            .collect();
        if named.is_empty() {
            points
        } else {
            format!("{points}, via {}", named.join(", "))
        }
    }
}

/// The passives worth listing (those that change something, and small
/// passives only when `small`), best first by `by`; ties by fewer points,
/// then by name.
pub fn ranked<'a>(info: &'a PassivesInfo, by: &RankBy, small: bool) -> Vec<&'a NextPassive> {
    let build = &info.build;
    let mut list: Vec<&NextPassive> = info
        .nodes
        .iter()
        .filter(|n| small || n.kind != "Normal")
        .filter(|n| match by {
            // Ranked by one stat: only passives that move it.
            RankBy::Stat(stat) => n.stats_after.contains_key(stat),
            RankBy::Rotation => n.rotation_after.is_some(),
            _ => n.does_something(build),
        })
        // Only gains by what it's ranked by: a passive that only costs
        // damage isn't a next point.
        .filter(|n| info.rank(n, by) > 0.0)
        // Nor is one whose way does all the work.
        .filter(|n| info.adds_itself(n, by))
        .collect();
    list.sort_by(|a, b| {
        info.rank(b, by)
            .total_cmp(&info.rank(a, by))
            .then(a.points.cmp(&b.points))
            .then(a.name.cmp(&b.name))
    });
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ranked by the skill rotation: by the rotation's change per point,
    /// passives without its numbers (small ones not asked) left out.
    #[test]
    fn ranked_by_the_rotation_per_point() {
        let node = |name: &str, points: u32, rotation: Option<f64>| NextPassive {
            name: name.into(),
            kind: "Notable".into(),
            points,
            rotation_after: rotation,
            ..NextPassive::default()
        };
        let info = PassivesInfo {
            rotation_base: Some(1000.0),
            nodes: vec![
                node("A", 1, Some(1050.0)),
                node("B", 3, Some(1120.0)),
                node("C", 1, None),
                node("D", 1, Some(990.0)),
            ],
            ..PassivesInfo::default()
        };
        let list: Vec<&str> = ranked(&info, &RankBy::Rotation, false)
            .iter()
            .map(|n| n.name.as_str())
            .collect();
        assert_eq!(list, ["A", "B"]);
        assert!((info.rank(&info.nodes[1], &RankBy::Rotation) - 4.0).abs() < 1e-9);
        assert_eq!(
            info.changes(&info.nodes[0], &RankBy::Rotation)[0],
            ("+5.0% rotation".to_owned(), true)
        );
        // Not one skill's DPS beside it, but its defences still.
        let both = NextPassive {
            dps_after: Some(120.0),
            ehp_after: Some(110.0),
            ..node("E", 1, Some(1050.0))
        };
        let info = PassivesInfo {
            build: CalcBuild {
                dps: Some(100.0),
                ehp: Some(100.0),
                ..CalcBuild::default()
            },
            ..info
        };
        let words = |by| {
            let changes = info.changes(&both, by).into_iter();
            changes.map(|c| c.0).collect::<Vec<_>>()
        };
        assert_eq!(words(&RankBy::Rotation), ["+5.0% rotation", "+10.0% EHP"]);
        assert!(words(&RankBy::Damage).contains(&"+20.0% DPS".to_owned()));
        assert_eq!(RankBy::parse("rotation"), RankBy::Rotation);
        assert_eq!(RankBy::Rotation.word(), "rotation");
    }

    /// Ches's A Debt to Darkness (2026-12-22): the small passives on the
    /// way give all the DPS, so the tree lights those and not it, and the
    /// list leaves it out for one that adds something itself.
    #[test]
    fn a_passive_only_its_way_makes_good_is_neither_lit_nor_listed() {
        let node = |id, name: &str, kind: &str, points, after, own: Option<f64>| NextPassive {
            id: Some(id),
            name: name.into(),
            kind: kind.into(),
            points,
            rotation_after: after,
            own: own.map(|v| OwnOutcome {
                rotation_after: Some(v),
                ..OwnOutcome::default()
            }),
            ..NextPassive::default()
        };
        let info = PassivesInfo {
            rotation_base: Some(1000.0),
            nodes: vec![
                node(1, "Near small", "Normal", 1, Some(1050.0), None),
                // Its way wasn't asked for, only what it adds.
                node(2, "Far small", "Normal", 2, None, Some(1040.0)),
                node(3, "Debt", "Notable", 5, Some(1197.0), Some(1000.0)),
                node(4, "Useful", "Notable", 5, Some(1100.0), Some(1010.0)),
                node(5, "Next to nothing", "Normal", 1, Some(1000.004), None),
            ],
            ..PassivesInfo::default()
        };
        let listed: Vec<&str> = ranked(&info, &RankBy::Rotation, false)
            .iter()
            .map(|n| n.name.as_str())
            .collect();
        assert_eq!(listed, ["Useful"]);
        let lit = info.own_gains(&RankBy::Rotation);
        assert_eq!(lit.keys().copied().collect::<Vec<_>>(), [1, 2, 4]);
        assert_eq!((lit[&1].gain, lit[&1].with_way), (50.0, None));
        assert_eq!((lit[&2].gain, lit[&2].with_way), (40.0, None));
        assert_eq!((lit[&4].gain, lit[&4].with_way), (10.0, Some((100.0, 5))));
        // Ranked by something its own numbers don't tell: kept.
        assert!(info.own_gains(&RankBy::Damage).is_empty());
    }

    fn build() -> CalcBuild {
        CalcBuild {
            dps: Some(100_000.0),
            ehp: Some(10_000.0),
            life: Some(2_000.0),
            energy_shield: Some(500.0),
            dps_stat: Some("FullDPS".into()),
            ..CalcBuild::default()
        }
    }

    fn node(name: &str, kind: &str, points: u32, dps: f64, ehp: f64) -> NextPassive {
        NextPassive {
            name: name.into(),
            kind: kind.into(),
            points,
            dps_after: Some(dps),
            ehp_after: Some(ehp),
            life_after: Some(2_000.0),
            energy_shield_after: Some(500.0),
            ..NextPassive::default()
        }
    }

    fn info(nodes: Vec<NextPassive>) -> PassivesInfo {
        PassivesInfo {
            nodes,
            build: build(),
            ..PassivesInfo::default()
        }
    }

    #[test]
    fn the_helper_s_answer_is_read() {
        let v = serde_json::json!({
            "ok": true,
            "skill": "Spark",
            "dps_stat": "FullDPS",
            "dps": 1000.0,
            "life": 1500.0,
            "ehp": 4000.0,
            "depth": 5,
            "used": 61,
            "level": 70,
            "nodes": [{
                "id": 4031,
                "name": "Arcane Focus",
                "kind": "Notable",
                "stats": ["20% increased Spell Damage"],
                "points": 3,
                "via": [{"name": "Spell Damage", "kind": "Normal"}],
                "dps_after": 1100.0,
                "life_after": 1500.0,
                "ehp_after": 4000.0,
                "lines": [{"text": "+100.0 Full DPS (+10.0%)", "good": true}]
            }]
        });
        let info: PassivesInfo = serde_json::from_value(v).unwrap();
        assert_eq!(info.used, Some(61));
        assert_eq!(info.build.skill.as_deref(), Some("Spark"));
        let n = &info.nodes[0];
        assert_eq!(n.points, 3);
        assert!((n.dps_pct(&info.build).unwrap() - 10.0).abs() < 1e-9);
        assert_eq!(n.cost_text(), "3 points, via Spell Damage");
        assert_eq!(n.changes(&info.build), [("+10.0% DPS".to_owned(), true)]);
    }

    #[test]
    fn an_empty_stat_map_may_come_as_a_list() {
        // PoB's JSON writer writes an empty Lua table as [].
        let v = serde_json::json!({
            "stat_base": [],
            "nodes": [{"name": "Blur", "stats_after": []}]
        });
        let info: PassivesInfo = serde_json::from_value(v).unwrap();
        assert!(info.stat_base.is_empty());
        assert!(info.nodes[0].stats_after.is_empty());
        let v = serde_json::json!({"nodes": [{"name": "Blur", "stats_after": [1.0]}]});
        assert!(serde_json::from_value::<PassivesInfo>(v).is_err());
    }

    #[test]
    fn gains_are_ranked_per_point_spent() {
        // 6% for 3 points is 2% a point: below 3% for 1.
        let i = info(vec![
            node("Far", "Notable", 3, 106_000.0, 10_000.0),
            node("Near", "Notable", 1, 103_000.0, 10_000.0),
            node("Tough", "Notable", 1, 100_000.0, 10_500.0),
        ]);
        let names = |by| -> Vec<&str> {
            ranked(&i, &by, true)
                .iter()
                .map(|n| n.name.as_str())
                .collect()
        };
        // Only gains are listed: Tough adds no damage, the others no defence.
        assert_eq!(names(RankBy::Damage), ["Near", "Far"]);
        assert_eq!(names(RankBy::Defence), ["Tough"]);
        // 5% EHP beats 3% DPS beats 2% a point.
        assert_eq!(names(RankBy::Both), ["Tough", "Near", "Far"]);
    }

    #[test]
    fn losses_and_nothing_lines_are_left_out() {
        let i = info(vec![node("Reach", "Notable", 2, 90_000.0, 10_000.0)]);
        assert!(ranked(&i, &RankBy::Both, false).is_empty());
        let mut n = node("Reach", "Notable", 2, 90_000.0, 10_000.0);
        let line = |t: &str| CalcLine {
            text: t.into(),
            good: true,
        };
        n.lines = vec![
            line("+0.0 Mana Leech per second (+33.3%)"),
            line("+6.2 Hit DPS (+42.8%)"),
            line("-1,200 Evasion"),
        ];
        let kept: Vec<&str> = n.useful_lines().map(|l| l.text.as_str()).collect();
        assert_eq!(kept, ["+6.2 Hit DPS (+42.8%)", "-1,200 Evasion"]);
    }

    #[test]
    fn passives_that_change_nothing_and_small_ones_on_request_are_left_out() {
        let i = info(vec![
            node("Nothing", "Notable", 1, 100_000.0, 10_000.0),
            node("Small", "Normal", 1, 101_000.0, 10_000.0),
            node("Key", "Keystone", 2, 120_000.0, 9_000.0),
        ]);
        let names: Vec<&str> = ranked(&i, &RankBy::Damage, false)
            .iter()
            .map(|n| n.name.as_str())
            .collect();
        assert_eq!(names, ["Key"]);
        let names: Vec<&str> = ranked(&i, &RankBy::Damage, true)
            .iter()
            .map(|n| n.name.as_str())
            .collect();
        assert_eq!(names, ["Key", "Small"]);
    }

    #[test]
    fn losses_show_as_losses() {
        let b = build();
        let mut n = node("Key", "Keystone", 1, 90_000.0, 12_000.0);
        n.life_after = Some(1_000.0);
        n.energy_shield_after = Some(1_500.0);
        assert_eq!(
            n.changes(&b),
            [
                ("-10.0% DPS".to_owned(), false),
                ("+20.0% EHP".to_owned(), true),
                ("-1,000 life".to_owned(), false),
                ("+1,000 ES".to_owned(), true),
            ]
        );
        assert_eq!(n.dps_before_after(&b).as_deref(), Some("100,000 -> 90,000"));
    }

    #[test]
    fn without_ehp_life_and_energy_shield_tell_defence() {
        let b = CalcBuild {
            ehp: None,
            ..build()
        };
        let mut n = node("Life", "Notable", 1, 100_000.0, 0.0);
        n.ehp_after = None;
        n.life_after = Some(2_250.0);
        // 2,500 -> 2,750.
        assert!((n.ehp_pct(&b).unwrap() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn any_of_pob_s_stats_can_rank_them() {
        let mut i = info(vec![
            node("Venom", "Notable", 2, 101_000.0, 10_000.0),
            node("Toxins", "Notable", 1, 101_000.0, 10_000.0),
            node("Blood", "Notable", 1, 110_000.0, 10_000.0),
        ]);
        i.stat_list = vec![crate::trader::StatChoice {
            stat: "PoisonDPS".into(),
            label: "Poison DPS".into(),
        }];
        i.stat_base.insert("PoisonDPS".into(), 1_000.0);
        // 30% for 2 points beats 10% for 1; Blood leaves poison alone.
        i.nodes[0].stats_after.insert("PoisonDPS".into(), 1_300.0);
        i.nodes[1].stats_after.insert("PoisonDPS".into(), 1_100.0);
        let by = RankBy::parse("PoisonDPS");
        let names: Vec<&str> = ranked(&i, &by, false)
            .iter()
            .map(|n| n.name.as_str())
            .collect();
        assert_eq!(names, ["Venom", "Toxins"]);
        assert_eq!(
            i.changes(&i.nodes[0], &by)[0],
            ("+30.0% Poison DPS".to_owned(), true)
        );
        // From none at all: the value itself.
        i.stat_base.insert("PoisonDPS".into(), 0.0);
        assert_eq!(
            i.stat_change_text(&i.nodes[1], "PoisonDPS"),
            Some(("+1,100 Poison DPS".to_owned(), true))
        );
        assert_eq!(RankBy::parse("defence"), RankBy::Defence);
        let note = i.missing_ailments_note().unwrap();
        assert!(note.starts_with("No passive within reach changes Bleed DPS or Ignite DPS:"));
        assert_eq!(RankBy::parse(""), RankBy::Both);
    }
}
