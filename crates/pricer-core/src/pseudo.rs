//! Pseudo stats: the trade site's totals over an item's mods ("+#% total
//! Elemental Resistance"), searched in place of the mods they add up, so an
//! item with 30% fire and 30% cold resistance finds one with 60% fire.
//!
//! The rules follow EE2's `filters/pseudo/index.ts`: each pseudo sums some
//! stats (by their template), some counted more than once ("to all Elemental
//! Resistances" is three resistances). Simplified from EE2: the summed stats
//! stay in the plan, turned off, rather than leaving it; the attribute and
//! single-resistance groups aren't pruned. Pure: no I/O.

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
    },
    Rule {
        id: "pseudo.pseudo_total_chaos_resistance",
        text: "+#% total to Chaos Resistance",
        parts: &[
            (CHAOS, 1.0),
            (ALL_RES, 1.0),
            (FIRE_CHAOS, 1.0),
            (COLD_CHAOS, 1.0),
            (LIGHTNING_CHAOS, 1.0),
        ],
        required: None,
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
    },
    Rule {
        id: "pseudo.pseudo_total_strength",
        text: "+# total to Strength",
        parts: &[(STR, 1.0), (ALL_ATTR, 1.0), (STR_DEX, 1.0), (STR_INT, 1.0)],
        required: None,
    },
    Rule {
        id: "pseudo.pseudo_total_dexterity",
        text: "+# total to Dexterity",
        parts: &[(DEX, 1.0), (ALL_ATTR, 1.0), (STR_DEX, 1.0), (DEX_INT, 1.0)],
        required: None,
    },
    Rule {
        id: "pseudo.pseudo_total_intelligence",
        text: "+# total to Intelligence",
        parts: &[(INT, 1.0), (ALL_ATTR, 1.0), (STR_INT, 1.0), (DEX_INT, 1.0)],
        required: None,
    },
];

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
}
