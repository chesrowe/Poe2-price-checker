//! A build against the same build with a search's changes: every stat Path
//! of Building's sidebar lists, now, after and the change.
//!
//! Ches (2026-12-24), of a long search's "+57.8%": "idk if that's EHP vs
//! DPS or what", and "I really want to see the breakdown of all the
//! differences between what you currently have and the optimizers
//! recommendation". A search's score is one number made of one or two; this
//! is everything behind it.
//!
//! The helper gives each side's stats as numbers (its `stat_values`), and
//! they are put side by side here. PoB's own comparison lines (its
//! tooltips') say only the change, not what it was or comes to.

use serde::{Deserialize, Serialize};

use crate::long_search::{Find, LongState};
use crate::optimize::{Numbers, OptimizeRequest, RECOVERY_LABEL, balance_words};
use crate::pob::{dps_number, thousands};

/// One of the sidebar's stats, as the helper gives it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stat {
    /// Which stat it is, the same on both sides.
    pub key: String,
    pub label: String,
    /// As shown (a share already in percent). None: without end (a hit
    /// type the build can't be hurt by), which JSON can't carry.
    pub value: Option<f64>,
    pub decimals: u8,
    /// `%`, `s`, `m` after the number.
    pub suffix: String,
    /// Less of it is better (a cost, a cooldown).
    pub lower: bool,
    /// The sidebar shows it for this build.
    pub shown: bool,
    /// The sidebar's group it's in (damage, attributes, defences...).
    pub group: i32,
}

/// The helper's answer to `stat_values`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StatValues {
    #[serde(default)]
    pub stats: Vec<Stat>,
}

/// A stat that differs between the two.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub label: String,
    /// None: that side doesn't have it.
    pub before: Option<String>,
    pub after: Option<String>,
    pub change: String,
    /// The change is for the better.
    pub good: bool,
    pub group: i32,
}

/// One of the build's skill rotations on both sides.
#[derive(Debug, Clone, PartialEq)]
pub struct RotationRow {
    pub name: String,
    /// Its DPS, or why it couldn't be worked out.
    pub before: Result<f64, String>,
    pub after: Result<f64, String>,
}

/// The whole comparison.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BuildCompare {
    /// The skill the damage is of.
    pub skill: Option<String>,
    pub rows: Vec<Row>,
    /// Stats the sidebar shows that stay the same.
    pub unchanged: usize,
    /// Weapon set 2's skill and its damage, when both sets were searched.
    pub second: Option<(String, Vec<Row>)>,
    pub rotations: Vec<RotationRow>,
}

impl Stat {
    fn text(&self) -> String {
        match self.value {
            None => "no limit".to_owned(),
            Some(v) => format!("{}{}", number(v, self.decimals), self.suffix),
        }
    }
}

/// `12,345.6`, with the sidebar's decimals.
fn number(v: f64, decimals: u8) -> String {
    let text = format!("{:.*}", usize::from(decimals), v.abs());
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    let whole = thousands(whole.parse().unwrap_or(0.0));
    // The sign is told from the rounded text: "-0" isn't one.
    let sign = if v < 0.0 && text.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
        "-"
    } else {
        ""
    };
    if part.is_empty() {
        format!("{sign}{whole}")
    } else {
        format!("{sign}{whole}.{part}")
    }
}

/// The change between two numbers, `+1,234 (+5.6%)`; no share for a stat
/// that is itself in percent (two kinds of percent in one cell mislead) or
/// that starts at nothing, or as good as nothing: an ignite of 0.0003 DPS
/// going to 2.4 read "+829525.4%" (seen on Ches's PC, 2026-12-24). Past
/// ten times over, the two numbers beside it say it better.
fn change(before: f64, after: f64, decimals: u8, suffix: &str) -> String {
    let diff = after - before;
    let sign = if diff > 0.0 { "+" } else { "" };
    let mut out = format!("{sign}{}{suffix}", number(diff, decimals));
    if !suffix.contains('%') && before > 0.0 && after > 0.0 && after / before <= 11.0 {
        out.push_str(&format!(" ({:+.1}%)", (after / before - 1.0) * 100.0));
    }
    out
}

/// The stats that differ, in the sidebar's order, and how many it shows
/// that don't. A stat only one side shows is a difference too: a mana cost
/// gone, an ailment begun.
pub fn rows(before: &[Stat], after: &[Stat]) -> (Vec<Row>, usize) {
    let mut out = Vec::new();
    let mut unchanged = 0;
    // The after side's order for what only it has: both come from one list,
    // so each new stat goes in by its place in it.
    let find = |list: &'_ [Stat], key: &str| list.iter().position(|s| s.key == key);
    let mut keys: Vec<(&str, usize)> = Vec::new();
    for (i, s) in before.iter().enumerate() {
        keys.push((&s.key, i));
    }
    for (i, s) in after.iter().enumerate() {
        if find(before, &s.key).is_none() {
            let at = after[..i]
                .iter()
                .rev()
                .find_map(|p| keys.iter().position(|(k, _)| *k == p.key))
                .map_or(0, |p| p + 1);
            keys.insert(at, (&s.key, i));
        }
    }
    for (key, _) in keys {
        let b = find(before, key).map(|i| &before[i]);
        let a = find(after, key).map(|i| &after[i]);
        let Some(any) = a.or(b) else { continue };
        if !b.is_some_and(|s| s.shown) && !a.is_some_and(|s| s.shown) {
            continue;
        }
        let (was, now) = (b.map(Stat::text), a.map(Stat::text));
        // Nothing on one side and nothing worth showing on the other
        // ("0.0" ignite DPS) isn't a difference to read about.
        let nothing = |s: Option<&Stat>| {
            s.is_none_or(|s| {
                s.value.is_some() && !s.text().bytes().any(|c| (b'1'..=b'9').contains(&c))
            })
        };
        if was == now || nothing(b) && nothing(a) {
            unchanged += 1;
            continue;
        }
        // Missing is nothing; without end is more than any number.
        let value = |s: Option<&Stat>| s.map_or(0.0, |s| s.value.unwrap_or(f64::INFINITY));
        let (vb, va) = (value(b), value(a));
        out.push(Row {
            label: any.label.clone(),
            before: was,
            after: now,
            change: if vb.is_finite() && va.is_finite() {
                change(vb, va, any.decimals, &any.suffix)
            } else {
                String::new()
            },
            good: (va > vb) != any.lower,
            group: any.group,
        });
    }
    (out, unchanged)
}

impl RotationRow {
    /// `+12,345 (+5.6%)` and whether it's for the better; none when a side
    /// couldn't be worked out.
    pub fn change(&self) -> Option<(String, bool)> {
        let (Ok(b), Ok(a)) = (&self.before, &self.after) else {
            return None;
        };
        if b.round() == a.round() {
            return Some(("the same".to_owned(), true));
        }
        Some((change(*b, *a, 0, ""), a > b))
    }
}

/// What a search's score is, in plain words. `label` is the search's goal
/// as it names itself, the slider's place in it.
pub fn score_words(label: &str, ask: &OptimizeRequest) -> String {
    let goal = bare_goal(label);
    let dps = (ask.dps_share() * 100.0).round() as u32;
    let mut text = match (ask.goal.as_str(), dps) {
        ("both", _) => "The score is damage and EHP added, each against your build.".to_owned(),
        (_, 100..) => format!("The score is {goal} alone. EHP isn't in it."),
        (_, 0) => "The score goes by EHP alone.".to_owned(),
        _ => format!(
            "The score is {goal} and EHP made into one number to rank builds by, not a damage \
             number: {dps}% {goal}, {}% EHP. {}",
            100 - dps,
            balance_words(dps, goal)
        ),
    };
    if let Some(seconds) = ask.recovery_counted() {
        text.push_str(&format!(
            " The life you get back in {seconds:.0} seconds counts as EHP."
        ));
    }
    if ask.weapon_sets.is_some() {
        text.push_str(" Both weapon sets are in it.");
    }
    text
}

/// A goal's own name, without what the search's weights add to it (the
/// slider's place, the life recovery counted, or the survival weight of
/// searches from before the slider).
fn bare_goal(label: &str) -> &str {
    let label = label.split(RECOVERY_LABEL).next().unwrap_or(label);
    let label = label
        .strip_prefix("EHP only (")
        .and_then(|l| l.strip_suffix(" not counted)"))
        .unwrap_or(label);
    let label = label.split(", survival ×").next().unwrap_or(label);
    match label.split_once("%, EHP ") {
        Some((goal, _)) => goal.rsplit_once(' ').map_or(goal, |(g, _)| g),
        None => label,
    }
}

/// One of the numbers a search's result is told by at a glance: DPS, EHP.
#[derive(Debug, Clone, PartialEq)]
pub struct Side {
    pub name: String,
    pub before: f64,
    pub after: f64,
    /// Told by how much it moved, not in percent: life a second, which may
    /// start at nothing or at a loss, where a share means nothing.
    pub amount: bool,
}

impl Side {
    /// In percent; none when the build has none of it (nothing to be a
    /// share of), or it isn't told by a share.
    pub fn change(&self) -> Option<f64> {
        (!self.amount && self.before.abs() > 1e-12)
            .then_some((self.after / self.before - 1.0) * 100.0)
    }

    /// `+30.7% Poison DPS`; `Poison DPS 1,234` when it was nothing before.
    /// Life back is `+220 life/s`.
    pub fn text(&self) -> String {
        if self.amount {
            return format!("{:+.0} {}", self.moved(), self.name);
        }
        match self.change() {
            // "-0.0%" is no loss.
            Some(c) if c.abs() < 0.05 => format!("+0.0% {}", self.name),
            Some(c) => format!("{c:+.1}% {}", self.name),
            None => format!("{} {}", self.name, dps_number(self.after)),
        }
    }

    /// How far it moved, whole: "-0" is no loss.
    fn moved(&self) -> f64 {
        (self.after - self.before).round() + 0.0
    }

    pub fn worse(&self) -> bool {
        if self.amount {
            return self.moved() < 0.0;
        }
        self.change().is_some_and(|c| c <= -0.05)
    }
}

/// What a result does to the build's DPS and EHP, each on its own. The
/// score ranks builds, but it's the two weighed into one, and Ches
/// (2026-12-24) couldn't tell what its "+28%" was of: "having 2 numbers
/// there a +x% DPS and +x% EHP would tell you more at a glance". The DPS
/// is named for what it's of (the goal, the skill rotation): a find can
/// add poison DPS and still lower a rotation's.
///
/// `label` is the goal's name, the search's weights in it or not. A goal
/// that is no damage (life, say) comes first, with DPS and EHP after it.
pub fn sides(label: &str, ask: &OptimizeRequest, before: &Numbers, after: &Numbers) -> Vec<Side> {
    let mut out: Vec<Side> = Vec::new();
    let mut add = |name: String, b: Option<f64>, a: Option<f64>| {
        if let (Some(before), Some(after)) = (b, a) {
            out.push(Side {
                name,
                before,
                after,
                amount: false,
            });
        }
    };
    let goal = ask.goal.as_str();
    let bare = bare_goal(label);
    // The goal's own number, unless it's one of the two already, or no
    // number of its own (`both`: the two added).
    let damage = goal == crate::optimize::ROTATION_GOAL
        || ["damage", "dps", "dot"]
            .iter()
            .any(|w| goal.to_lowercase().contains(w));
    let ehp_goal = matches!(goal, "defence" | "both" | "TotalEHP");
    if !ehp_goal {
        let name = match &ask.rotation {
            Some(r) if goal == crate::optimize::ROTATION_GOAL => format!("{} DPS", r.shown_name()),
            _ if bare == "damage" => "DPS".to_owned(),
            _ => bare.to_owned(),
        };
        add(name, Some(before.score), Some(after.score));
    }
    if ehp_goal || !damage {
        add("DPS".into(), before.dps, after.dps);
    }
    add("EHP".into(), before.ehp, after.ehp);
    // Both weapon sets searched: the numbers above are set 1's, and the
    // search may have paid for them with set 2's.
    if let (Some(b), Some(a)) = (&before.set2, &after.set2) {
        add("weapon set 2 DPS".into(), b.dps, a.dps);
    }
    // Only there when the search counted it.
    if let (Some(before), Some(after)) = (before.life_back, after.life_back) {
        out.push(Side {
            name: "life/s".to_owned(),
            before,
            after,
            amount: true,
        });
    }
    out
}

/// [`sides`] of a long search's find.
pub fn find_sides(state: &LongState, find: &Find) -> Vec<Side> {
    match (state.before_of(find), &find.after) {
        (Some(before), Some(after)) => sides(&state.goal_label, &state.ask, &before, after),
        _ => Vec::new(),
    }
}

/// [`sides`] of a long search's best so far. Empty when the numbers aren't
/// known (nothing found yet, or a find from before they were kept).
pub fn best_sides(state: &LongState) -> Vec<Side> {
    let best = state
        .top
        .iter()
        .chain(&state.seed)
        .max_by(|a, b| a.score.total_cmp(&b.score));
    best.map(|f| find_sides(state, f)).unwrap_or_default()
}

/// The main numbers a search kept of the build and of a find, for the
/// tooltip: there at once, with nothing asked of PoB.
pub fn short_rows(label: &str, before: &Numbers, after: &Numbers) -> Vec<Row> {
    let goal = bare_goal(label);
    let mut out = Vec::new();
    let mut add = |name: &str, b: Option<f64>, a: Option<f64>, percent: bool| {
        let (Some(b), Some(a)) = (b, a) else { return };
        let text = |v: f64| {
            if percent {
                format!("{v:.0}%")
            } else {
                dps_number(v)
            }
        };
        out.push(Row {
            label: name.to_owned(),
            before: Some(text(b)),
            after: Some(text(a)),
            change: if text(b) == text(a) {
                "the same".to_owned()
            } else {
                change(b, a, 0, if percent { "%" } else { "" })
            },
            good: a >= b,
            group: 0,
        });
    };
    add(goal, Some(before.score), Some(after.score), false);
    // The skill's own damage, when the goal is another number.
    if before.dps.is_some_and(|d| (d - before.score).abs() > 0.5) {
        add("DPS", before.dps, after.dps, false);
    }
    add("EHP", before.ehp, after.ehp, false);
    add(
        "Life back per second",
        before.life_back,
        after.life_back,
        false,
    );
    add("Life", before.life, after.life, false);
    add(
        "Energy shield",
        before.energy_shield,
        after.energy_shield,
        false,
    );
    for (name, b, a) in [
        ("Fire resistance", before.fire, after.fire),
        ("Cold resistance", before.cold, after.cold),
        ("Lightning resistance", before.lightning, after.lightning),
        ("Chaos resistance", before.chaos, after.chaos),
    ] {
        add(name, b, a, true);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stat(key: &str, value: f64) -> Stat {
        Stat {
            key: key.into(),
            label: key.into(),
            value: Some(value),
            shown: true,
            ..Default::default()
        }
    }

    #[test]
    fn a_change_from_almost_nothing_has_no_share() {
        assert_eq!(change(0.0003, 2.4, 1, ""), "+2.4");
        assert_eq!(change(100.0, 1100.0, 0, ""), "+1,000 (+1000.0%)");
    }

    #[test]
    fn what_differs_is_listed_with_what_it_was() {
        let before = [
            stat("Hit DPS", 1000.0),
            stat("Ignite DPS", 0.02),
            Stat {
                lower: true,
                ..stat("Mana Cost", 20.0)
            },
            stat("Life", 1500.0),
            Stat {
                suffix: "%".into(),
                ..stat("Fire Resist", 75.0)
            },
            Stat {
                shown: false,
                ..stat("Hidden", 1.0)
            },
            stat("Chaos Max Hit", 900.0),
        ];
        let after = [
            stat("Hit DPS", 1250.4),
            stat("Poison DPS", 12_345.0),
            Stat {
                lower: true,
                ..stat("Mana Cost", 25.0)
            },
            stat("Life", 1500.2),
            Stat {
                suffix: "%".into(),
                ..stat("Fire Resist", 60.0)
            },
            Stat {
                shown: false,
                ..stat("Hidden", 2.0)
            },
            Stat {
                value: None,
                ..stat("Chaos Max Hit", 0.0)
            },
        ];
        let (rows, same) = rows(&before, &after);
        let seen: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.label.as_str(),
                    r.before.as_deref().unwrap_or("-"),
                    r.after.as_deref().unwrap_or("-"),
                    r.change.as_str(),
                    r.good,
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("Hit DPS", "1,000", "1,250", "+250 (+25.0%)", true),
                ("Poison DPS", "-", "12,345", "+12,345", true),
                ("Mana Cost", "20", "25", "+5 (+25.0%)", false),
                ("Fire Resist", "75%", "60%", "-15%", false),
                ("Chaos Max Hit", "900", "no limit", "", true),
            ]
        );
        assert_eq!(
            same, 2,
            "life, the same as shown, and no ignite to speak of"
        );
    }

    #[test]
    fn numbers_read_as_the_sidebar_has_them() {
        assert_eq!(number(-1234.56, 1), "-1,234.6");
        assert_eq!(number(-0.01, 1), "0.0");
        assert_eq!(number(0.5, 2), "0.50");
    }

    #[test]
    fn the_score_is_said_in_words() {
        let ask = |goal: &str, balance| OptimizeRequest {
            goal: goal.into(),
            balance,
            ..Default::default()
        };
        assert_eq!(
            score_words("Poison DPS", &ask("PoisonDPS", Some(1.0))),
            "The score is Poison DPS alone. EHP isn't in it."
        );
        let mixed = score_words("Poison DPS 75%, EHP 25%", &ask("PoisonDPS", Some(0.75)));
        assert!(
            mixed.contains("75% Poison DPS, 25% EHP. 1% more Poison DPS counts as much as 3%"),
            "{mixed}"
        );
        assert_eq!(
            score_words(
                "EHP only (Poison DPS not counted)",
                &ask("PoisonDPS", Some(0.0))
            ),
            "The score goes by EHP alone."
        );
        // The life recovery counted is said, and isn't in the goal's name.
        let recovering = OptimizeRequest {
            recovery: Some(10.0),
            ..ask("PoisonDPS", Some(0.75))
        };
        let label = crate::optimize::balance_label("Poison DPS", &recovering);
        assert_eq!(bare_goal(&label), "Poison DPS");
        let words = score_words(&label, &recovering);
        assert!(
            words.ends_with("The life you get back in 10 seconds counts as EHP."),
            "{words}"
        );
        assert_eq!(bare_goal("Poison DPS, survival ×1.5"), "Poison DPS");
        assert_eq!(bare_goal("Poison DPS 75%, EHP 25%"), "Poison DPS");
    }

    /// Life back is told by how much it moved: it can start at a loss.
    #[test]
    fn life_back_is_told_by_the_amount() {
        let numbers = |life_back| Numbers {
            score: 100.0,
            life_back,
            ..Default::default()
        };
        let ask = OptimizeRequest::default();
        let told = |b, a| {
            let sides = sides("damage", &ask, &numbers(b), &numbers(a));
            let last = sides.last().unwrap();
            (last.text(), last.worse())
        };
        assert_eq!(
            told(Some(-3.0), Some(217.0)),
            ("+220 life/s".to_owned(), false)
        );
        assert_eq!(told(Some(5.0), Some(-3.0)), ("-8 life/s".to_owned(), true));
        assert_eq!(told(Some(5.0), Some(4.8)), ("+0 life/s".to_owned(), false));
        // Not counted by the search: not there.
        assert_eq!(told(None, None).0, "+0.0% DPS");
    }

    /// DPS and EHP each by itself, however the score weighs them, the DPS
    /// named for what it's of.
    #[test]
    fn a_result_is_told_by_its_dps_and_its_ehp() {
        let n = |score, dps, ehp| Numbers {
            score,
            dps: Some(dps),
            ehp: Some(ehp),
            ..Default::default()
        };
        let ask = |goal: &str| OptimizeRequest {
            goal: goal.into(),
            balance: Some(0.5),
            ..Default::default()
        };
        let texts = |label: &str, goal: &str, b: &Numbers, a: &Numbers| -> Vec<String> {
            sides(label, &ask(goal), b, a)
                .iter()
                .map(Side::text)
                .collect()
        };
        let (b, a) = (n(360_111.4, 100.0, 26_809.0), n(470_545.1, 90.0, 34_687.0));
        let label = "Poison DPS 50%, EHP 50%";
        assert_eq!(
            texts(label, "PoisonDPS", &b, &a),
            ["+30.7% Poison DPS", "+29.4% EHP"]
        );
        assert!(sides(label, &ask("PoisonDPS"), &a, &b)[1].worse());
        // The goal's score is no damage number here: the skill's DPS is.
        assert_eq!(
            texts("damage and defence", "both", &b, &a),
            ["-10.0% DPS", "+29.4% EHP"]
        );
        assert_eq!(
            texts("Life", "Life", &b, &a),
            ["+30.7% Life", "-10.0% DPS", "+29.4% EHP"]
        );
        assert_eq!(
            texts(
                "damage",
                "damage",
                &n(0.0, 0.0, 10.0),
                &n(1234.0, 1234.0, 10.0)
            ),
            ["DPS 1,234", "+0.0% EHP"]
        );
        let mut rotation = ask(crate::optimize::ROTATION_GOAL);
        rotation.rotation = Some(crate::rotation::Rotation {
            name: "Bossing".into(),
            ..Default::default()
        });
        assert_eq!(
            sides("Skill rotation DPS", &rotation, &b, &a)[0].name,
            "Bossing DPS"
        );
    }

    /// The tooltip's rows come from what a search has always kept, so a
    /// find from before this shows them too.
    #[test]
    fn the_short_version_is_from_the_kept_numbers() {
        let n = |score, dps, ehp| Numbers {
            score,
            dps: Some(dps),
            ehp: Some(ehp),
            fire: Some(75.0),
            ..Default::default()
        };
        let rows = short_rows(
            "Poison DPS 50%, EHP 50%",
            &n(100_000.0, 20_000.0, 9000.0),
            &n(150_000.0, 21_000.0, 8100.0),
        );
        let seen: Vec<_> = rows
            .iter()
            .map(|r| (r.label.as_str(), r.change.as_str(), r.good))
            .collect();
        assert_eq!(
            seen,
            [
                ("Poison DPS", "+50,000 (+50.0%)", true),
                ("DPS", "+1,000 (+5.0%)", true),
                ("EHP", "-900 (-10.0%)", false),
                ("Fire resistance", "the same", true),
            ]
        );
    }
}
