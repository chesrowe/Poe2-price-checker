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
    #[serde(flatten)]
    pub build: CalcBuild,
}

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
             (check PoB's Calcs tab).",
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
            other => node.rank(&self.build, other),
        }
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
        out.extend(node.changes(&self.build));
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
}

impl RankBy {
    pub const MAIN: [RankBy; 3] = [RankBy::Both, RankBy::Damage, RankBy::Defence];

    pub fn label(&self) -> &str {
        match self {
            RankBy::Both => "Damage and defence",
            RankBy::Damage => "Damage",
            RankBy::Defence => "Defence",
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
            stat => RankBy::Stat(stat.to_owned()),
        }
    }

    /// The word `parse` reads back.
    pub fn word(&self) -> &str {
        match self {
            RankBy::Both => "both",
            RankBy::Damage => "damage",
            RankBy::Defence => "defence",
            RankBy::Stat(stat) => stat,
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

    /// What the list is sorted by: the gain per point spent (a PoB stat's
    /// needs the [`PassivesInfo`]: `PassivesInfo::rank`).
    pub fn rank(&self, build: &CalcBuild, by: &RankBy) -> f64 {
        let dps = self.dps_pct(build).unwrap_or(0.0);
        let ehp = self.ehp_pct(build).unwrap_or(0.0);
        let gain = match by {
            RankBy::Both => dps + ehp,
            RankBy::Damage => dps,
            RankBy::Defence => ehp,
            RankBy::Stat(_) => 0.0,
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
            _ => n.does_something(build),
        })
        // Only gains by what it's ranked by: a passive that only costs
        // damage isn't a next point.
        .filter(|n| info.rank(n, by) > 0.0)
        .collect();
    list.sort_by(|a, b| {
        info.rank(b, by)
            .total_cmp(&info.rank(a, by))
            .then(a.points.cmp(&b.points))
            .then(a.name.cmp(&b.name))
    });
    list
}

/// The game's passive tree key by default (`passive_tree_key`).
pub const DEFAULT_TREE_KEY: &str = "P";

/// The Windows virtual-key code of a key named in `passive_tree_key`: a
/// letter, a digit or F1 to F24, in any case; `None` for anything else
/// (empty: the window doesn't follow the tree).
pub fn key_code(name: &str) -> Option<u16> {
    let name = name.trim().to_ascii_uppercase();
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_uppercase() || c.is_ascii_digit() => Some(c as u16),
        (Some('F'), Some(_)) => {
            let n: u16 = name[1..].parse().ok()?;
            (1..=24).contains(&n).then(|| 0x70 + n - 1)
        }
        _ => None,
    }
}

/// Follows whether the game's passive tree is open, from the keys alone
/// (nothing is read from the game): its key, pressed while the game is in
/// front, opens and closes it; Esc closes it; leaving the game for another
/// program closes it. While the chat box is open (Enter opens it; Enter or
/// Esc closes it), the key is typing, not the tree. A tree closed another
/// way (its X) is missed until the key is pressed again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeWatch {
    pub open: bool,
    chat: bool,
    key_was: bool,
    esc_was: bool,
    enter_was: bool,
}

/// What the keys and windows are at one look.
#[derive(Debug, Clone, Copy, Default)]
pub struct Keys {
    /// The game is the window in front.
    pub game_in_front: bool,
    /// One of this program's windows is (the Next passives window itself).
    pub ours_in_front: bool,
    pub key: bool,
    pub esc: bool,
    pub enter: bool,
}

impl TreeWatch {
    /// One look at the keys: whether the tree is open now.
    pub fn step(&mut self, k: Keys) -> bool {
        let pressed = |now: bool, was: &mut bool| {
            let edge = now && !*was;
            *was = now;
            edge
        };
        let key = pressed(k.key, &mut self.key_was);
        let esc = pressed(k.esc, &mut self.esc_was);
        let enter = pressed(k.enter, &mut self.enter_was);
        if !k.game_in_front {
            if !k.ours_in_front {
                self.open = false;
                self.chat = false;
            }
            return self.open;
        }
        if esc {
            self.open = false;
            self.chat = false;
        } else if enter {
            self.chat = !self.chat;
        } else if key && !self.chat {
            self.open = !self.open;
        }
        self.open
    }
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

    fn game(key: bool, esc: bool, enter: bool) -> Keys {
        Keys {
            game_in_front: true,
            ours_in_front: false,
            key,
            esc,
            enter,
        }
    }

    #[test]
    fn tree_keys_are_named_plainly() {
        assert_eq!(key_code("P"), Some(0x50));
        assert_eq!(key_code(" p "), Some(0x50));
        assert_eq!(key_code("7"), Some(0x37));
        assert_eq!(key_code("F1"), Some(0x70));
        assert_eq!(key_code("f12"), Some(0x7B));
        assert_eq!(key_code(""), None);
        assert_eq!(key_code("F25"), None);
        assert_eq!(key_code("Ctrl+P"), None);
    }

    #[test]
    fn the_tree_key_opens_and_closes_the_window_while_the_game_is_in_front() {
        let mut w = TreeWatch::default();
        assert!(w.step(game(true, false, false)));
        // Held down: one press.
        assert!(w.step(game(true, false, false)));
        assert!(w.step(game(false, false, false)));
        assert!(!w.step(game(true, false, false)));
        assert!(!w.step(game(false, false, false)));
        // Pressed in another program: nothing.
        let elsewhere = Keys {
            key: true,
            ..Keys::default()
        };
        assert!(!w.step(elsewhere));
    }

    #[test]
    fn esc_or_leaving_the_game_closes_it_but_our_window_keeps_it() {
        let mut w = TreeWatch::default();
        w.step(game(true, false, false));
        w.step(game(false, false, false));
        let ours = Keys {
            ours_in_front: true,
            ..Keys::default()
        };
        assert!(w.step(ours));
        assert!(!w.step(game(false, true, false)));
        w.step(game(false, false, false));
        w.step(game(true, false, false));
        assert!(!w.step(Keys::default()));
    }

    #[test]
    fn typing_in_the_chat_box_leaves_the_tree_alone() {
        let mut w = TreeWatch::default();
        w.step(game(false, false, true));
        assert!(!w.step(game(true, false, false)));
        w.step(game(false, false, false));
        // Enter sends the line and closes the chat box.
        w.step(game(false, false, true));
        w.step(game(false, false, false));
        assert!(w.step(game(true, false, false)));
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
