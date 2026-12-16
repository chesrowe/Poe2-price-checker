//! The next passive points: each passive the build's tree can reach within
//! a few points, with what Path of Building says allocating it (and the
//! passives on the way) gives, ranked per point spent. The numbers come
//! from PoB's own calculation, run in the `pob-calc` helper on the PoB
//! build; nothing is read from the game, and nothing is allocated.
//!
//! This module holds the pure parts: the helper's answer, each passive's
//! changes, and the orders the list can be sorted in.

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
    #[serde(flatten)]
    pub build: CalcBuild,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RankBy {
    /// Damage and effective hit pool, as much of each.
    #[default]
    Both,
    Damage,
    Defence,
}

impl RankBy {
    pub const ALL: [RankBy; 3] = [RankBy::Both, RankBy::Damage, RankBy::Defence];

    pub fn label(self) -> &'static str {
        match self {
            RankBy::Both => "Damage and defence",
            RankBy::Damage => "Damage",
            RankBy::Defence => "Defence",
        }
    }
}

/// A change in percent, when there is a number to compare with.
fn pct(before: Option<f64>, after: Option<f64>) -> Option<f64> {
    let (b, a) = (before?, after?);
    (b > 0.0 && a.is_finite()).then(|| (a / b - 1.0) * 100.0)
}

impl NextPassive {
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

    /// What the list is sorted by: the gain per point spent.
    pub fn rank(&self, build: &CalcBuild, by: RankBy) -> f64 {
        let dps = self.dps_pct(build).unwrap_or(0.0);
        let ehp = self.ehp_pct(build).unwrap_or(0.0);
        let gain = match by {
            RankBy::Both => dps + ehp,
            RankBy::Damage => dps,
            RankBy::Defence => ehp,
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
pub fn ranked<'a>(info: &'a PassivesInfo, by: RankBy, small: bool) -> Vec<&'a NextPassive> {
    let build = &info.build;
    let mut list: Vec<&NextPassive> = info
        .nodes
        .iter()
        .filter(|n| small || n.kind != "Normal")
        .filter(|n| n.does_something(build))
        .collect();
    list.sort_by(|a, b| {
        b.rank(build, by)
            .total_cmp(&a.rank(build, by))
            .then(a.points.cmp(&b.points))
            .then(a.name.cmp(&b.name))
    });
    list
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn gains_are_ranked_per_point_spent() {
        // 6% for 3 points is 2% a point: below 3% for 1.
        let i = info(vec![
            node("Far", "Notable", 3, 106_000.0, 10_000.0),
            node("Near", "Notable", 1, 103_000.0, 10_000.0),
            node("Tough", "Notable", 1, 100_000.0, 10_500.0),
        ]);
        let names = |by| -> Vec<&str> {
            ranked(&i, by, true)
                .iter()
                .map(|n| n.name.as_str())
                .collect()
        };
        assert_eq!(names(RankBy::Damage), ["Near", "Far", "Tough"]);
        // No defence from the others: fewer points first.
        assert_eq!(names(RankBy::Defence), ["Tough", "Near", "Far"]);
        // 5% EHP beats 3% DPS beats 2% a point.
        assert_eq!(names(RankBy::Both), ["Tough", "Near", "Far"]);
    }

    #[test]
    fn passives_that_change_nothing_and_small_ones_on_request_are_left_out() {
        let i = info(vec![
            node("Nothing", "Notable", 1, 100_000.0, 10_000.0),
            node("Small", "Normal", 1, 101_000.0, 10_000.0),
            node("Key", "Keystone", 2, 120_000.0, 9_000.0),
        ]);
        let names: Vec<&str> = ranked(&i, RankBy::Damage, false)
            .iter()
            .map(|n| n.name.as_str())
            .collect();
        assert_eq!(names, ["Key"]);
        let names: Vec<&str> = ranked(&i, RankBy::Damage, true)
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
}
