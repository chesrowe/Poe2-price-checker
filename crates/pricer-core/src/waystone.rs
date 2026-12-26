//! The waystone check (EE2's "map check"): each of a waystone's mods marked
//! as one to avoid or one you want, from two lists of mod templates in the
//! config. Which mods are dangerous depends on the build, so the lists are
//! the player's: the defaults below are a start, and clicking a mod's mark
//! in the panel moves it between them.
//!
//! Mods are matched by their line with each number replaced by `#`
//! (`Monsters fire # additional Projectiles`), the wording `stats.ndjson`
//! uses, so a line the trade site has no stat for is still checked.

use serde::Serialize;

use crate::item::{ModKind, ParsedItem};

/// Mods many builds avoid on a waystone. Checked against guides on
/// 2026-12-12: less recovery and -max resistances are Maxroll's example
/// "bad mods" search, and Exiled Bench (0.5.5) calls -max resistances the
/// suffix most builds can't take; Temporal Chains is named unrunnable on
/// the official forum; penetration and crit chance are ExpCarry's
/// max-hit dangers for low-life and avoidance builds. Every mod is a
/// danger to some build, so these are a start, not a verdict.
pub const AVOID: &[&str] = &[
    "Players have #% less Recovery Rate of Life and Energy Shield",
    "#% maximum Player Resistances",
    "Players are Cursed with Temporal Chains",
    "Players are periodically Cursed with Temporal Chains",
    "Monster Damage Penetrates #% Elemental Resistances",
    "Monsters have #% increased Critical Hit Chance",
];

/// Mods most players are glad of: more rare monsters, where the loot is
/// (Maxroll; Mobalytics calls pack size bait except for experience).
pub const WANT: &[&str] = &["Map has #% increased number of Rare Monsters"];

/// How a waystone mod is marked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mark {
    Avoid,
    Want,
}

impl Mark {
    /// The mark after this one, when its button is clicked: none, avoid,
    /// want, none.
    pub fn next(mark: Option<Mark>) -> Option<Mark> {
        match mark {
            None => Some(Mark::Avoid),
            Some(Mark::Avoid) => Some(Mark::Want),
            Some(Mark::Want) => None,
        }
    }
}

/// One of a waystone's mods and its mark: a mod is avoided (or wanted) as
/// a whole, so a hybrid is marked when any of its lines is listed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    /// The mod's lines, joined with " / ".
    pub text: String,
    /// Each line with its numbers as `#`, as the lists hold them.
    pub templates: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<Mark>,
}

/// A waystone's mods, marked.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    pub rows: Vec<Row>,
}

impl Check {
    /// How many mods have this mark.
    pub fn count(&self, mark: Mark) -> usize {
        self.rows.iter().filter(|r| r.mark == Some(mark)).count()
    }
}

/// The check for an item, if it is a waystone.
pub fn check(item: &ParsedItem, avoid: &[String], want: &[String]) -> Option<Check> {
    let waystone = item.class.as_deref() == Some("Waystones")
        || crate::category::trade_category(item) == Some("map.waystone");
    if !waystone {
        return None;
    }
    let listed = |list: &[String], templates: &[String]| {
        templates.iter().any(|t| list.iter().any(|l| same(l, t)))
    };
    let rows = item
        .mods
        .iter()
        .filter(|m| {
            matches!(
                m.kind,
                // An enchant is an instilled waystone's "Players in Area are
                // 60% Delirious": as much a danger as any other.
                ModKind::Explicit
                    | ModKind::Desecrated
                    | ModKind::Implicit
                    | ModKind::Enchant
                    | ModKind::Fractured
            )
        })
        .filter(|m| !m.lines.is_empty())
        .map(|m| {
            let templates: Vec<String> = m.lines.iter().map(|l| template(&l.text)).collect();
            let mark = if listed(avoid, &templates) {
                Some(Mark::Avoid)
            } else if listed(want, &templates) {
                Some(Mark::Want)
            } else {
                None
            };
            Row {
                text: m
                    .lines
                    .iter()
                    .map(|l| l.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" / "),
                templates,
                mark,
            }
        })
        .collect();
    Some(Check { rows })
}

/// The lists with a mod's lines (`templates`) moved to `mark`'s list, or
/// off both.
pub fn remark(
    avoid: &mut Vec<String>,
    want: &mut Vec<String>,
    templates: &[String],
    mark: Option<Mark>,
) {
    let of_mod = |t: &String| templates.iter().any(|m| same(t, m));
    avoid.retain(|t| !of_mod(t));
    want.retain(|t| !of_mod(t));
    let list = match mark {
        Some(Mark::Avoid) => avoid,
        Some(Mark::Want) => want,
        None => return,
    };
    list.extend(templates.iter().cloned());
}

/// Two templates are one mod: the same words, case and spacing aside.
pub(crate) fn same(a: &str, b: &str) -> bool {
    let words = |s: &str| {
        s.split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>()
    };
    words(a) == words(b)
}

/// A mod line with each number (and its sign) as `#`.
pub fn template(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    for n in crate::numbers::numbers(line) {
        out.push_str(&line[at..n.start]);
        out.push('#');
        at = n.end;
    }
    out.push_str(&line[at..]);
    out.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn rare_map() -> ParsedItem {
        let path = format!(
            "{}/../../fixtures/items/ee2_rare_map.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        crate::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn templates_put_hashes_where_the_numbers_were() {
        assert_eq!(
            template("Monsters fire 2 additional Projectiles"),
            "Monsters fire # additional Projectiles"
        );
        assert_eq!(
            template("+26% to Monster Critical Damage Bonus"),
            "#% to Monster Critical Damage Bonus"
        );
    }

    #[test]
    fn the_default_lists_mark_the_recorded_waystone() {
        let check = check(&rare_map(), &owned(AVOID), &owned(WANT)).unwrap();
        let avoided: Vec<&str> = check
            .rows
            .iter()
            .filter(|r| r.mark == Some(Mark::Avoid))
            .map(|r| r.text.as_str())
            .collect();
        assert_eq!(
            avoided,
            [
                "Monsters have 293% increased Critical Hit Chance / +26% to Monster Critical Damage Bonus"
            ],
            "the crit hybrid is avoided as a whole"
        );
        assert_eq!(check.rows.len(), 4, "one row a mod");
        assert_eq!(check.count(Mark::Want), 0);
    }

    #[test]
    fn a_negative_resistance_line_matches_its_template() {
        assert_eq!(
            template("-10% maximum Player Resistances"),
            "#% maximum Player Resistances"
        );
    }

    #[test]
    fn every_default_is_a_stat_ee2_knows() {
        let index = crate::stats::index();
        for t in AVOID.iter().chain(WANT) {
            assert!(index.has_reference(t), "{t:?} isn't in stats.ndjson");
        }
    }

    #[test]
    fn remarking_moves_a_mod_between_the_lists() {
        let (mut avoid, mut want) = (owned(AVOID), owned(WANT));
        let crit = owned(&[
            "Monsters have #% increased Critical Hit Chance",
            "#% to Monster Critical Damage Bonus",
        ]);
        remark(&mut avoid, &mut want, &crit, Some(Mark::Want));
        assert!(crit.iter().all(|t| !avoid.contains(t) && want.contains(t)));
        remark(&mut avoid, &mut want, &crit, None);
        assert!(crit.iter().all(|t| !avoid.contains(t) && !want.contains(t)));
        assert_eq!(Mark::next(None), Some(Mark::Avoid));
        assert_eq!(Mark::next(Some(Mark::Want)), None);
    }

    #[test]
    fn other_items_have_no_check() {
        let path = format!(
            "{}/../../fixtures/items/ee2_rare_item.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        let bow = crate::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(check(&bow, &owned(AVOID), &owned(WANT)), None);
    }
}
