//! The build optimizer: Path of Building (in the `pob-calc` helper)
//! searches the main skill's support gems, its uniques for each slot and
//! the passive tree for the changes that give the most of one goal (the
//! skill's damage, defence, both, or one of PoB's stats such as Poison
//! DPS), keeping attribute requirements met, resistances where they were
//! and, when asked, a share of the other side. Each step takes the change
//! that gains most; the build is left as it was, and the answer is the
//! changes in order, each as the edit that makes it (put in the plan).
//!
//! This module holds the pure parts: what is asked, the answer, and how
//! its numbers read.

use serde::{Deserialize, Serialize};

use crate::pob::{CalcBuild, CalcLine, Change, Edits, dps_number, thousands};
use crate::trader::StatChoice;

/// What to search for, and what to search.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptimizeRequest {
    /// `damage`, `defence`, `both`, or one of PoB's power stats by its id
    /// (`PoisonDPS`, `Armour`...).
    pub goal: String,
    pub gems: bool,
    pub items: bool,
    pub passives: bool,
    /// Passive points to spend.
    pub points: u32,
    /// Allocated passives it may refund to spend elsewhere.
    pub respec: u32,
    /// The share of the other side kept (EHP for a damage goal, damage
    /// for a defence goal), from 0 (no matter) to 1.
    pub keep: f64,
    /// Elemental and chaos resistances may not drop.
    pub keep_resists: bool,
    /// Movement speed may not drop.
    #[serde(default = "yes")]
    pub keep_speed: bool,
    /// Gems and uniques above the character's level are tried too.
    pub higher_level: bool,
    /// Stop after this long, in seconds (0: when nothing gains, or when
    /// stopped).
    pub seconds: u32,
}

impl Default for OptimizeRequest {
    fn default() -> OptimizeRequest {
        OptimizeRequest {
            goal: "damage".into(),
            gems: true,
            items: true,
            passives: true,
            points: 0,
            respec: 0,
            keep: 0.9,
            keep_resists: true,
            keep_speed: true,
            higher_level: false,
            seconds: 0,
        }
    }
}

impl OptimizeRequest {
    /// Whether anything is to be searched.
    pub fn searches_anything(&self) -> bool {
        self.gems || self.items || (self.passives && (self.points > 0 || self.respec > 0))
    }

    /// What `keep` guards for this goal: `EHP`, `DPS`, or none (`both`
    /// weighs the two already).
    pub fn keep_guards(&self) -> Option<&'static str> {
        match self.goal.as_str() {
            "both" => None,
            "defence" => Some("damage"),
            _ => Some("defence (EHP)"),
        }
    }
}

fn yes() -> bool {
    true
}

/// PoB's comparison line as the optimizer shows it: none for a change
/// that rounds to nothing (`+0.0 Ignite DPS (+2611.5%)`), and without a
/// percentage from next to nothing (`+361.7 Total DoT DPS (+123740566.4%)`
/// reads `+361.7 Total DoT DPS`).
pub fn tidy_line(text: &str) -> Option<String> {
    let lead: String = text
        .chars()
        .take_while(|c| matches!(c, '+' | '-' | '.' | ',') || c.is_ascii_digit())
        .filter(|c| *c != ',')
        .collect();
    if let Ok(v) = lead.trim_start_matches('+').parse::<f64>()
        && v.abs() < 0.05
    {
        return None;
    }
    if let Some(open) = text.rfind(" (")
        && let Some(inner) = text[open + 2..].strip_suffix("%)")
        && let Ok(pct) = inner.trim_start_matches('+').parse::<f64>()
        && pct.abs() >= 10_000.0
    {
        return Some(text[..open].to_owned());
    }
    Some(text.to_owned())
}

/// The helper's answer: the goals the build can be searched for, the
/// points it has, and (after a search) where the search ended up.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OptimizeInfo {
    /// PoB's power stats the build has some of, in PoB's order.
    #[serde(default)]
    pub goals: Vec<StatChoice>,
    /// Passive points PoB counts as not yet spent (its count assumes every
    /// quest that gives points is done).
    #[serde(default)]
    pub spare_points: Option<u32>,
    #[serde(default)]
    pub used_points: Option<u32>,
    #[serde(default)]
    pub level: Option<u32>,
    #[serde(default)]
    pub edits: Edits,
    /// The goal searched for (none: only the facts were asked).
    #[serde(default)]
    pub goal: Option<String>,
    #[serde(default)]
    pub before: Option<Numbers>,
    #[serde(default)]
    pub after: Option<Numbers>,
    /// The changes, in the order they are made.
    #[serde(default)]
    pub moves: Vec<Move>,
    /// PoB's comparison lines, the build after against before.
    #[serde(default)]
    pub lines: Vec<CalcLine>,
    /// Calculations PoB ran.
    #[serde(default)]
    pub tried: u64,
    #[serde(default)]
    pub seconds: f64,
    #[serde(default)]
    pub out_of_time: bool,
    /// Stopped by the app before it was done.
    #[serde(default)]
    pub stopped: bool,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(flatten)]
    pub build: CalcBuild,
}

/// A build's numbers, before or after.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Numbers {
    /// The goal's value (for `both`: damage and EHP against the build's,
    /// added: 2 at the start).
    pub score: f64,
    #[serde(default)]
    pub dps: Option<f64>,
    #[serde(default)]
    pub life: Option<f64>,
    #[serde(default)]
    pub energy_shield: Option<f64>,
    #[serde(default)]
    pub ehp: Option<f64>,
    #[serde(default, rename = "FireResist")]
    pub fire: Option<f64>,
    #[serde(default, rename = "ColdResist")]
    pub cold: Option<f64>,
    #[serde(default, rename = "LightningResist")]
    pub lightning: Option<f64>,
    #[serde(default, rename = "ChaosResist")]
    pub chaos: Option<f64>,
}

/// One change the search made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Move {
    /// `gem`, `item`, `passive` or `respec`.
    pub kind: String,
    pub text: String,
    /// The edit that makes it.
    pub change: Change,
    /// What it gained toward the goal (`+4.2%`); a refund loses.
    pub gain: String,
    #[serde(default)]
    pub score_after: f64,
}

impl Move {
    /// The heading its kind goes under.
    pub fn kind_label(&self) -> &'static str {
        match self.kind.as_str() {
            "gem" => "Support gem",
            "item" => "Unique",
            "respec" => "Refund",
            _ => "Passive",
        }
    }
}

impl OptimizeInfo {
    /// The goal's name: `Poison DPS`, `damage`...
    pub fn goal_label(&self, goal: &str) -> String {
        match goal {
            "damage" => "damage".into(),
            "defence" => "defence (EHP)".into(),
            "both" => "damage and defence".into(),
            stat => self
                .goals
                .iter()
                .find(|g| g.stat == stat)
                .map(|g| g.label.clone())
                .unwrap_or_else(|| stat.to_owned()),
        }
    }

    /// The whole gain toward the goal, in percent of where it started.
    pub fn gain_pct(&self) -> Option<f64> {
        let (b, a) = (self.before.as_ref()?, self.after.as_ref()?);
        if b.score.abs() < 1e-12 {
            return None;
        }
        Some((a.score / b.score - 1.0) * 100.0)
    }

    /// `Poison DPS 1,234 to 2,345 (+90.0%)`: the goal's numbers. For
    /// `both`, damage and EHP each.
    pub fn summary(&self) -> Vec<String> {
        let (Some(goal), Some(b), Some(a)) = (&self.goal, &self.before, &self.after) else {
            return Vec::new();
        };
        let pct = |x: f64, y: f64| {
            if x.abs() < 1e-12 {
                String::new()
            } else {
                format!(" ({:+.1}%)", (y / x - 1.0) * 100.0)
            }
        };
        let dps = |n: &Numbers| n.dps.unwrap_or(0.0);
        let ehp = |n: &Numbers| n.ehp.unwrap_or(0.0);
        let dps_line = || {
            format!(
                "Damage {} to {}{}",
                dps_number(dps(b)),
                dps_number(dps(a)),
                pct(dps(b), dps(a))
            )
        };
        let ehp_line = || {
            format!(
                "EHP {} to {}{}",
                thousands(ehp(b)),
                thousands(ehp(a)),
                pct(ehp(b), ehp(a))
            )
        };
        match goal.as_str() {
            "damage" => vec![dps_line(), ehp_line()],
            "defence" => vec![ehp_line(), dps_line()],
            "both" => vec![dps_line(), ehp_line()],
            _ => vec![
                format!(
                    "{} {} to {}{}",
                    self.goal_label(goal),
                    dps_number(b.score),
                    dps_number(a.score),
                    pct(b.score, a.score)
                ),
                dps_line(),
                ehp_line(),
            ],
        }
    }

    /// The edits that make every change, in order.
    pub fn changes(&self) -> Vec<Change> {
        self.moves.iter().map(|m| m.change.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"{
        "ok": true,
        "goals": [{"stat": "PoisonDPS", "label": "Poison DPS"}, {"stat": "Life", "label": "Life"}],
        "spare_points": 3, "used_points": 80, "level": 60,
        "edits": {"undo": 0, "redo": 0, "unsaved": false},
        "goal": "PoisonDPS",
        "before": {"score": 100, "dps": 50, "life": 900, "ehp": 2000, "FireResist": 75},
        "after": {"score": 150, "dps": 60, "life": 900, "ehp": 1900, "FireResist": 75},
        "moves": [
            {"kind": "gem", "text": "Deadly Poison II in place of Brutality I",
             "change": {"kind": "add_gem", "group": 2, "name": "Deadly Poison II", "replace": 3},
             "gain": "+20.0%", "score_after": 120},
            {"kind": "item", "text": "Snakebite in Gloves",
             "change": {"kind": "add_item", "source": "unique", "name": "Snakebite, Assassin's Mitts",
                        "wear": true, "slot": "Gloves"},
             "gain": "+10.0%", "score_after": 132},
            {"kind": "respec", "text": "Refund Hale", "change": {"kind": "dealloc", "node": 7},
             "gain": "-1.0%", "score_after": 130.7},
            {"kind": "passive", "text": "Allocate Toxic (+1 on the way)",
             "change": {"kind": "alloc", "node": 42}, "gain": "+14.8%", "score_after": 150}
        ],
        "lines": [{"text": "+20% Poison DPS", "good": true}],
        "tried": 1234, "seconds": 12.5, "out_of_time": false, "notes": [],
        "skill": "Viper Strike", "dps_stat": "CombinedAvg", "dps": 50
    }"#;

    #[test]
    fn reads_the_helpers_answer() {
        let info: OptimizeInfo = serde_json::from_str(ANSWER).unwrap();
        assert_eq!(info.moves.len(), 4);
        assert_eq!(info.spare_points, Some(3));
        assert_eq!(info.build.skill.as_deref(), Some("Viper Strike"));
        assert_eq!(
            info.changes(),
            vec![
                Change::AddGem {
                    group: 2,
                    name: "Deadly Poison II".into(),
                    replace: Some(3)
                },
                Change::AddItem {
                    item: crate::pob::NewItem::Unique {
                        name: "Snakebite, Assassin's Mitts".into()
                    },
                    wear: true,
                    slot: Some("Gloves".into()),
                },
                Change::Dealloc { node: 7 },
                Change::Alloc {
                    node: 42,
                    attribute: None
                },
            ]
        );
        assert_eq!(info.moves[2].kind_label(), "Refund");
        assert!((info.gain_pct().unwrap() - 50.0).abs() < 1e-9);
    }

    #[test]
    fn sums_up_the_goal_then_damage_and_ehp() {
        let info: OptimizeInfo = serde_json::from_str(ANSWER).unwrap();
        assert_eq!(
            info.summary(),
            vec![
                "Poison DPS 100 to 150 (+50.0%)",
                "Damage 50.0 to 60.0 (+20.0%)",
                "EHP 2,000 to 1,900 (-5.0%)",
            ]
        );
    }

    #[test]
    fn a_percentage_from_next_to_nothing_is_dropped() {
        let t = |s: &str| tidy_line(s);
        assert_eq!(
            t("+361.7 Total DoT DPS (+123740566.4%)").as_deref(),
            Some("+361.7 Total DoT DPS")
        );
        assert_eq!(
            t("+162 Total Life (+29.1%)").as_deref(),
            Some("+162 Total Life (+29.1%)")
        );
        assert_eq!(
            t("-14.5% Movement Speed Modifier").as_deref(),
            Some("-14.5% Movement Speed Modifier")
        );
        assert_eq!(t("+0.0 Ignite DPS (+2611.5%)"), None);
        assert_eq!(t("-0.0 Ignite DPS"), None);
        assert_eq!(t("+1,234 Armour").as_deref(), Some("+1,234 Armour"));
    }

    #[test]
    fn a_dry_answer_has_no_summary() {
        let info: OptimizeInfo = serde_json::from_str(
            r#"{"ok": true, "goals": [], "spare_points": 0, "edits": {"undo":0,"redo":0,"unsaved":false}}"#,
        )
        .unwrap();
        assert!(info.summary().is_empty());
        assert!(info.moves.is_empty());
        assert_eq!(info.gain_pct(), None);
    }

    #[test]
    fn the_request_says_what_keep_guards() {
        let mut r = OptimizeRequest::default();
        assert_eq!(r.keep_guards(), Some("defence (EHP)"));
        r.goal = "defence".into();
        assert_eq!(r.keep_guards(), Some("damage"));
        r.goal = "both".into();
        assert_eq!(r.keep_guards(), None);
        r.gems = false;
        r.items = false;
        assert!(!r.searches_anything());
        r.respec = 2;
        assert!(r.searches_anything());
    }
}
