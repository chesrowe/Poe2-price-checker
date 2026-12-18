//! Mapping a parsed item's mod lines to trade stats.
//!
//! For each mod, each line is tried alone, then joined with the next one and
//! two (some stats span lines, EE2's `linesToStatStrings`). A line becomes a
//! template by replacing its numbers with `#`; when that finds nothing, some
//! numbers are kept as written (`... for 3 seconds`), as EE2's placeholder
//! combinations do, and as a last try the line as it is. Lines no stat takes
//! are reported, never dropped.

use serde::Serialize;

use crate::item::{Affix, ModKind, ParsedItem, ParsedMod, Roll};
use crate::numbers::numbers;
use crate::stats::{self, Matcher, Stat};

/// A mod line, or lines, matched to a stat.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MatchedStat {
    /// The line(s) as the item shows them.
    pub text: String,
    /// The stat's canonical template, e.g. `#% increased Armour`.
    pub reference: String,
    pub kind: ModKind,
    /// Which of the item's mods it came from.
    pub mod_index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub affix: Option<Affix>,
    /// Trade ids for this mod's kind; empty when the trade site has none.
    pub trade_ids: Vec<String>,
    /// The value in the stat's own terms (negated for "reduced" wordings),
    /// the mean when the line holds two numbers (`Adds 5 to 82`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// The roll range in the stat's own terms, when the copy gave one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<(f64, f64)>,
    pub better: i8,
    pub dp: bool,
    /// Filtered by a named option, which needs the live stat list.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub option: bool,
    /// The option the line names (Blink in "+2 to Level of all Blink
    /// Skills"), when it is filtered by one: not the roll, which is `value`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choice: Option<i64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub inverted: bool,
    /// For a stat summed from several mods (`query`'s `sum_repeats`), each
    /// mod's share; empty for a stat of one mod.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
}

/// One mod's share of a stat summed from several mods.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Part {
    /// The line as the item shows it.
    pub text: String,
    pub mod_index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<u32>,
    pub value: f64,
}

/// A line no stat matched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnmatchedLine {
    pub text: String,
    pub kind: ModKind,
    pub mod_index: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Matched {
    pub stats: Vec<MatchedStat>,
    pub unmatched: Vec<UnmatchedLine>,
}

/// The most lines one stat spans.
const MAX_JOINED_LINES: usize = 3;
/// Beyond this many numbers in a line, only all-`#` and the line as written are tried.
const MAX_COMBINATION_NUMBERS: usize = 4;

/// Matches every mod line of an item.
pub fn match_item(item: &ParsedItem) -> Matched {
    match_mods_of(&item.mods, item.class.as_deref() == Some("Relics"))
}

/// Matches every line of these mods (an item's, or a listing's).
pub fn match_mods(mods: &[ParsedMod]) -> Matched {
    match_mods_of(mods, false)
}

/// The trade ids a stat has for a mod of `kind`: a relic's mods are the
/// trade site's `sanctum.` stats, whatever kind the copy marks them (EE2
/// files them under `sanctum` alone). Read as explicits, a relic's mods
/// had no ids and its search was category and rarity only (audit
/// 2026-12-18).
fn ids_of(stat: &Stat, kind: ModKind, relic: bool) -> &[String] {
    if relic && let Some(ids) = stat.trade_ids.get("sanctum") {
        return ids;
    }
    stat.ids_for(kind)
}

fn match_mods_of(mods: &[ParsedMod], relic: bool) -> Matched {
    let index = stats::index();
    let mut out = Matched::default();
    for (mod_index, m) in mods.iter().enumerate() {
        let mut start = 0;
        while start < m.lines.len() {
            // The longest run of lines from `start` that is a stat: a stat
            // the game writes on two lines is that stat, even when its first
            // line alone is another ("#% increased Rarity of Items found" /
            // "Your other Modifiers to Rarity ... do not apply").
            let found = (start..(start + MAX_JOINED_LINES).min(m.lines.len()))
                .rev()
                .find_map(|end| {
                    let lines = &m.lines[start..=end];
                    let text = lines
                        .iter()
                        .map(|l| l.text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let rolls: Vec<Roll> =
                        lines.iter().flat_map(|l| l.rolls.iter().copied()).collect();
                    find(index, &text, &rolls, m.kind, relic).map(|found| (end, text, found))
                });
            match found {
                Some((end, text, found)) => {
                    out.stats
                        .push(found.into_matched(text, m.kind, mod_index, m.tier, m.affix, relic));
                    start = end + 1;
                }
                None => {
                    out.unmatched.push(UnmatchedLine {
                        text: m.lines[start].text.clone(),
                        kind: m.kind,
                        mod_index,
                    });
                    start += 1;
                }
            }
        }
    }
    out
}

struct Found<'a> {
    stat: &'a Stat,
    matcher: &'a Matcher,
    /// The rolls that stood in for `#`, in order.
    values: Vec<Roll>,
}

impl Found<'_> {
    fn into_matched(
        self,
        text: String,
        kind: ModKind,
        mod_index: usize,
        tier: Option<u32>,
        affix: Option<Affix>,
        relic: bool,
    ) -> MatchedStat {
        let sign = if self.matcher.negate { -1.0 } else { 1.0 };
        let (value, range) = if self.values.is_empty() {
            (self.matcher.value.map(|v| v * sign), None)
        } else {
            let n = self.values.len() as f64;
            let value = self.values.iter().map(|r| r.value).sum::<f64>() / n * sign;
            let range = self
                .values
                .iter()
                .map(|r| r.min.zip(r.max))
                .collect::<Option<Vec<_>>>()
                .map(|bounds| {
                    let lo = bounds.iter().map(|b| b.0).sum::<f64>() / n * sign;
                    let hi = bounds.iter().map(|b| b.1).sum::<f64>() / n * sign;
                    (lo.min(hi), lo.max(hi))
                });
            (Some(value), range)
        };
        let dp = self.stat.dp || self.values.iter().any(|r| r.value.fract() != 0.0);
        MatchedStat {
            text,
            reference: self.stat.reference.clone(),
            kind,
            mod_index,
            tier,
            affix,
            trade_ids: ids_of(self.stat, kind, relic).to_vec(),
            value,
            range,
            better: self.stat.better,
            dp,
            option: self.stat.option,
            choice: self
                .matcher
                .value
                .filter(|_| self.stat.option)
                .map(|v| v as i64),
            inverted: self.stat.inverted,
            parts: Vec::new(),
        }
    }
}

/// The stat a line (or joined lines) is, trying templates from most `#` to none.
fn find<'a>(
    index: &'a stats::StatIndex,
    text: &str,
    rolls: &[Roll],
    kind: ModKind,
    relic: bool,
) -> Option<Found<'a>> {
    let found = numbers(text);
    // Rolls line up with the numbers in the text; if they somehow don't, use
    // the numbers alone.
    let rolls: Vec<Roll> = if rolls.len() == found.len() {
        rolls.to_vec()
    } else {
        found
            .iter()
            .map(|n| Roll {
                value: n.value,
                min: None,
                max: None,
            })
            .collect()
    };
    for kept in literal_sets(found.len()) {
        for sign_in_text in [false, true] {
            let mut template = String::with_capacity(text.len());
            let mut values = Vec::new();
            let mut at = 0;
            for (i, n) in found.iter().enumerate() {
                if kept.contains(&i) {
                    continue;
                }
                // A sign kept in the text (`-#%`, `+#`) leaves the value unsigned.
                let signed = matches!(text.as_bytes()[n.start], b'+' | b'-');
                let start = if sign_in_text && signed {
                    n.start + 1
                } else {
                    n.start
                };
                template.push_str(&text[at..start]);
                template.push('#');
                at = n.end;
                let mut roll = rolls[i];
                if sign_in_text && signed && text.as_bytes()[n.start] == b'-' {
                    roll = Roll {
                        value: -roll.value,
                        min: roll.max.map(|v| -v),
                        max: roll.min.map(|v| -v),
                    };
                }
                values.push(roll);
            }
            template.push_str(&text[at..]);
            // A literal number kept with its `+` ("+1 to Armour per
            // Strength"): EE2's matcher has it without ("1 to Armour per
            // Strength"), so that form is tried too. Without it such a line
            // never matched (audit 2026-12-18).
            let unsigned = template
                .strip_prefix('+')
                .filter(|t| t.starts_with(|c: char| c.is_ascii_digit()))
                .map(str::to_owned);
            let found_stat = best(index, &template, kind, relic).or_else(|| {
                unsigned
                    .as_deref()
                    .and_then(|t| best(index, t, kind, relic))
            });
            if let Some((stat, matcher)) = found_stat {
                return Some(Found {
                    stat,
                    matcher,
                    values,
                });
            }
            if !found
                .iter()
                .any(|n| matches!(text.as_bytes()[n.start], b'+' | b'-'))
            {
                break; // no sign to keep: the second form is the same
            }
        }
    }
    None
}

/// Of the stats a template could be, the one with trade ids for this kind of
/// mod and a number to filter on, else the first.
fn best<'a>(
    index: &'a stats::StatIndex,
    template: &str,
    kind: ModKind,
    relic: bool,
) -> Option<(&'a Stat, &'a Matcher)> {
    let candidates: Vec<_> = index.lookup(template).collect();
    let score =
        |(stat, _): &(&Stat, &Matcher)| (!ids_of(stat, kind, relic).is_empty(), !stat.option);
    candidates
        .iter()
        .copied()
        .max_by_key(|c| score(c))
        .filter(|_| !candidates.is_empty())
        .map(|best| {
            // max_by_key keeps the last of equals; prefer the first in file order.
            candidates
                .iter()
                .copied()
                .find(|c| score(c) == score(&best))
                .unwrap_or(best)
        })
}

/// Which numbers to keep as written, in the order to try: none kept first,
/// then one, two... and last all of them (the line exactly as written).
fn literal_sets(n: usize) -> Vec<Vec<usize>> {
    if n > MAX_COMBINATION_NUMBERS {
        return vec![Vec::new(), (0..n).collect()];
    }
    let mut sets: Vec<Vec<usize>> = (0u32..(1 << n))
        .map(|mask| (0..n).filter(|i| mask & (1 << i) != 0).collect())
        .collect();
    sets.sort_by_key(|s| s.len());
    sets
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn rare(mods: &str) -> ParsedItem {
        parse(&format!(
            "Item Class: Bows\nRarity: Rare\nX\nRider Bow\n--------\n{mods}"
        ))
        .unwrap()
    }

    fn one(mods: &str) -> MatchedStat {
        let matched = match_item(&rare(mods));
        assert!(matched.unmatched.is_empty(), "{:?}", matched.unmatched);
        matched.stats.into_iter().next().expect("a stat")
    }

    /// Audit (2026-12-18): a stat written with a literal `+1` ("+1 to
    /// Armour per Strength", EE2's matcher "1 to Armour per Strength")
    /// never matched: the `+` stayed in the line kept as written.
    #[test]
    fn a_literal_plus_one_matches() {
        let s = one("{ Prefix Modifier \"a\" }\n+1 to Armour per Strength");
        assert_eq!(s.reference, "+1 to Armour per Strength");
        assert!(
            s.trade_ids.iter().any(|i| i == "explicit.stat_1291132817"),
            "{s:?}"
        );
    }

    /// Audit (2026-12-18): a relic's mods are the site's `sanctum.`
    /// stats; read as explicits they had no ids at all.
    #[test]
    fn a_relics_mods_get_the_sites_sanctum_ids() {
        let relic = parse(
            "Item Class: Relics\nRarity: Magic\nAmphora Relic of Aegis\n--------\n\
             Item Level: 80\n--------\n{ Suffix Modifier \"of Aegis\" }\n+60 Resolve Aegis\n",
        )
        .unwrap();
        let m = match_item(&relic);
        assert!(m.unmatched.is_empty(), "{:?}", m.unmatched);
        assert_eq!(m.stats[0].trade_ids, ["sanctum.stat_2410906123"]);
    }

    #[test]
    fn a_plain_stat_with_its_range() {
        let s = one(
            "{ Suffix Modifier \"of Radiance\" (Tier: 1) — Attack }\n+57(41-60) to Accuracy Rating",
        );
        assert_eq!(s.reference, "# to Accuracy Rating");
        assert_eq!(
            (s.value, s.range, s.tier, s.affix),
            (Some(57.0), Some((41.0, 60.0)), Some(1), Some(Affix::Suffix))
        );
        assert_eq!(
            s.trade_ids,
            ["explicit.stat_691932474", "explicit.stat_803737631"]
        );
    }

    #[test]
    fn two_numbers_average() {
        let s = one(
            "{ Prefix Modifier \"Shocking\" (Tier: 4) }\nAdds 5(1-5) to 82(62-89) Lightning Damage",
        );
        assert_eq!(s.reference, "Adds # to # Lightning Damage");
        assert_eq!((s.value, s.range), (Some(43.5), Some((31.5, 47.0))));
    }

    #[test]
    fn a_two_line_stat_beats_its_first_line_alone() {
        // Gravebind Rope Cuffs' mod: its first line alone is the ordinary
        // rarity stat, whose ids the unique's listings don't carry (a live
        // search with its filter on found none of them, 2026-12-14).
        let s = one(
            "{ Unique Modifier }\n20(15-25)% increased Rarity of Items found\nYour other Modifiers to Rarity of Items found do not apply",
        );
        assert_eq!(
            s.trade_ids,
            ["explicit.stat_1602191394", "explicit.stat_2261942307"]
        );
        assert_eq!((s.value, s.range), (Some(20.0), Some((15.0, 25.0))));
        // A one-line rarity mod is still the ordinary stat.
        let s = one("{ Suffix Modifier \"x\" }\n20(15-25)% increased Rarity of Items found");
        assert_eq!(s.trade_ids[0], "explicit.stat_3917489142");
    }

    #[test]
    fn a_reduced_wording_is_negated() {
        let s = one("{ Suffix Modifier \"x\" }\n10(8-12)% reduced Accuracy Rating");
        assert_eq!(s.reference, "#% increased Accuracy Rating");
        assert_eq!((s.value, s.range), (Some(-10.0), Some((-12.0, -8.0))));
    }

    #[test]
    fn a_number_kept_as_written() {
        let s = one(
            "{ Suffix Modifier \"x\" }\n25(20-25)% chance to gain Onslaught for 3 seconds when you kill an\nenemy affected by Abyssal Wasting",
        );
        assert!(
            s.reference
                .starts_with("#% chance to gain Onslaught for 3 seconds"),
            "{}",
            s.reference
        );
        assert_eq!(s.value, Some(25.0));
    }

    #[test]
    fn a_line_with_no_number_takes_the_wording_s_value() {
        let s = one("{ Suffix Modifier \"x\" }\nBlind Enemies on Hit");
        assert_eq!(s.value, Some(100.0));
    }

    #[test]
    fn kinds_pick_their_own_ids() {
        let s = one(
            "{ Fractured Suffix Modifier \"of the Ice\" (Tier: 2) }\n+37(36-40)% to Cold Resistance",
        );
        assert!(
            s.trade_ids.iter().all(|id| id.starts_with("fractured.")),
            "{:?}",
            s.trade_ids
        );
        let s = one("18% increased Physical Damage (rune)");
        assert!(
            s.trade_ids.iter().all(|id| id.starts_with("rune.")),
            "{:?}",
            s.trade_ids
        );
    }

    #[test]
    fn decimals_are_marked() {
        let s = one("{ Suffix Modifier \"x\" }\n+3.45(3.11-3.8)% to Critical Hit Chance");
        assert!(s.dp);
        assert_eq!(s.value, Some(3.45));
    }

    #[test]
    fn unknown_lines_are_reported_not_dropped() {
        let matched = match_item(&rare(
            "{ Prefix Modifier \"x\" }\nGrants the wearer the power of flight\n+57(41-60) to Accuracy Rating",
        ));
        assert_eq!(matched.stats.len(), 1);
        assert_eq!(
            matched.unmatched[0].text,
            "Grants the wearer the power of flight"
        );
    }

    #[test]
    fn literal_sets_go_from_none_kept_to_all() {
        assert_eq!(literal_sets(0), [Vec::<usize>::new()]);
        assert_eq!(literal_sets(2), [vec![], vec![0], vec![1], vec![0, 1]]);
        assert_eq!(literal_sets(6).len(), 2);
    }
}
