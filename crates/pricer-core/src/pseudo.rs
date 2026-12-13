//! Pseudo stats: the trade site's totals over an item's mods ("+#% total
//! Elemental Resistance"), searched in place of the mods they add up, so an
//! item with 30% fire and 30% cold resistance finds one with 60% fire.
//!
//! The rules follow EE2's `filters/pseudo/index.ts`: each pseudo sums some
//! stats (by their template), some counted more than once ("to all Elemental
//! Resistances" is three resistances). Simplified from EE2: the summed stats
//! stay in the plan, turned off, rather than leaving it. EE2's pruning of
//! the attribute and single-resistance groups isn't needed: there are no
//! single-resistance totals here, and the attribute totals start off. Pure: no I/O.

use crate::item::ModKind;
use crate::matching::MatchedStat;

/// One pseudo stat and what it adds up.
#[derive(Debug, PartialEq)]
pub struct Rule {
    /// The trade site's id.
    pub id: &'static str,
    /// Its text, `#` for the total.
    pub text: &'static str,
    /// The stats it sums (templates as `stats.ndjson` writes them), each with
    /// how many times it counts.
    pub parts: &'static [(&'static str, f64)],
    /// A stat the item must have for the total to mean anything (life:
    /// strength alone doesn't make a life roll).
    pub required: Option<&'static str>,
    /// Whether the search starts with it on (EE2's `disabled: false`): the
    /// elemental and chaos resistance and life totals. Mana and the
    /// attributes are listed but off.
    pub on: bool,
}

const FIRE: &str = "#% to Fire Resistance";
const COLD: &str = "#% to Cold Resistance";
const LIGHTNING: &str = "#% to Lightning Resistance";
const CHAOS: &str = "#% to Chaos Resistance";
const ALL_RES: &str = "#% to All Resistances";
const ALL_ELE: &str = "#% to all Elemental Resistances";
const FIRE_COLD: &str = "#% to Fire and Cold Resistances";
const FIRE_LIGHTNING: &str = "#% to Fire and Lightning Resistances";
const COLD_LIGHTNING: &str = "#% to Cold and Lightning Resistances";
const FIRE_CHAOS: &str = "#% to Fire and Chaos Resistances";
const COLD_CHAOS: &str = "#% to Cold and Chaos Resistances";
const LIGHTNING_CHAOS: &str = "#% to Lightning and Chaos Resistances";
const STR: &str = "# to Strength";
const DEX: &str = "# to Dexterity";
const INT: &str = "# to Intelligence";
const ALL_ATTR: &str = "# to all Attributes";
const STR_DEX: &str = "# to Strength and Dexterity";
const STR_INT: &str = "# to Strength and Intelligence";
const DEX_INT: &str = "# to Dexterity and Intelligence";
const LIFE: &str = "# to maximum Life";
const MANA: &str = "# to maximum Mana";
const CHAOS_TOTAL: &str = "pseudo.pseudo_total_chaos_resistance";

/// The stats "vs yours" adds up to compare an item with the one worn
/// ([`crate::pob`]), each from the stats that give it: a pair of
/// resistances counts for both, all resistances for each.
pub const COMPARED: &[(&str, &[(&str, f64)])] = &[
    ("life", &[(LIFE, 1.0)]),
    ("mana", &[(MANA, 1.0)]),
    (
        "fire res",
        &[
            (FIRE, 1.0),
            (ALL_ELE, 1.0),
            (ALL_RES, 1.0),
            (FIRE_COLD, 1.0),
            (FIRE_LIGHTNING, 1.0),
            (FIRE_CHAOS, 1.0),
        ],
    ),
    (
        "cold res",
        &[
            (COLD, 1.0),
            (ALL_ELE, 1.0),
            (ALL_RES, 1.0),
            (FIRE_COLD, 1.0),
            (COLD_LIGHTNING, 1.0),
            (COLD_CHAOS, 1.0),
        ],
    ),
    (
        "lightning res",
        &[
            (LIGHTNING, 1.0),
            (ALL_ELE, 1.0),
            (ALL_RES, 1.0),
            (FIRE_LIGHTNING, 1.0),
            (COLD_LIGHTNING, 1.0),
            (LIGHTNING_CHAOS, 1.0),
        ],
    ),
    (
        "chaos res",
        &[
            (CHAOS, 1.0),
            (ALL_RES, 1.0),
            (FIRE_CHAOS, 1.0),
            (COLD_CHAOS, 1.0),
            (LIGHTNING_CHAOS, 1.0),
        ],
    ),
    (
        "Str",
        &[(STR, 1.0), (ALL_ATTR, 1.0), (STR_DEX, 1.0), (STR_INT, 1.0)],
    ),
    (
        "Dex",
        &[(DEX, 1.0), (ALL_ATTR, 1.0), (STR_DEX, 1.0), (DEX_INT, 1.0)],
    ),
    (
        "Int",
        &[(INT, 1.0), (ALL_ATTR, 1.0), (STR_INT, 1.0), (DEX_INT, 1.0)],
    ),
    ("spirit", &[("# to Spirit", 1.0)]),
    ("movement speed", &[("#% increased Movement Speed", 1.0)]),
];

pub const RULES: &[Rule] = &[
    Rule {
        id: "pseudo.pseudo_total_elemental_resistance",
        text: "+#% total Elemental Resistance",
        parts: &[
            (FIRE, 1.0),
            (COLD, 1.0),
            (LIGHTNING, 1.0),
            (ALL_RES, 3.0),
            (ALL_ELE, 3.0),
            (FIRE_COLD, 2.0),
            (FIRE_LIGHTNING, 2.0),
            (COLD_LIGHTNING, 2.0),
            (FIRE_CHAOS, 1.0),
            (COLD_CHAOS, 1.0),
            (LIGHTNING_CHAOS, 1.0),
        ],
        required: None,
        on: true,
    },
    Rule {
        id: CHAOS_TOTAL,
        text: "+#% total to Chaos Resistance",
        parts: &[
            (CHAOS, 1.0),
            (ALL_RES, 1.0),
            (FIRE_CHAOS, 1.0),
            (COLD_CHAOS, 1.0),
            (LIGHTNING_CHAOS, 1.0),
        ],
        required: None,
        on: true,
    },
    // A point of strength is two life, of intelligence two mana (EE2).
    Rule {
        id: "pseudo.pseudo_total_life",
        text: "+# total maximum Life",
        parts: &[
            (LIFE, 1.0),
            (STR, 2.0),
            (ALL_ATTR, 2.0),
            (STR_DEX, 2.0),
            (STR_INT, 2.0),
        ],
        required: Some(LIFE),
        on: true,
    },
    Rule {
        id: "pseudo.pseudo_total_mana",
        text: "+# total maximum Mana",
        parts: &[
            (MANA, 1.0),
            (INT, 2.0),
            (ALL_ATTR, 2.0),
            (STR_INT, 2.0),
            (DEX_INT, 2.0),
        ],
        required: Some(MANA),
        on: false,
    },
    Rule {
        id: "pseudo.pseudo_total_strength",
        text: "+# total to Strength",
        parts: &[(STR, 1.0), (ALL_ATTR, 1.0), (STR_DEX, 1.0), (STR_INT, 1.0)],
        required: None,
        on: false,
    },
    Rule {
        id: "pseudo.pseudo_total_dexterity",
        text: "+# total to Dexterity",
        parts: &[(DEX, 1.0), (ALL_ATTR, 1.0), (STR_DEX, 1.0), (DEX_INT, 1.0)],
        required: None,
        on: false,
    },
    Rule {
        id: "pseudo.pseudo_total_intelligence",
        text: "+# total to Intelligence",
        parts: &[(INT, 1.0), (ALL_ATTR, 1.0), (STR_INT, 1.0), (DEX_INT, 1.0)],
        required: None,
        on: false,
    },
    Rule {
        id: ALL_ATTR_TOTAL,
        text: "+# total to all Attributes",
        parts: &[(ALL_ATTR, 1.0)],
        required: None,
        on: false,
    },
];

const ALL_ATTR_TOTAL: &str = "pseudo.pseudo_total_all_attributes";
const SINGLE_ATTR_TOTALS: [&str; 3] = [
    "pseudo.pseudo_total_strength",
    "pseudo.pseudo_total_dexterity",
    "pseudo.pseudo_total_intelligence",
];

/// EE2's attribute pruning, for the search's filters: with all three single
/// attribute totals, equal ones say the same as the all-attributes total,
/// so they go; unequal ones say more, so the all-attributes total goes.
pub fn prune_attributes(totals: &mut Vec<Total>) {
    let single: Vec<f64> = totals
        .iter()
        .filter(|t| SINGLE_ATTR_TOTALS.contains(&t.rule.id))
        .map(|t| t.value)
        .collect();
    if single.len() != 3 {
        return;
    }
    let equal = single.iter().all(|v| (v - single[0]).abs() < 1e-9);
    let has_all = totals.iter().any(|t| t.rule.id == ALL_ATTR_TOTAL);
    if equal && has_all {
        totals.retain(|t| !SINGLE_ATTR_TOTALS.contains(&t.rule.id));
    } else {
        totals.retain(|t| t.rule.id != ALL_ATTR_TOTAL);
    }
}

/// A pseudo stat an item has.
#[derive(Debug, Clone, PartialEq)]
pub struct Total {
    pub rule: &'static Rule,
    pub value: f64,
    /// Which of the item's matched stats it adds up (indexes).
    pub parts: Vec<usize>,
}

impl Total {
    /// The rule's text with the total in it.
    pub fn text(&self) -> String {
        let value = if self.value.fract() == 0.0 {
            format!("{}", self.value)
        } else {
            format!("{:.1}", self.value)
        };
        self.rule.text.replacen('#', &value, 1)
    }

    /// Whether the search starts with this total on: as its rule says,
    /// except chaos resistance that comes only from runes or soul cores
    /// (EE2 hides that one).
    pub fn starts_on(&self, stats: &[MatchedStat]) -> bool {
        let only_runes =
            !self.parts.is_empty() && self.parts.iter().all(|&i| stats[i].kind == ModKind::Rune);
        self.rule.on && !(self.rule.id == CHAOS_TOTAL && only_runes)
    }
}

/// The totals an item's stats make, in [`RULES`] order. A total needs a
/// positive sum and its required stat.
pub fn totals(stats: &[MatchedStat]) -> Vec<Total> {
    RULES
        .iter()
        .filter_map(|rule| {
            let has = |reference: &str| stats.iter().any(|s| s.reference == reference);
            if rule.required.is_some_and(|r| !has(r)) {
                return None;
            }
            let mut value = 0.0;
            let mut parts = Vec::new();
            for (i, s) in stats.iter().enumerate() {
                let Some((_, times)) = rule.parts.iter().find(|(r, _)| *r == s.reference) else {
                    continue;
                };
                if let Some(v) = s.value {
                    value += v * times;
                    parts.push(i);
                }
            }
            (value > 0.0).then_some(Total { rule, value, parts })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{matching, parse};

    fn totals_of(mods: &str) -> Vec<(String, Vec<usize>)> {
        let text = format!(
            "Item Class: Rings\nRarity: Rare\nX\nPrismatic Ring\n--------\nItem Level: 80\n--------\n{mods}"
        );
        let matched = matching::match_item(&parse(&text).unwrap());
        totals(&matched.stats)
            .iter()
            .map(|t| (t.text(), t.parts.clone()))
            .collect()
    }

    fn pruned(mods: &str) -> Vec<String> {
        let text = format!(
            "Item Class: Rings\nRarity: Rare\nX\nPrismatic Ring\n--------\nItem Level: 80\n--------\n{mods}"
        );
        let matched = matching::match_item(&parse(&text).unwrap());
        let mut t = totals(&matched.stats);
        prune_attributes(&mut t);
        t.iter().map(Total::text).collect()
    }

    #[test]
    fn all_attributes_alone_is_one_total_of_its_own_and_three_singles() {
        assert_eq!(
            pruned("{ Suffix Modifier \"a\" }\n+10(9-12) to all Attributes"),
            ["+10 total to all Attributes"],
            "three equal singles say no more than the all-attributes total"
        );
        assert_eq!(
            pruned(
                "{ Suffix Modifier \"a\" }\n+10(9-12) to all Attributes\n{ Suffix Modifier \"b\" }\n+20(16-20) to Strength"
            ),
            [
                "+30 total to Strength",
                "+10 total to Dexterity",
                "+10 total to Intelligence"
            ],
            "unequal singles say more: the all-attributes total goes"
        );
        assert_eq!(
            pruned("{ Suffix Modifier \"a\" }\n+20(16-20) to Strength"),
            ["+20 total to Strength"],
            "fewer than three singles: nothing to prune"
        );
    }

    #[test]
    fn resistances_add_up_counting_each_element() {
        let t = totals_of(
            "{ Implicit Modifier }\n+10(7-10)% to all Elemental Resistances\n{ Suffix Modifier \"a\" }\n+30(26-30)% to Fire Resistance\n{ Suffix Modifier \"b\" }\n+20(16-20)% to Cold and Chaos Resistances",
        );
        assert_eq!(
            t,
            [
                ("+80% total Elemental Resistance".to_owned(), vec![0, 1, 2]),
                ("+20% total to Chaos Resistance".to_owned(), vec![2]),
            ]
        );
    }

    #[test]
    fn life_needs_a_life_roll_and_counts_strength_twice() {
        assert_eq!(
            totals_of("{ Suffix Modifier \"a\" }\n+20(16-20) to Strength"),
            [("+20 total to Strength".to_owned(), vec![0])],
            "strength alone makes no life total"
        );
        let t = totals_of(
            "{ Prefix Modifier \"a\" }\n+60(50-69) to maximum Life\n{ Suffix Modifier \"b\" }\n+20(16-20) to Strength",
        );
        assert_eq!(t[0], ("+100 total maximum Life".to_owned(), vec![0, 1]));
    }

    #[test]
    fn totals_start_on_as_ee2_has_them() {
        let text = "Item Class: Rings\nRarity: Rare\nX\nPrismatic Ring\n--------\nItem Level: 80\n--------\n+13% to Chaos Resistance (rune)\n--------\n{ Prefix Modifier \"a\" }\n+40(35-44) to maximum Mana\n{ Suffix Modifier \"b\" }\n+20(16-20) to Intelligence\n{ Suffix Modifier \"c\" }\n+30(26-30)% to Fire Resistance";
        let matched = matching::match_item(&parse(text).unwrap());
        let on: Vec<(String, bool)> = totals(&matched.stats)
            .iter()
            .map(|t| (t.text(), t.starts_on(&matched.stats)))
            .collect();
        assert_eq!(
            on,
            [
                ("+30% total Elemental Resistance".to_owned(), true),
                ("+13% total to Chaos Resistance".to_owned(), false),
                ("+80 total maximum Mana".to_owned(), false),
                ("+20 total to Intelligence".to_owned(), false),
            ],
            "chaos from a rune alone, mana and attributes start off"
        );
    }
}
