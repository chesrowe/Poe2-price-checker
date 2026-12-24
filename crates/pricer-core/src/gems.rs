//! The skill gem planner: how each support gem would change the main
//! skill, by Path of Building's own calculation (run in the `pob-calc`
//! helper on the PoB build). PoB tries every support gem that can support
//! the skill in each support's place and in a socket of its own, and says
//! what each support there now adds; nothing is kept in the build.
//!
//! This module holds the pure parts: the helper's answer, each try's
//! changes, and the orders the list can be sorted in. What it ranks by is
//! the Next passives window's [`RankBy`].

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::passives::RankBy;
use crate::pob::{CalcBuild, CalcLine, dps_number, thousands};

/// The helper's answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GemsInfo {
    /// The main skill's socket group (from 1).
    #[serde(default)]
    pub group: Option<u32>,
    /// The group is an item's (a unique's granted skill): PoB doesn't let
    /// its gems be changed, so a gem can be tried there but not put in.
    #[serde(default)]
    pub from_item: bool,
    /// The place in the group's gem list a gem in a socket of its own
    /// was tried at (`GemTry::target`).
    #[serde(default)]
    pub new_socket: Option<u32>,
    /// The group's support gems now.
    #[serde(default)]
    pub supports: Vec<CurrentSupport>,
    /// Each support gem that can support the skill, and its tries.
    #[serde(default)]
    pub candidates: Vec<Candidate>,
    /// The character's level in the build.
    #[serde(default)]
    pub level: Option<u32>,
    /// PoB's power stats some try changes (Poison DPS, Armour...), in
    /// PoB's order: what the list can also be ranked by.
    #[serde(default)]
    pub stat_list: Vec<crate::trader::StatChoice>,
    /// Those stats' values now, higher better.
    #[serde(default, deserialize_with = "crate::passives::map_or_empty_list")]
    pub stat_base: BTreeMap<String, f64>,
    #[serde(flatten)]
    pub build: CalcBuild,
}

/// A support gem the main skill has now.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CurrentSupport {
    /// Its place in the group's gem list (from 1).
    pub index: u32,
    pub name: String,
    /// Turned off in PoB (then not counted, and not tried over).
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub lineage: bool,
    #[serde(default)]
    pub tags: Option<String>,
    /// The build with it turned off.
    #[serde(default)]
    pub without: Option<Outcome>,
}

/// A support gem that can support the skill.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub name: String,
    /// Its family (`Brutality`): a skill takes one of each.
    #[serde(default)]
    pub family: Option<String>,
    #[serde(default)]
    pub tier: Option<u32>,
    #[serde(default)]
    pub tags: Option<String>,
    #[serde(default)]
    pub lineage: bool,
    /// The character level it needs.
    #[serde(default)]
    pub level_required: Option<u32>,
    /// A Lineage support another of the build's skills has: one copy per
    /// character (other supports can be in several skills).
    #[serde(default)]
    pub used_by: Option<String>,
    /// No longer obtainable in 1.0 (PoB still knows it: Bleed I to IV,
    /// Poison I to III...).
    #[serde(default)]
    pub retired: bool,
    /// What it does goes by something the skill rotation plays out and
    /// PoB's own numbers have none of (the Poisons on the enemy, Combo): it
    /// looks like it adds nothing until worked out over the rotation.
    #[serde(default)]
    pub by_rotation: bool,
    #[serde(default)]
    pub description: Option<String>,
    /// It tried in each place.
    #[serde(default)]
    pub tries: Vec<GemTry>,
}

/// A support gem put in one place: the build's numbers then.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GemTry {
    /// The place in the group's gem list: a support's (it replaced), or
    /// `GemsInfo::new_socket`.
    pub target: u32,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// The build's numbers after a change.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    #[serde(default)]
    pub dps_after: Option<f64>,
    #[serde(default)]
    pub life_after: Option<f64>,
    #[serde(default)]
    pub energy_shield_after: Option<f64>,
    #[serde(default)]
    pub ehp_after: Option<f64>,
    /// PoB's power stats it changes, and their values after (higher
    /// better); a stat not here doesn't change. PoB's JSON writes an
    /// empty one as `[]`.
    #[serde(default, deserialize_with = "crate::passives::map_or_empty_list")]
    pub stats_after: BTreeMap<String, f64>,
    /// PoB's comparison lines, as its tooltips give them.
    #[serde(default)]
    pub lines: Vec<CalcLine>,
}

/// The id the Skill rotation's damage per second goes by among the
/// stats the list can be ranked by (`GemsInfo::stat_list`).
pub const ROTATION_DPS: &str = "RotationDPS";

/// How many of the most promising gems are worked out again over the
/// whole rotation (each takes PoB a second or so). 30, not 12: the
/// promise is a gem's change to the skill alone, and the rotation values
/// some gems far above it. On Ches's build Acute Affliction is 9th best
/// over the rotation (+35%) but only 26th by promise (+19% Poison DPS:
/// its faster poisons count for more once the rotation's stacks and
/// durations play out), so with 12 (or 20) it read 0. 30 holds the ten
/// best there; the 18 more cost PoB about a minute in the background.
pub const ROTATION_SHORTLIST: usize = 30;

/// A support gem put in a place of a skill group, for PoB to work out
/// something with it there (`ops.rotation`'s `with`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GemPlace {
    pub group: u32,
    /// The place in the group's gem list (a support's, or a new socket).
    pub target: u32,
    /// The gem put there; empty: the gem there now turned off.
    pub gem: String,
}

/// Where the list's gems go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Place {
    /// Wherever each does best.
    #[default]
    Best,
    /// In place of the support at this place in the gem list.
    Replacing(u32),
    /// In a socket of its own.
    NewSocket,
}

/// A change in percent, when there is a number to compare with.
fn pct(before: Option<f64>, after: Option<f64>) -> Option<f64> {
    let (b, a) = (before?, after?);
    (b > 0.0 && a.is_finite()).then_some((a / b - 1.0) * 100.0)
}

impl GemsInfo {
    /// A try's promise for damage: the most it raises the skill's damage
    /// or any of PoB's damage-per-second stats (Poison DPS...), in percent
    /// of the skill's damage (the most of its damage or any of those stats
    /// now): a stat from nothing (Ignite DPS on a poison skill) promises
    /// only what it adds, not its value as a percent.
    ///
    /// The skill's own damage counts in that "most" only when it is per
    /// second too. For a skill PoB tells by its average hit (Viper Strike:
    /// CombinedAvg), the hit is a different unit: dividing a Poison DPS gain
    /// by it made +35% Poison DPS look like +11% (build-math audit), and the
    /// skill's own change is already counted, unit-free, by `dps_pct`.
    fn damage_promise(&self, o: &Outcome) -> f64 {
        let is_dps = |stat: &str| stat.contains("DPS") || stat.contains("Dot");
        // PoB's per-hit headline stats (driver.lua's DPS_STATS); any other,
        // or none named, is per second.
        let per_hit = matches!(
            self.build.dps_stat.as_deref(),
            Some("CombinedAvg" | "AverageDamage")
        );
        let own = if per_hit {
            0.0
        } else {
            self.build.dps.unwrap_or(0.0)
        };
        let whole = self
            .stat_base
            .iter()
            .filter(|(stat, _)| is_dps(stat))
            .map(|(_, v)| *v)
            .fold(own, f64::max);
        let mut best = self.dps_pct(o).unwrap_or(f64::NEG_INFINITY);
        if whole <= 0.0 {
            return best;
        }
        for (stat, after) in &o.stats_after {
            if is_dps(stat) {
                let before = self.stat_base.get(stat).copied().unwrap_or(0.0);
                best = best.max((after - before) / whole * 100.0);
            }
        }
        best
    }

    /// The tries to work out over the whole rotation: each gem's most
    /// promising try (`damage_promise`), the `n` gems that promise most
    /// (by candidate and try index), then every gem only the rotation can
    /// judge ([`Candidate::by_rotation`]; a handful) that wasn't among them.
    /// Retired gems and Lineage gems another skill has are left out.
    pub fn rotation_shortlist(&self, n: usize) -> Vec<(usize, usize)> {
        let mut best: Vec<(usize, usize, f64)> = self
            .candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.retired && c.used_by.is_none())
            .filter_map(|(ci, c)| {
                c.tries
                    .iter()
                    .enumerate()
                    .map(|(ti, t)| (ci, ti, self.damage_promise(&t.outcome)))
                    .filter(|(_, _, p)| p.is_finite())
                    .max_by(|a, b| a.2.total_cmp(&b.2))
            })
            .collect();
        best.sort_by(|a, b| b.2.total_cmp(&a.2));
        best.into_iter()
            .enumerate()
            .filter(|(place, (c, ..))| *place < n || self.candidates[*c].by_rotation)
            .map(|(_, (c, t, _))| (c, t))
            .collect()
    }

    /// The rotation's damage per second now (`base`) and with each try
    /// worked out (`found`: candidate, try, rotation DPS): a stat the list
    /// can be ranked by, "Skill rotation DPS". Tries not worked out have
    /// none, so rank below any that gain.
    /// `without`: each current support's place and the rotation's DPS
    /// with it turned off.
    pub fn add_rotation(
        &mut self,
        base: f64,
        found: &[(usize, usize, f64)],
        without: &[(u32, f64)],
    ) {
        if found.is_empty() && without.is_empty() {
            return;
        }
        for &(index, dps) in without {
            if let Some(o) = self
                .supports
                .iter_mut()
                .find(|s| s.index == index)
                .and_then(|s| s.without.as_mut())
            {
                o.stats_after.insert(ROTATION_DPS.to_owned(), dps);
            }
        }
        self.stat_base.insert(ROTATION_DPS.to_owned(), base);
        if !self.stat_list.iter().any(|s| s.stat == ROTATION_DPS) {
            self.stat_list.insert(
                0,
                crate::trader::StatChoice {
                    stat: ROTATION_DPS.to_owned(),
                    label: "Skill rotation DPS".to_owned(),
                },
            );
        }
        for &(c, t, dps) in found {
            if let Some(tr) = self.candidates.get_mut(c).and_then(|c| c.tries.get_mut(t)) {
                tr.outcome.stats_after.insert(ROTATION_DPS.to_owned(), dps);
            }
        }
    }

    /// A stat's label (`Poison DPS`), or its id when PoB gave none.
    pub fn stat_label<'a>(&'a self, stat: &'a str) -> &'a str {
        self.stat_list
            .iter()
            .find(|s| s.stat == stat)
            .map_or(stat, |s| s.label.as_str())
    }

    /// The damage change in percent.
    pub fn dps_pct(&self, o: &Outcome) -> Option<f64> {
        pct(self.build.dps, o.dps_after)
    }

    /// The effective hit pool's change in percent.
    pub fn ehp_pct(&self, o: &Outcome) -> Option<f64> {
        pct(self.build.ehp, o.ehp_after)
    }

    /// A PoB stat's change: in percent of its value now, or the value
    /// itself when it is 0 now.
    pub fn stat_change(&self, o: &Outcome, stat: &str) -> f64 {
        let Some(after) = o.stats_after.get(stat) else {
            return 0.0;
        };
        let before = self.stat_base.get(stat).copied().unwrap_or(0.0);
        if before.abs() > 1e-9 {
            (after / before - 1.0) * 100.0 * before.signum()
        } else {
            *after
        }
    }

    /// The change by `by`, in percent (a stat from nothing: its value).
    pub fn gain(&self, o: &Outcome, by: &RankBy) -> f64 {
        let dps = self.dps_pct(o).unwrap_or(0.0);
        let ehp = self.ehp_pct(o).unwrap_or(0.0);
        match by {
            RankBy::Both => dps + ehp,
            // The support gems list has its rotation numbers of its own
            // (rotate_gems): ranked by the passives list's "Skill
            // rotation", it goes by damage.
            RankBy::Damage | RankBy::Rotation => dps,
            RankBy::Defence => ehp,
            RankBy::Stat(stat) => self.stat_change(o, stat),
        }
    }

    /// What a support the skill has adds now, by `by`: the change from
    /// the build without it to the build with it, in percent.
    pub fn worth(&self, s: &CurrentSupport, by: &RankBy) -> Option<f64> {
        let o = s.without.as_ref()?;
        let back = |before: Option<f64>, now: Option<f64>| pct(before, now);
        Some(match by {
            RankBy::Damage | RankBy::Rotation => back(o.dps_after, self.build.dps).unwrap_or(0.0),
            RankBy::Defence => back(o.ehp_after, self.build.ehp).unwrap_or(0.0),
            RankBy::Both => {
                back(o.dps_after, self.build.dps).unwrap_or(0.0)
                    + back(o.ehp_after, self.build.ehp).unwrap_or(0.0)
            }
            RankBy::Stat(stat) => {
                let now = self.stat_base.get(stat).copied().unwrap_or(0.0);
                match o.stats_after.get(stat) {
                    None => 0.0,
                    Some(&without) if without.abs() > 1e-9 => {
                        (now / without - 1.0) * 100.0 * without.signum()
                    }
                    Some(&without) => now - without,
                }
            }
        })
    }

    /// The support at a place in the gem list.
    pub fn support_at(&self, index: u32) -> Option<&CurrentSupport> {
        self.supports.iter().find(|s| s.index == index)
    }

    /// `in place of Martial Tempo` or `in a new socket`.
    pub fn place_text(&self, target: u32) -> String {
        match self.support_at(target) {
            Some(s) => format!("in place of {}", s.name),
            None => "in a new socket".to_owned(),
        }
    }

    /// A candidate's try at `place` (its best by `by` for `Place::Best`).
    pub fn try_at<'a>(&self, c: &'a Candidate, place: Place, by: &RankBy) -> Option<&'a GemTry> {
        match place {
            Place::Best => c.tries.iter().max_by(|a, b| {
                self.gain(&a.outcome, by)
                    .total_cmp(&self.gain(&b.outcome, by))
            }),
            Place::Replacing(i) => c.tries.iter().find(|t| t.target == i),
            Place::NewSocket => c.tries.iter().find(|t| Some(t.target) == self.new_socket),
        }
    }

    /// `+4.2% DPS`, `+1.3% EHP`, `+45 life`, `+30 ES`, the stat ranked by
    /// first when it's one of PoB's others.
    pub fn changes(&self, o: &Outcome, by: &RankBy) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        let signed_pct = |v: f64| format!("{}{:.1}%", if v >= 0.0 { "+" } else { "-" }, v.abs());
        if let RankBy::Stat(stat) = by
            && o.stats_after.contains_key(stat)
        {
            let change = self.stat_change(o, stat);
            if change.abs() >= 0.05 {
                let label = self.stat_label(stat);
                let had = self.stat_base.get(stat).is_some_and(|v| v.abs() > 1e-9);
                let text = if had {
                    format!("{} {label}", signed_pct(change))
                } else {
                    let sign = if change >= 0.0 { "+" } else { "-" };
                    format!("{sign}{} {label}", dps_number(change.abs()))
                };
                out.push((text, change > 0.0));
            }
        }
        let word = match self.build.dps_stat.as_deref() {
            Some("CombinedAvg" | "AverageDamage") => "damage",
            _ => "DPS",
        };
        if let Some(v) = self.dps_pct(o).filter(|v| v.abs() >= 0.05) {
            out.push((format!("{} {word}", signed_pct(v)), v > 0.0));
        }
        if let Some(v) = self.ehp_pct(o).filter(|v| v.abs() >= 0.05) {
            out.push((format!("{} EHP", signed_pct(v)), v > 0.0));
        }
        let signed = |v: f64| format!("{}{}", if v >= 0.0 { "+" } else { "-" }, thousands(v.abs()));
        let diff = |after: Option<f64>, before: Option<f64>| Some(after? - before?);
        if let Some(v) = diff(o.life_after, self.build.life).filter(|v| v.abs() >= 0.5) {
            out.push((format!("{} life", signed(v)), v > 0.0));
        }
        if let Some(v) =
            diff(o.energy_shield_after, self.build.energy_shield).filter(|v| v.abs() >= 0.5)
        {
            out.push((format!("{} ES", signed(v)), v > 0.0));
        }
        out
    }

    /// `143,455 -> 149,480`, the damage before and after.
    pub fn dps_before_after(&self, o: &Outcome) -> Option<String> {
        Some(format!(
            "{} -> {}",
            dps_number(self.build.dps?),
            dps_number(o.dps_after?)
        ))
    }
}

/// PoB's comparison lines, less those whose change rounds to nothing.
pub fn useful_lines(o: &Outcome) -> impl Iterator<Item = &CalcLine> {
    o.lines.iter().filter(|l| {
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

/// Which gems the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Filter {
    /// Gems above the character's level too.
    pub above_level: bool,
    /// Lineage supports another skill of the build has.
    pub used_elsewhere: bool,
    /// Gems no longer obtainable.
    pub retired: bool,
    /// Gems that make it worse too.
    pub losses: bool,
}

/// The candidates worth listing at `place`, best first by `by`, each with
/// the try shown; ties by name.
pub fn ranked<'a>(
    info: &'a GemsInfo,
    by: &RankBy,
    place: Place,
    filter: Filter,
) -> Vec<(&'a Candidate, &'a GemTry)> {
    let level = info.level.unwrap_or(u32::MAX);
    let mut list: Vec<(&Candidate, &GemTry, f64)> = info
        .candidates
        .iter()
        .filter(|c| filter.above_level || c.level_required.is_none_or(|l| l <= level))
        .filter(|c| filter.used_elsewhere || c.used_by.is_none())
        .filter(|c| filter.retired || !c.retired)
        .filter_map(|c| {
            let t = info.try_at(c, place, by)?;
            let gain = info.gain(&t.outcome, by);
            (filter.losses || gain >= 0.05).then_some((c, t, gain))
        })
        .collect();
    list.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.name.cmp(&b.0.name)));
    list.into_iter().map(|(c, t, _)| (c, t)).collect()
}

/// The supports the skill has, least worth first by `by`: the first is
/// the one to swap out.
pub fn weakest_first<'a>(info: &'a GemsInfo, by: &RankBy) -> Vec<(&'a CurrentSupport, f64)> {
    let mut list: Vec<(&CurrentSupport, f64)> = info
        .supports
        .iter()
        .filter(|s| s.enabled)
        .map(|s| (s, info.worth(s, by).unwrap_or(0.0)))
        .collect();
    list.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.index.cmp(&b.0.index)));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The helper says when a group is an item's (the Support gems tab
    /// then lets nothing be put in); an older answer without the word is
    /// a group of the build's own.
    #[test]
    fn an_items_group_is_read_and_defaults_to_the_builds_own() {
        let item: GemsInfo =
            serde_json::from_value(serde_json::json!({"group": 3, "from_item": true})).unwrap();
        assert!(item.from_item);
        let own: GemsInfo = serde_json::from_value(serde_json::json!({"group": 3})).unwrap();
        assert!(!own.from_item);
    }

    fn outcome(dps: f64) -> Outcome {
        Outcome {
            dps_after: Some(dps),
            ..Default::default()
        }
    }

    fn info() -> GemsInfo {
        serde_json::from_value(serde_json::json!({
            "ok": true,
            "skill": "Pestilent Volley",
            "dps_stat": "FullDPS",
            "dps": 1000.0,
            "ehp": 5000.0,
            "life": 1200.0,
            "group": 3,
            "new_socket": 5,
            "level": 60,
            "supports": [
                {"index": 2, "name": "Martial Tempo", "enabled": true,
                 "without": {"dps_after": 950.0}},
                {"index": 3, "name": "Brutality I", "enabled": true,
                 "without": {"dps_after": 800.0}},
                {"index": 4, "name": "Off One", "enabled": false}
            ],
            "candidates": [
                {"name": "Brutality II", "family": "Brutality", "level_required": 30,
                 "tries": [{"target": 3, "dps_after": 1100.0}]},
                {"name": "Pierce", "level_required": 1,
                 "tries": [{"target": 2, "dps_after": 1020.0},
                           {"target": 3, "dps_after": 850.0},
                           {"target": 5, "dps_after": 1060.0}]},
                {"name": "Pure Brutality", "family": "Brutality", "level_required": 72,
                 "tries": [{"target": 3, "dps_after": 1200.0}]},
                {"name": "Old Bleed", "retired": true,
                 "tries": [{"target": 5, "dps_after": 1400.0}]},
                {"name": "Chain", "used_by": "Lightning Arrow",
                 "tries": [{"target": 5, "dps_after": 1300.0}]},
                {"name": "Worse", "tries": [{"target": 5, "dps_after": 900.0}]}
            ],
            "stat_list": [{"stat": "PoisonDPS", "label": "Poison DPS"}],
            "stat_base": {"PoisonDPS": 0.0}
        }))
        .unwrap()
    }

    #[test]
    fn the_rotation_shortlist_takes_each_gems_best_try_most_promising_first() {
        let i = info();
        // Pure Brutality 1200, Brutality II 1100, Pierce's best 1060,
        // Worse 900; retired and used-elsewhere gems left out.
        assert_eq!(
            i.rotation_shortlist(10),
            vec![(2, 0), (0, 0), (1, 2), (5, 0)]
        );
        assert_eq!(i.rotation_shortlist(2), vec![(2, 0), (0, 0)]);
    }

    /// Viper Strike's damage is told per hit (CombinedAvg, 1,179 on
    /// Ches's build) while Poison DPS is per second (364). A poison gem's
    /// gain on Poison DPS was divided by the per-hit number, so +35% Poison
    /// DPS promised under 11% and lost its place on the shortlist to a gem
    /// adding 15% to the hit (build-math audit: Acute Affliction, +35% to the
    /// rotation, was never worked out). Per-second stats are measured
    /// against per-second stats.
    #[test]
    fn a_per_second_gain_isnt_measured_against_a_per_hit_number() {
        let i: GemsInfo = serde_json::from_value(serde_json::json!({
            "ok": true, "dps": 1179.0, "dps_stat": "CombinedAvg",
            "group": 1, "new_socket": 4,
            "supports": [],
            "candidates": [
                {"name": "Heavy Hit", "tries": [{"target": 2, "dps_after": 1356.0,
                  "stats_after": {"PoisonDPS": 382.0}}]},
                {"name": "Acute Affliction", "tries": [{"target": 2, "dps_after": 1179.0,
                  "stats_after": {"PoisonDPS": 491.0}}]}
            ],
            "stat_list": [{"stat": "PoisonDPS", "label": "Poison DPS"}],
            "stat_base": {"PoisonDPS": 364.0}
        }))
        .unwrap();
        assert_eq!(i.build.dps_stat.as_deref(), Some("CombinedAvg"));
        assert_eq!(i.rotation_shortlist(1), vec![(1, 0)]);
    }

    /// Arakaali's Lust and Culmination go by the Poisons on the enemy and
    /// the Combo, which only the rotation plays out: PoB's own numbers show
    /// no gain, so the shortlist left them out however good they were
    /// (2026-12-24). They're always worked out, after the promising ones.
    #[test]
    fn gems_only_the_rotation_can_judge_are_always_worked_out() {
        let mut i = info();
        i.candidates[5].by_rotation = true;
        assert_eq!(i.rotation_shortlist(2), vec![(2, 0), (0, 0), (5, 0)]);
        // Once, when it promises enough by itself.
        i.candidates[2].by_rotation = true;
        assert_eq!(i.rotation_shortlist(2), vec![(2, 0), (0, 0), (5, 0)]);
    }

    /// A stat the skill has none of yet (Ignite DPS with Brutality's
    /// place emptied) isn't a percent: 40 Ignite DPS from nothing promises
    /// less than +100 Poison DPS on a 1,000 DPS skill (Ches's build: fire
    /// gems in Brutality II's place crowded out Deadly Poison II).
    #[test]
    fn a_stat_from_nothing_promises_by_its_share_of_the_damage() {
        let i: GemsInfo = serde_json::from_value(serde_json::json!({
            "ok": true, "dps": 1000.0, "group": 1, "new_socket": 4,
            "supports": [],
            "candidates": [
                {"name": "Eternal Flame", "tries": [{"target": 3, "dps_after": 990.0,
                  "stats_after": {"IgniteDPS": 40.0, "PoisonDPS": 700.0}}]},
                {"name": "Deadly Poison II", "tries": [{"target": 2, "dps_after": 990.0,
                  "stats_after": {"IgniteDPS": 0.0, "PoisonDPS": 800.0}}]}
            ],
            "stat_list": [{"stat": "PoisonDPS", "label": "Poison DPS"},
                          {"stat": "IgniteDPS", "label": "Ignite DPS"}],
            "stat_base": {"PoisonDPS": 700.0, "IgniteDPS": 0.0}
        }))
        .unwrap();
        assert_eq!(i.rotation_shortlist(1), vec![(1, 0)]);
    }

    #[test]
    fn rotation_dps_becomes_a_stat_to_rank_by() {
        let mut i = info();
        i.add_rotation(400.0, &[(0, 0, 500.0), (1, 2, 380.0)], &[(3, 300.0)]);
        assert_eq!(i.stat_list[0].stat, ROTATION_DPS);
        assert_eq!(i.stat_label(ROTATION_DPS), "Skill rotation DPS");
        let by = RankBy::Stat(ROTATION_DPS.to_owned());
        assert!((i.gain(&i.candidates[0].tries[0].outcome, &by) - 25.0).abs() < 1e-9);
        assert!((i.gain(&i.candidates[1].tries[2].outcome, &by) + 5.0).abs() < 1e-9);
        // Brutality I adds 400/300 - 1 to the rotation.
        let worth = i.worth(&i.supports[1], &by).unwrap();
        assert!((worth - 100.0 / 3.0).abs() < 1e-9, "{worth}");
        // Nothing worked out: no new stat.
        let mut none = info();
        none.add_rotation(400.0, &[], &[]);
        assert!(none.stat_list.iter().all(|s| s.stat != ROTATION_DPS));
    }

    #[test]
    fn the_helpers_answer_is_read() {
        let i = info();
        assert_eq!(i.build.dps, Some(1000.0));
        assert_eq!(i.supports.len(), 3);
        assert_eq!(i.candidates[1].tries[2].target, 5);
        assert_eq!(i.candidates[1].tries[2].outcome.dps_after, Some(1060.0));
    }

    #[test]
    fn empty_stat_maps_may_come_as_lists() {
        let i: GemsInfo = serde_json::from_value(serde_json::json!({
            "stat_base": [],
            "candidates": [{"name": "X", "tries": [{"target": 2, "stats_after": []}]}]
        }))
        .unwrap();
        assert!(i.stat_base.is_empty());
        assert!(i.candidates[0].tries[0].outcome.stats_after.is_empty());
    }

    #[test]
    fn best_place_is_picked_and_filters_hold() {
        let i = info();
        let list = ranked(&i, &RankBy::Damage, Place::Best, Filter::default());
        let names: Vec<_> = list
            .iter()
            .map(|(c, t)| (c.name.as_str(), t.target))
            .collect();
        // Pure Brutality is above level 60; Chain (Lineage) is on another
        // skill; Old Bleed is retired; Worse only loses.
        assert_eq!(names, [("Brutality II", 3), ("Pierce", 5)]);
        let all = Filter {
            above_level: true,
            used_elsewhere: true,
            retired: true,
            losses: true,
        };
        let list = ranked(&i, &RankBy::Damage, Place::Best, all);
        assert_eq!(list.len(), 6);
        assert_eq!(list[0].0.name, "Old Bleed");
        assert_eq!(list[5].0.name, "Worse");
    }

    #[test]
    fn a_chosen_place_shows_only_gems_tried_there() {
        let i = info();
        let all = Filter {
            losses: true,
            ..Default::default()
        };
        let list = ranked(&i, &RankBy::Damage, Place::Replacing(2), all);
        let names: Vec<_> = list.iter().map(|(c, _)| c.name.as_str()).collect();
        assert_eq!(names, ["Pierce"]);
        let list = ranked(&i, &RankBy::Damage, Place::NewSocket, all);
        let names: Vec<_> = list.iter().map(|(c, _)| c.name.as_str()).collect();
        assert_eq!(names, ["Pierce", "Worse"]);
    }

    #[test]
    fn what_each_support_adds() {
        let i = info();
        let weak = weakest_first(&i, &RankBy::Damage);
        assert_eq!(weak.len(), 2);
        assert_eq!(weak[0].0.name, "Martial Tempo");
        assert!((weak[0].1 - (1000.0 / 950.0 - 1.0) * 100.0).abs() < 1e-9);
        assert!((weak[1].1 - 25.0).abs() < 1e-9);
    }

    #[test]
    fn changes_read_as_the_window_shows_them() {
        let i = info();
        let o = Outcome {
            dps_after: Some(1042.0),
            ehp_after: Some(4900.0),
            life_after: Some(1150.0),
            ..Default::default()
        };
        let texts: Vec<_> = i.changes(&o, &RankBy::Damage);
        assert_eq!(
            texts,
            [
                ("+4.2% DPS".to_owned(), true),
                ("-2.0% EHP".to_owned(), false),
                ("-50 life".to_owned(), false),
            ]
        );
        assert_eq!(i.place_text(2), "in place of Martial Tempo");
        assert_eq!(i.place_text(5), "in a new socket");
        assert_eq!(
            i.dps_before_after(&outcome(1042.0)).as_deref(),
            Some("1,000 -> 1,042")
        );
    }

    #[test]
    fn a_stat_from_nothing_ranks_by_its_value() {
        let i = info();
        let mut o = outcome(1000.0);
        o.stats_after.insert("PoisonDPS".into(), 250.0);
        let by = RankBy::Stat("PoisonDPS".into());
        assert_eq!(i.gain(&o, &by), 250.0);
        assert_eq!(i.changes(&o, &by)[0].0, "+250 Poison DPS");
    }
}
