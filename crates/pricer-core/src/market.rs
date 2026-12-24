//! "Market at a glance": poe.ninja's exchange categories as boards of what
//! each item is worth, and the rates between the main currencies.

use serde::Serialize;

use crate::kalguuran;
use crate::ninja::{ExchangeOverview, Sparkline};
use crate::price::{Money, Rates};
use crate::runeshape;

/// One tab: a poe.ninja exchange category (`type=`), or the Runeshape
/// rewards ([`kalguuran::KIND`]), and what it is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Tab {
    pub kind: &'static str,
    pub label: &'static str,
}

/// The tabs, in order: the currencies and consumables players trade most
/// first.
pub const TABS: &[Tab] = &[
    Tab {
        kind: "Currency",
        label: "Currency",
    },
    Tab {
        kind: "Ritual",
        label: "Omens",
    },
    Tab {
        kind: "SoulCores",
        label: "Soul Cores",
    },
    Tab {
        kind: "Runes",
        label: "Runes",
    },
    Tab {
        kind: "Essences",
        label: "Essences",
    },
    Tab {
        kind: "Abyss",
        label: "Abyss",
    },
    Tab {
        kind: "Forgemarks",
        label: "Forgemarks",
    },
    Tab {
        kind: "Breach",
        label: "Breach",
    },
    Tab {
        kind: "Delirium",
        label: "Delirium",
    },
    Tab {
        kind: "Expedition",
        label: "Expedition",
    },
    Tab {
        kind: "Fragments",
        label: "Fragments",
    },
    Tab {
        kind: "Idols",
        label: "Idols",
    },
    Tab {
        kind: "UncutGems",
        label: "Uncut Gems",
    },
    Tab {
        kind: "Verisium",
        label: "Verisium",
    },
    // Not one category: the rewards of several, with the gems priced from
    // the trade site (`crate::runeshape`, `crate::kalguuran`). The kind is
    // from when the tab held only the gems: starred gems are kept by it.
    Tab {
        kind: kalguuran::KIND,
        label: "Runeshape Rewards",
    },
];

/// The tab with this poe.ninja category or label (any case).
pub fn tab(name: &str) -> Option<&'static Tab> {
    TABS.iter()
        .find(|t| t.kind.eq_ignore_ascii_case(name) || t.label.eq_ignore_ascii_case(name))
}

/// One item on a board.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    /// poe.ninja's id, which is the trade site's (and the icon's).
    pub id: String,
    pub name: String,
    /// What one is worth, in the display currency (divines once worth one).
    pub price: Money,
    /// What one is worth in divine orbs, for converting (needs the rates).
    #[serde(skip)]
    pub divines: Option<f64>,
    /// What one is worth in the display currency itself, never switched to
    /// divines (needs the rates): price-move alerts are measured in it, so
    /// the divine's own moves don't move every favourite.
    #[serde(skip)]
    pub value: Option<Money>,
    /// The change over the last week, in percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<f64>,
    #[serde(skip)]
    pub sparkline: Option<Sparkline>,
    /// How much traded lately, in the display currency.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<Money>,
    /// Barely traded lately (`price::thin_traded`): the price may be off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub thin: bool,
    /// On the Runeshape Rewards tab: the id of the item this is one or some
    /// of, which is on another tab too. Its picture goes by it, and the
    /// converter and the search leave the copy out.
    #[serde(skip)]
    pub base: Option<String>,
    /// When a Kalguuran gem's price was looked up on the trade site, Unix
    /// seconds: each has its own age, where poe.ninja's rows share one.
    #[serde(skip)]
    pub looked_up: Option<u64>,
}

/// A category's items, dearest first.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Board {
    pub rows: Vec<Row>,
}

/// The board for one exchange overview. Prices are converted with `rates`
/// (the Currency overview's) into `display`; without them they stay in the
/// overview's own primary currency.
pub fn board(overview: &ExchangeOverview, rates: Option<&Rates>, display: &str) -> Board {
    let primary = overview.core.primary.as_str();
    let show = |value: f64| -> Money {
        rates
            .and_then(|r| {
                r.to_primary(value, primary)
                    .and_then(|v| r.show(v, display))
            })
            .unwrap_or_else(|| Money {
                amount: value,
                currency: primary.to_owned(),
            })
    };
    let name = |id: &str| {
        overview
            .items
            .iter()
            .chain(&overview.core.items)
            .find(|i| i.id == id)
            .map(|i| i.name.clone())
    };
    let mut lines: Vec<_> = overview
        .lines
        .iter()
        .filter(|l| l.primary_value > 0.0)
        .collect();
    lines.sort_by(|a, b| {
        b.primary_value
            .partial_cmp(&a.primary_value)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let rows = lines
        .into_iter()
        .filter_map(|l| {
            Some(Row {
                id: l.id.clone(),
                name: name(&l.id)?,
                price: show(l.primary_value),
                divines: rates.and_then(|r| {
                    let v = r.to_primary(l.primary_value, primary)?;
                    Some(r.from_primary(v, "divine")?.amount)
                }),
                value: rates
                    .and_then(|r| r.from_primary(r.to_primary(l.primary_value, primary)?, display)),
                change: l.sparkline.as_ref().and_then(|s| s.total_change),
                sparkline: l.sparkline.clone(),
                volume: l.volume_primary_value.map(show),
                thin: crate::price::thin_traded(l.volume_primary_value, l.primary_value).is_some(),
                base: None,
                looked_up: None,
            })
        })
        .collect();
    Board { rows }
}

/// The sections of a tab's board, in order: the start of their rows'
/// names and the heading shown above them. Most tabs have none.
fn section_list(tab: &Tab) -> &'static [(&'static str, &'static str)] {
    match tab.kind {
        "UncutGems" => &[
            ("Uncut Spirit Gem", "Spirit gems"),
            ("Uncut Skill Gem", "Skill gems"),
            ("Uncut Support Gem", "Support gems"),
        ],
        _ => &[],
    }
}

/// A board's rows, each with the heading of its section: grouped by section
/// in the tab's order (dearest first within each), anything in none last
/// under "Other". On a tab without sections, the rows as they are, with no
/// headings.
pub fn sectioned<'a>(tab: &Tab, rows: &'a [Row]) -> Vec<(Option<&'static str>, &'a Row)> {
    // The rewards' names don't tell their kind, so their sections come from
    // the list of them, not from how a name starts.
    if tab.kind == kalguuran::KIND {
        let mut out: Vec<_> = rows
            .iter()
            .map(|r| (Some(runeshape::section(r)), r))
            .collect();
        // Stable: dearest first holds within a section.
        out.sort_by_key(|(s, _)| runeshape::SECTIONS.iter().position(|o| Some(*o) == *s));
        return out;
    }
    let list = section_list(tab);
    if list.is_empty() {
        return rows.iter().map(|r| (None, r)).collect();
    }
    let place = |r: &Row| list.iter().position(|(start, _)| r.name.starts_with(start));
    let mut out: Vec<_> = rows.iter().map(|r| (place(r), r)).collect();
    // Stable: the board's own order (dearest first) holds within a section.
    out.sort_by_key(|(i, _)| i.unwrap_or(list.len()));
    out.into_iter()
        .map(|(i, r)| (Some(i.map_or("Other", |i| list[i].1)), r))
        .collect()
}

/// A favourite on the boards: its tab's poe.ninja category and its id,
/// as the config keeps it (`Ritual:omen-of-light`).
pub fn favourite_key(tab: &Tab, id: &str) -> String {
    format!("{}:{id}", tab.kind)
}

/// A favourite's tab and id; `None` for a key naming no tab.
pub fn favourite(key: &str) -> Option<(&'static Tab, &str)> {
    let (kind, id) = key.split_once(':')?;
    let tab = TABS.iter().find(|t| t.kind == kind)?;
    (!id.is_empty()).then_some((tab, id))
}

/// `amount` of something worth `from` divines each, in things worth `to`
/// divines each.
pub fn convert(amount: f64, from: f64, to: f64) -> Option<f64> {
    (from > 0.0 && to > 0.0).then_some(amount * from / to)
}

/// The rates between the main currencies: what a divine is worth in
/// exalted and in chaos, and an exalted in chaos.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct KeyRates {
    pub divine_in_exalted: Option<f64>,
    pub divine_in_chaos: Option<f64>,
    pub exalted_in_chaos: Option<f64>,
}

impl KeyRates {
    pub fn of(rates: &Rates) -> Self {
        let rate = |one: &str, other: &str| {
            let value = rates.to_primary(1.0, one)?;
            rates.from_primary(value, other).map(|m| m.amount)
        };
        Self {
            divine_in_exalted: rate("divine", "exalted"),
            divine_in_chaos: rate("divine", "chaos"),
            exalted_in_chaos: rate("exalted", "chaos"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overview(name: &str) -> ExchangeOverview {
        let path = format!(
            "{}/../../fixtures/http/ninja/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn favourites_round_trip_and_converting_divides() {
        let omens = tab("Omens").unwrap();
        let key = favourite_key(omens, "omen-of-light");
        assert_eq!(key, "Ritual:omen-of-light");
        assert_eq!(favourite(&key), Some((omens, "omen-of-light")));
        assert_eq!(favourite("Nope:x"), None);
        assert_eq!(favourite("Ritual:"), None);
        assert_eq!(convert(3.0, 1.0, 0.02), Some(150.0));
        assert_eq!(convert(1.0, 0.0, 1.0), None);
    }

    #[test]
    fn rows_know_their_worth_in_divines() {
        let currency = overview("exchange_currency.json");
        let rates = Rates::from_overview(&currency).unwrap();
        let board = board(&currency, Some(&rates), "exalted");
        let exalted = board.rows.iter().find(|r| r.id == "exalted").unwrap();
        let divines = exalted.divines.unwrap();
        assert!((divines * 908.0 - 1.0).abs() < 0.01, "{divines}");
    }

    #[test]
    fn a_board_lists_dearest_first_with_names_and_changes() {
        let currency = overview("exchange_currency.json");
        let rates = Rates::from_overview(&currency).unwrap();
        let board = board(&overview("exchange_runes.json"), Some(&rates), "exalted");
        assert!(board.rows.len() > 5, "{}", board.rows.len());
        assert!(board.rows.iter().all(|r| !r.name.is_empty()));
        let values: Vec<f64> = board
            .rows
            .iter()
            .map(|r| rates.to_primary(r.price.amount, &r.price.currency).unwrap())
            .collect();
        assert!(
            values.windows(2).all(|w| w[0] >= w[1] - 1e-9),
            "dearest first"
        );
    }

    #[test]
    fn key_rates_come_from_the_currency_overview() {
        let rates = Rates::from_overview(&overview("exchange_currency.json")).unwrap();
        let k = KeyRates::of(&rates);
        let (de, dc, ec) = (
            k.divine_in_exalted.unwrap(),
            k.divine_in_chaos.unwrap(),
            k.exalted_in_chaos.unwrap(),
        );
        assert!(de > 1.0 && dc > 1.0);
        assert!((de * ec - dc).abs() < dc * 1e-6, "{de} x {ec} = {dc}");
    }

    #[test]
    fn uncut_gems_are_grouped_spirit_skill_support() {
        let tab = tab("Uncut Gems").unwrap();
        let rates = Rates::from_overview(&overview("exchange_currency.json")).unwrap();
        let b = board(
            &overview("exchange_uncut_gems.json"),
            Some(&rates),
            "exalted",
        );
        let rows = sectioned(tab, &b.rows);
        assert_eq!(rows.len(), b.rows.len());
        let heads: Vec<_> = rows.iter().map(|(h, _)| h.unwrap()).collect();
        let mut order = heads.clone();
        order.dedup();
        assert_eq!(order, ["Spirit gems", "Skill gems", "Support gems"]);
        for (h, r) in &rows {
            let kind = h.unwrap().split(' ').next().unwrap();
            assert!(
                r.name.starts_with(&format!("Uncut {kind} Gem")),
                "{}",
                r.name
            );
        }
        // Dearest first within a section.
        let spirit: Vec<_> = rows
            .iter()
            .filter(|(h, _)| *h == Some("Spirit gems"))
            .collect();
        assert!(spirit.len() > 1);
        assert!(spirit.windows(2).all(|w| w[0].1.divines >= w[1].1.divines));
        // A name in no section goes last, under "Other".
        let mut odd = b.rows.clone();
        odd.insert(
            0,
            Row {
                name: "Uncut Odd Gem".into(),
                ..b.rows[0].clone()
            },
        );
        assert_eq!(sectioned(tab, &odd).last().unwrap().0, Some("Other"));
        // Other tabs have no headings.
        let other = sectioned(super::tab("Currency").unwrap(), &b.rows);
        assert!(other.iter().all(|(h, _)| h.is_none()));
    }

    #[test]
    fn tabs_are_found_by_category_or_label() {
        assert_eq!(tab("Omens").map(|t| t.kind), Some("Ritual"));
        assert_eq!(tab("soulcores").map(|t| t.label), Some("Soul Cores"));
        assert_eq!(tab("nothing"), None);
        assert!(
            TABS.iter()
                .filter(|t| t.kind != kalguuran::KIND)
                .all(|t| crate::ninja::EXCHANGE_TYPES.contains(&t.kind))
        );
    }
}
