//! The prices the loot filter goes by, in exalted orbs: poe.ninja's
//! exchange categories (currency and everything stackable) and its unique
//! overviews, grouped by the base a unique drops on.
//!
//! MrW Overlay reads the same shape from its own servers (`prices.Snapshot`,
//! merged there from poe.ninja, poe2scout and the Currency Exchange). Ours
//! is made here from the poe.ninja answers the app already keeps, so the
//! filter asks no other site.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ninja::{ExchangeOverview, ItemOverview};
use crate::price::Rates;

use super::settings::Unit;

/// A stackable's price.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurrencyPrice {
    pub name: String,
    /// Its look's category (a key of `styles::CATEGORY_THEMES`).
    pub category: String,
    pub value_ex: f64,
}

/// A unique's price.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UniquePrice {
    pub name: String,
    pub value_ex: f64,
    /// poe.ninja's listing count (0: not given).
    pub listings: u32,
}

/// Every unique that drops on one base. A filter sees only the base of an
/// unidentified unique, so the base is worth what its dearest unique is.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct UniqueBase {
    pub top_name: String,
    pub max_ex: f64,
    pub uniques: Vec<UniquePrice>,
}

/// The prices of one league.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Prices {
    /// One divine and one chaos in exalted.
    pub divine_ex: f64,
    pub chaos_ex: f64,
    pub currency: Vec<CurrencyPrice>,
    /// By base type, as poe.ninja writes it.
    pub unique_bases: BTreeMap<String, UniqueBase>,
    /// Exceptional bases' prices (MrW's published scan, or our own slow
    /// one: `exceptional`), set with [`Prices::set_exceptional`].
    #[serde(default)]
    pub exceptional: Vec<super::exceptional::Price>,
    /// The keys of [`Self::exceptional`] good enough to hide an item for
    /// being cheap (enough listings, recent enough when written): decided
    /// when the prices are set, so the rules stay free of the clock.
    #[serde(default)]
    pub exceptional_hideable: std::collections::BTreeSet<String>,
}

/// poe.ninja's exchange category (`type=`) -> the look it gets (MrW's
/// category keys). A category not here gets the plain currency look.
const CATEGORY_OF: &[(&str, &str)] = &[
    ("Currency", "currency"),
    ("Fragments", "fragments"),
    ("Abyss", "abyss"),
    ("UncutGems", "uncutgems"),
    ("LineageSupportGems", "lineagesupportgems"),
    ("Essences", "essences"),
    ("SoulCores", "ultimatum"),
    ("Idols", "idol"),
    ("Runes", "runes"),
    ("Ritual", "ritual"),
    ("Expedition", "expedition"),
    ("Delirium", "delirium"),
    ("Breach", "breach"),
    ("Verisium", "verisium"),
    ("Forgemarks", "runes"),
];

/// The kinds of currency the Loot filter window lets the player show or
/// hide outright: every category key of [`CATEGORY_OF`] once, in its
/// order, but uncut gems. Those are priced per level ("Uncut Skill Gem
/// (Level 20)"), a name no filter rule can match, and their own sliders
/// already show or hide them by level.
pub fn currency_kinds() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for (_, key) in CATEGORY_OF {
        if *key != "uncutgems" && !out.contains(key) {
            out.push(key);
        }
    }
    out
}

/// The exchange categories the filter prices, with the uniques' (all of
/// `ninja::UNIQUE_TYPES` but relics and tablets: a filter can't tell a
/// tablet's unique from its base any better, and relics are Sanctum's).
pub const UNIQUE_TYPES: &[&str] = &[
    "UniqueWeapons",
    "UniqueArmours",
    "UniqueAccessories",
    "UniqueFlasks",
    "UniqueCharms",
    "UniqueJewels",
];

impl Prices {
    /// Sets the exceptional bases' prices: those that may hide an item are
    /// the ones with enough evidence no older than `max_age_to_hide` at
    /// `now` (MrW's rule, `exceptional::Price::may_hide`).
    pub fn set_exceptional(
        &mut self,
        prices: Vec<super::exceptional::Price>,
        now: std::time::SystemTime,
        max_age_to_hide: std::time::Duration,
    ) {
        self.exceptional_hideable = prices
            .iter()
            .filter(|p| p.may_hide(now, max_age_to_hide))
            .map(super::exceptional::Price::key)
            .collect();
        self.exceptional = prices;
    }

    /// The prices in poe.ninja's answers: `rates` (from the `Currency`
    /// overview) converts them to exalted; `exchange` are the exchange
    /// categories by their `type=`, `uniques` the unique overviews.
    /// `None` without the divine's or exalted's rate: a threshold in exalted
    /// can't be applied then.
    pub fn from_ninja(
        rates: &Rates,
        exchange: &[(&str, &ExchangeOverview)],
        uniques: &[&ItemOverview],
    ) -> Option<Self> {
        // Everything poe.ninja gives is in `primary` (divine); one exalted
        // in it is the divisor (price::Rates is the one place that converts).
        let ex_in_primary = rates.to_primary(1.0, "exalted").filter(|v| *v > 0.0)?;
        let to_ex = |primary: f64| primary / ex_in_primary;
        let divine_ex = to_ex(rates.to_primary(1.0, "divine")?);
        let chaos_ex = rates.to_primary(1.0, "chaos").map_or(0.0, to_ex);

        let mut currency: Vec<CurrencyPrice> = Vec::new();
        for (kind, overview) in exchange {
            let category = CATEGORY_OF
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(kind))
                .map_or("currency", |(_, c)| c);
            let names: BTreeMap<&str, &str> = overview
                .items
                .iter()
                .chain(&overview.core.items)
                .map(|i| (i.id.as_str(), i.name.as_str()))
                .collect();
            for line in &overview.lines {
                let Some(name) = names.get(line.id.as_str()) else {
                    continue;
                };
                if line.primary_value <= 0.0 || currency.iter().any(|c| c.name == *name) {
                    continue;
                }
                currency.push(CurrencyPrice {
                    name: (*name).to_owned(),
                    category: category.to_owned(),
                    value_ex: to_ex(line.primary_value),
                });
            }
        }

        // Each unique once, at its cheapest uncorrupted line: a corrupted
        // one or a rare variant is no guide to what an unidentified drop
        // of it sells for (the optimizer prices uniques the same way).
        let mut cheapest: BTreeMap<(String, String), UniquePrice> = BTreeMap::new();
        for overview in uniques {
            for line in &overview.lines {
                if line.corrupted == Some(true)
                    || line.primary_value <= 0.0
                    || line.base_type.is_empty()
                {
                    continue;
                }
                let price = UniquePrice {
                    name: line.name.clone(),
                    value_ex: to_ex(line.primary_value),
                    listings: line.listing_count.unwrap_or(0),
                };
                cheapest
                    .entry((line.base_type.clone(), line.name.clone()))
                    .and_modify(|p| {
                        if price.value_ex < p.value_ex {
                            *p = price.clone();
                        }
                    })
                    .or_insert(price);
            }
        }
        let mut unique_bases: BTreeMap<String, UniqueBase> = BTreeMap::new();
        for ((base, _), price) in cheapest {
            let entry = unique_bases.entry(base).or_default();
            if price.value_ex > entry.max_ex {
                entry.max_ex = price.value_ex;
                entry.top_name.clone_from(&price.name);
            }
            entry.uniques.push(price);
        }

        Some(Self {
            divine_ex,
            chaos_ex,
            currency,
            unique_bases,
            ..Self::default()
        })
    }

    /// What one of `unit` is worth in exalted, when known.
    pub fn ex_per(&self, unit: Unit) -> Option<f64> {
        let v = match unit {
            Unit::Exalted => 1.0,
            Unit::Chaos => self.chaos_ex,
            Unit::Divine => self.divine_ex,
        };
        (v > 0.0).then_some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overview<T: serde::de::DeserializeOwned>(name: &str) -> T {
        let path = format!(
            "{}/../../fixtures/http/ninja/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
    }

    #[test]
    fn the_currency_kinds_are_each_category_once_but_uncut_gems() {
        let kinds = currency_kinds();
        assert_eq!(kinds[0], "currency");
        assert!(!kinds.contains(&"uncutgems"));
        // Forgemarks share the runes' look and kind.
        assert_eq!(kinds.iter().filter(|k| **k == "runes").count(), 1);
        // Each has a look of its own (else it would read as plain currency).
        for k in kinds {
            assert!(
                super::super::styles::CATEGORY_THEMES
                    .iter()
                    .any(|(c, _)| *c == k)
            );
        }
    }

    #[test]
    fn the_recorded_answers_give_prices_in_exalted() {
        let currency: ExchangeOverview = overview("exchange_currency.json");
        let rates = Rates::from_overview(&currency).unwrap();
        let p = Prices::from_ninja(&rates, &[("Currency", &currency)], &[]).unwrap();
        assert!(p.divine_ex > 50.0, "{}", p.divine_ex);
        let exalted = p.currency.iter().find(|c| c.name == "Exalted Orb").unwrap();
        assert!((exalted.value_ex - 1.0).abs() < 1e-6, "{exalted:?}");
        let divine = p.currency.iter().find(|c| c.name == "Divine Orb").unwrap();
        assert!((divine.value_ex - p.divine_ex).abs() < 1e-6);
        assert!(p.currency.iter().all(|c| c.category == "currency"));
    }

    #[test]
    fn a_unique_takes_its_cheapest_uncorrupted_line() {
        let currency: ExchangeOverview = overview("exchange_currency.json");
        let rates = Rates::from_overview(&currency).unwrap();
        let u: ItemOverview = serde_json::from_str(
            r#"{"core":{"primary":"divine"},"lines":[
                {"name":"Headhunter","baseType":"Heavy Belt","primaryValue":10,"listingCount":4},
                {"name":"Headhunter","baseType":"Heavy Belt","primaryValue":6,"listingCount":9},
                {"name":"Headhunter","baseType":"Heavy Belt","primaryValue":1,"corrupted":true},
                {"name":"Meginord's Girdle","baseType":"Heavy Belt","primaryValue":0.01}]}"#,
        )
        .unwrap();
        let p = Prices::from_ninja(&rates, &[], &[&u]).unwrap();
        let belt = &p.unique_bases["Heavy Belt"];
        assert_eq!(belt.top_name, "Headhunter");
        assert_eq!(belt.uniques.len(), 2);
        assert!((belt.max_ex - 6.0 * p.divine_ex).abs() < 1e-6);
        assert_eq!(belt.uniques[0].listings, 9);
    }
}
