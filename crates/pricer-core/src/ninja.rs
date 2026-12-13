//! poe.ninja's economy API responses, read leniently: the API has no
//! versioning, so every field has a default and unknown fields are ignored.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// The exchange overview categories (`type=`) of PoE2's economy API.
pub const EXCHANGE_TYPES: &[&str] = &[
    "Currency",
    "Fragments",
    "Abyss",
    "UncutGems",
    "LineageSupportGems",
    "Essences",
    "SoulCores",
    "Idols",
    "Runes",
    "Ritual",
    "Expedition",
    "Delirium",
    "Breach",
    "Verisium",
    "Forgemarks",
];

/// The unique item overview categories.
pub const UNIQUE_TYPES: &[&str] = &[
    "UniqueWeapons",
    "UniqueArmours",
    "UniqueAccessories",
    "UniqueFlasks",
    "UniqueCharms",
    "UniqueJewels",
    "UniqueSanctumRelics",
    "UniqueTablets",
    "PrecursorTablets",
];

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct NinjaLeague {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
}

/// What the overviews share: the currencies prices are given in.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Core {
    pub items: Vec<ExchangeItem>,
    /// How many of each other currency one `primary` is worth.
    pub rates: HashMap<String, f64>,
    pub primary: String,
    pub secondary: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExchangeItem {
    pub id: String,
    pub name: String,
    pub category: String,
    pub details_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct ExchangeOverview {
    pub core: Core,
    pub lines: Vec<ExchangeLine>,
    /// Every item `lines` names, with its display name.
    pub items: Vec<ExchangeItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExchangeLine {
    pub id: String,
    /// The price in `core.primary`.
    pub primary_value: f64,
    pub volume_primary_value: Option<f64>,
    pub max_volume_currency: Option<String>,
    pub max_volume_rate: Option<f64>,
    pub sparkline: Option<Sparkline>,
}

/// The last days' prices, as percentages of the price a week ago.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Sparkline {
    /// The change over the whole span, in percent.
    pub total_change: Option<f64>,
    /// One point a day, oldest first; a day without data is `null`.
    pub data: Vec<Option<f64>>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct ItemOverview {
    pub core: Core,
    pub lines: Vec<UniqueLine>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UniqueLine {
    pub name: String,
    pub base_type: String,
    pub variant: Option<String>,
    pub corrupted: Option<bool>,
    /// The price in `core.primary`.
    pub primary_value: f64,
    pub listing_count: Option<u32>,
    pub sparkline: Option<Sparkline>,
}

impl ExchangeOverview {
    /// The line for the item named `name` (as the game writes it).
    pub fn by_name(&self, name: &str) -> Option<(&ExchangeItem, &ExchangeLine)> {
        let item = self
            .items
            .iter()
            .chain(&self.core.items)
            .find(|i| i.name.eq_ignore_ascii_case(name))?;
        let line = self.lines.iter().find(|l| l.id == item.id)?;
        Some((item, line))
    }
}

impl Core {
    /// What one `primary` is worth in `currency` (an id such as "exalted").
    pub fn rate(&self, currency: &str) -> Option<f64> {
        if currency == self.primary {
            return Some(1.0);
        }
        self.rates.get(currency).copied().filter(|r| *r > 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        let path = format!(
            "{}/../../fixtures/http/ninja/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    #[test]
    fn the_recorded_currency_overview_reads() {
        let o: ExchangeOverview = serde_json::from_str(&fixture("exchange_currency.json")).unwrap();
        assert_eq!(o.core.primary, "divine");
        let (item, line) = o.by_name("chaos orb").unwrap();
        assert_eq!(item.id, "chaos");
        assert!(line.primary_value > 0.0 && line.primary_value < 1.0);
        assert_eq!(o.core.rate("divine"), Some(1.0));
        assert!(o.core.rate("exalted").unwrap() > 1.0);
        assert_eq!(o.core.rate("mirror"), None);
    }

    #[test]
    fn empty_and_odd_overviews_read() {
        let o: ExchangeOverview =
            serde_json::from_str(&fixture("exchange_currency_empty.json")).unwrap();
        assert!(o.lines.is_empty());
        let u: ItemOverview = serde_json::from_str(&fixture("stash_unique_empty.json")).unwrap();
        assert!(u.lines.is_empty());
        let u: ItemOverview = serde_json::from_str(&fixture("stash_unique_weapons.json")).unwrap();
        assert_eq!(u.core.primary, "divine");
        let u: ItemOverview = serde_json::from_str(
            r#"{"lines":[{"name":"Headhunter","baseType":"Heavy Belt","primaryValue":120.5,"listingCount":4,"somethingNew":[1]}]}"#,
        )
        .unwrap();
        assert_eq!(u.lines[0].base_type, "Heavy Belt");
        assert_eq!(u.lines[0].corrupted, None);
        let leagues: Vec<NinjaLeague> = serde_json::from_str(&fixture("leagues.json")).unwrap();
        assert!(leagues.iter().any(|l| l.name == "Standard"));
    }
}
