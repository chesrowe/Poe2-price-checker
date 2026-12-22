//! Where an item's price comes from: poe.ninja's exchange overviews for
//! stackables, its unique overviews for uniques, the trade search for the rest.
//!
//! poe.ninja's 15 exchange types don't follow the game's item classes. A
//! stackable's types come first from the in-game Currency Exchange's own
//! category for it (read from the game's files: [`use_exchange`]), then
//! from words in its name, most likely first. Each type is one request an
//! hour at most, and an item on none of them falls back to a trade search.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use crate::category;
use crate::game_data::ExchangeItem;
use crate::item::{ParsedItem, Rarity};
use crate::items::{self, Namespace};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// A stackable: look for `name` in these exchange overviews, in order.
    Exchange {
        name: String,
        types: Vec<&'static str>,
    },
    /// A unique: look for `name` (on `base`) in these item overviews.
    Unique {
        name: String,
        base: Option<String>,
        types: Vec<&'static str>,
    },
    /// Everything else: a trade search.
    Trade,
}

/// (words in the name, the exchange types to try), first match wins.
const BY_NAME: &[(&[&str], &[&str])] = &[
    (&["Uncut "], &["UncutGems"]),
    (&["Essence"], &["Essences"]),
    (&["Omen"], &["Ritual", "Abyss"]),
    // "Medved's Saga": poe.ninja lists the Sagas under Ritual.
    (&["'s Saga"], &["Ritual"]),
    (&["Idol"], &["Idols"]),
    (&["Soul Core"], &["SoulCores"]),
    // Alloys before runes: "The Runefather's Alloy" and "The Runebinder's
    // Alloy" hold "Rune" (audit 2026-12-18).
    (&["Verisium", "Alloy", "Crest of"], &["Verisium"]),
    (&["Rune", "'s Legacy"], &["Runes", "SoulCores"]),
    // Before "Splinter" (Breach's).
    (&["Simulacrum Splinter"], &["Delirium"]),
    (
        &["Catalyst", "Splinter", "Breachstone"],
        &["Breach", "Fragments"],
    ),
    // Forgemarks & Bloodmarks: the trade site's list of them has these.
    (
        &[
            "Crimson ",
            "Sanguine Iron",
            "Sovereign Iron",
            "Scarlet Hide",
            "Incurable Hide",
            "Undying Hide",
            "Vermilion Gold",
            "Auric Gold",
            "Eternal Gold",
            "Bloodstone",
            "Bloodvial",
        ],
        &["Forgemarks"],
    ),
    (&["Liquid ", "Distilled"], &["Delirium"]),
    (
        &[
            "Flux",
            "Logbook",
            "Artifact",
            "Barya",
            "Coinage",
            "Exotic Coinage",
        ],
        &["Expedition"],
    ),
    (
        &[
            "Jawbone",
            "Collarbone",
            "Rib",
            "Vertebrae",
            "Gnawed",
            "Preserved ",
        ],
        &["Abyss"],
    ),
    (
        &[
            "Fragment",
            "Fate",
            "Invitation",
            "Reliquary Key",
            "Audience",
            "Simulacrum",
            "Origin ",
        ],
        &["Fragments"],
    ),
];

/// The Currency Exchange's (category, subcategory) -> poe.ninja's types,
/// first match wins (a `None` subcategory matches any).
const BY_CATEGORY: &[(&str, Option<&str>, &[&str])] = &[
    ("Currency", None, &["Currency"]),
    ("Essences", None, &["Essences"]),
    ("Delirium", None, &["Delirium"]),
    (
        "Breach",
        Some("Pinnacle Fragments"),
        &["Fragments", "Breach"],
    ),
    ("Breach", None, &["Breach", "Fragments"]),
    ("Abyss", Some("Pinnacle Fragments"), &["Fragments", "Abyss"]),
    // poe.ninja lists the Abyss omens with the others (seen 2026-12-13).
    ("Abyss", Some("Omens"), &["Ritual", "Abyss"]),
    ("Abyss", None, &["Abyss"]),
    ("Atziri's Temple", Some("Soul Cores"), &["SoulCores"]),
    ("Atziri's Temple", None, &["Currency"]),
    ("Fragments", None, &["Fragments"]),
    ("Runes", None, &["Runes"]),
    (
        "Ritual",
        Some("Pinnacle Fragments"),
        &["Fragments", "Ritual"],
    ),
    ("Ritual", None, &["Ritual"]),
    ("Soul Cores", None, &["SoulCores"]),
    ("Idols", None, &["Idols"]),
    ("Uncut Gems", None, &["UncutGems"]),
    ("Expedition", Some("Verisium"), &["Verisium"]),
    ("Expedition", Some("Alloys"), &["Verisium"]),
    ("Expedition", None, &["Expedition"]),
    ("Gems", None, &["LineageSupportGems"]),
    ("Conquerors", None, &["Forgemarks"]),
];

/// The exchange's items by name -> their poe.ninja types.
type Known = HashMap<String, &'static [&'static str]>;

static EXCHANGE: RwLock<Option<Arc<Known>>> = RwLock::new(None);

/// poe.ninja's types for an exchange category; `None` for one this table
/// doesn't know (a new league's).
pub fn ninja_types(category: &str, subcategory: &str) -> Option<&'static [&'static str]> {
    BY_CATEGORY
        .iter()
        .find(|(c, s, _)| *c == category && s.is_none_or(|s| s == subcategory))
        .map(|(_, _, types)| *types)
}

/// Routes stackables by the Currency Exchange's categories from now on
/// (the game's `currencyexchange` table). Returns the categories with no
/// poe.ninja type, whose items stay routed by name.
pub fn use_exchange(items: &[ExchangeItem]) -> Vec<(String, String)> {
    let mut known = Known::new();
    let mut unknown: Vec<(String, String)> = Vec::new();
    for i in items {
        match ninja_types(&i.category, &i.subcategory) {
            Some(types) => {
                known.insert(i.name.clone(), types);
            }
            None => {
                let pair = (i.category.clone(), i.subcategory.clone());
                if !unknown.contains(&pair) {
                    unknown.push(pair);
                }
            }
        }
    }
    *EXCHANGE.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(known));
    unknown
}

fn known_types(name: &str) -> Option<&'static [&'static str]> {
    let known = EXCHANGE.read().unwrap_or_else(|e| e.into_inner()).clone()?;
    known.get(name).copied()
}

/// EE2's categories that poe.ninja keeps under Fragments.
const FRAGMENT_CATEGORIES: &[&str] = &[
    "MapFragment",
    "PinnacleKey",
    "VaultKey",
    "Breachstone",
    "QuestItem",
];

/// The trade category's family -> poe.ninja's unique types.
const UNIQUE_TYPES: &[(&str, &[&str])] = &[
    ("weapon.", &["UniqueWeapons"]),
    ("armour.", &["UniqueArmours"]),
    ("accessory.", &["UniqueAccessories"]),
    ("flask.charm", &["UniqueCharms"]),
    ("flask", &["UniqueFlasks"]),
    ("jewel", &["UniqueJewels"]),
    ("sanctum.relic", &["UniqueSanctumRelics"]),
    ("map.tablet", &["UniqueTablets", "PrecursorTablets"]),
];

/// poe.ninja's unique overviews for an item's kind (`UniqueAccessories` for
/// a ring); `None` for a kind it has none of.
pub fn unique_types(item: &ParsedItem) -> Option<Vec<&'static str>> {
    category::trade_category(item)
        .and_then(|c| {
            UNIQUE_TYPES
                .iter()
                .find(|(family, _)| c.starts_with(family))
        })
        .map(|(_, types)| types.to_vec())
}

pub fn route(item: &ParsedItem) -> Route {
    match &item.rarity {
        Rarity::Unique if !item.flags.unidentified => {
            let types = unique_types(item);
            match types {
                Some(types) => Route::Unique {
                    name: item.name.clone(),
                    base: item.base_type.clone(),
                    types,
                },
                None => Route::Trade,
            }
        }
        Rarity::Currency => Route::Exchange {
            name: item.name.clone(),
            types: exchange_types(item),
        },
        Rarity::Gem if is_lineage_support(item) => Route::Exchange {
            name: item.name.clone(),
            types: vec!["LineageSupportGems"],
        },
        _ => Route::Trade,
    }
}

/// Whether an item's trade search should wait for the user to press Search,
/// EE2's "smart initial search": only searches whose filters there's no
/// point in reviewing run at once (a unique, an unidentified item, a charm,
/// or an item with no trade category). A rare, magic or normal item, or a
/// gem, waits, so a glance at one costs no trade requests. Items poe.ninja
/// prices never wait.
///
/// Kalguuran gems don't wait either (Ches asked for it, 2026-12-22). Unlike
/// the gems anyone cuts from an uncut one, they are found and sold as they
/// are, so a price is what a look at one is for. poe.ninja lists only two of
/// them (Olroth's, with the lineage supports: looked up 2026-12-22), so the
/// others' quick price has to be a trade search.
pub fn waits_for_search(item: &ParsedItem) -> bool {
    if route(item) != Route::Trade || item.rarity == Rarity::Unique || item.flags.unidentified {
        return false;
    }
    if item.rarity == Rarity::Gem && items::index().is_kalguuran_gem(&item.name) {
        return false;
    }
    match category::trade_category(item) {
        None => false,
        // A normal base is priced at once (good-base detection,
        // `crate::base`): its search has nothing to choose.
        // A normal charm doesn't wait either: a charm's search never does
        // (it matched "flask" here until the 2026-12-18 audit).
        Some(c) if item.rarity == Rarity::Normal => {
            c.starts_with("map.") || (c.starts_with("flask") && c != "flask.charm")
        }
        Some(c) => c != "flask.charm",
    }
}

fn exchange_types(item: &ParsedItem) -> Vec<&'static str> {
    if item
        .class
        .as_deref()
        .is_some_and(|c| c.starts_with("Uncut "))
    {
        return vec!["UncutGems"];
    }
    with_known(known_types(&item.name), guessed_types(&item.name))
}

/// Where a stackable named `name` is priced, with no copy of it in hand
/// (a socketable found in an item's sockets).
pub fn stackable(name: &str) -> Route {
    Route::Exchange {
        name: name.to_owned(),
        types: with_known(known_types(name), guessed_types(name)),
    }
}

/// The exchange's types first, then the guessed ones not among them.
fn with_known(known: Option<&[&'static str]>, guessed: Vec<&'static str>) -> Vec<&'static str> {
    let mut types: Vec<&'static str> = known.unwrap_or_default().to_vec();
    for t in guessed {
        if !types.contains(&t) {
            types.push(t);
        }
    }
    types
}

/// The types an item's name suggests.
fn guessed_types(name: &str) -> Vec<&'static str> {
    if let Some((_, types)) = BY_NAME
        .iter()
        .find(|(words, _)| words.iter().any(|w| name.contains(w)))
    {
        return types.to_vec();
    }
    let category = items::index().base(name).and_then(|b| b.category.clone());
    if category
        .as_deref()
        .is_some_and(|c| FRAGMENT_CATEGORIES.contains(&c))
    {
        return vec!["Fragments"];
    }
    vec!["Currency"]
}

/// Lineage supports are the named ones ("Ahn's Citadel"): a support gem
/// whose name has an owner.
fn is_lineage_support(item: &ParsedItem) -> bool {
    let support = items::index().find(&item.name).any(|g| {
        g.namespace == Namespace::Gem && g.category.as_deref() == Some("Support Skill Gem")
    });
    support && item.name.contains('\'')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: &str) -> ParsedItem {
        crate::parse(text).unwrap()
    }

    fn currency(name: &str) -> Route {
        route(&item(&format!(
            "Item Class: Stackable Currency\nRarity: Currency\n{name}\n--------\nStack Size: 1/20\n"
        )))
    }

    /// Routing by name (the game's tables unread): each goes to the
    /// overview poe.ninja lists it in (the recorded `exchange_ritual.json`
    /// and `exchange_runes.json`). Fifth audit, finding 14.
    #[test]
    fn names_go_to_the_overview_that_lists_them() {
        let guessed = |name: &str| guessed_types(name);
        assert_eq!(guessed("Simulacrum Splinter")[0], "Delirium");
        assert_eq!(guessed("Breach Splinter")[0], "Breach");
        assert_eq!(guessed("Medved's Saga")[0], "Ritual");
        assert_eq!(guessed("Aldur's Legacy")[0], "Runes");
    }

    #[test]
    fn a_socketable_by_name_goes_where_its_copy_would() {
        for name in ["Greater Iron Rune", "Soul Core of Tacati", "Bear Idol"] {
            assert_eq!(stackable(name), types_route(name), "{name}");
        }
    }

    fn types_route(name: &str) -> Route {
        route(&item(&format!(
            "Item Class: Socketable\nRarity: Currency\n{name}\n--------\nStack Size: 1/10\n"
        )))
    }

    #[test]
    fn rares_magic_items_and_gems_wait_for_search() {
        let fixture = |name: &str| {
            let path = format!("{}/../../fixtures/items/{name}", env!("CARGO_MANIFEST_DIR"));
            item(&std::fs::read_to_string(path).unwrap())
        };
        for name in [
            "ee2_rare_item.txt",
            "ee2_magic_item.txt",
            "ee2_rare_map.txt",
            "rare_jewel_multiline_stat.txt",
            "ee2_meta_skill_gem.txt",
        ] {
            assert!(waits_for_search(&fixture(name)), "{name} waits");
        }
        for name in [
            // Searched at once, as EE2 does.
            "ee2_unique_item.txt",
            "unique_corrupted_headhunter.txt",
            "ee2_unidentified_base.txt",
            "ee2_charm_quality.txt",
            // A normal base: good-base detection prices it at once.
            "ee2_normal_item.txt",
            "ee2_normal_shield.txt",
            // Kalguuran gems: found and sold as they are.
            "kalguuran_skill_gem.txt",
            "kalguuran_support_gem.txt",
            // poe.ninja prices it: no trade search to wait for.
            "currency_exalted_stack.txt",
        ] {
            assert!(!waits_for_search(&fixture(name)), "{name} doesn't wait");
        }
    }

    /// Every kind of Kalguuran gem is priced at once, however its name is
    /// capitalised; an ordinary gem and an unknown one still wait. Olroth's
    /// supports go to poe.ninja, which lists them with the lineage ones.
    #[test]
    fn kalguuran_gems_are_priced_at_once() {
        let gem = |class: &str, name: &str| {
            item(&format!(
                "Item Class: {class}\nRarity: Gem\n{name}\n--------\nLevel: 14\n"
            ))
        };
        for (class, name) in [
            ("Skill Gems", "Remnants of Kalguur"),
            ("Skill Gems", "Fragments Of The Past"),
            ("Skill Gems", "Fragments of the Past"),
            ("Meta Gems", "Animus Splinters"),
            ("Support Gems", "Runic Infusion"),
        ] {
            let g = gem(class, name);
            assert_eq!(route(&g), Route::Trade, "{name}");
            assert!(!waits_for_search(&g), "{name} doesn't wait");
        }
        for (class, name) in [
            ("Skill Gems", "Fireball"),
            ("Support Gems", "No Such Support"),
        ] {
            assert!(waits_for_search(&gem(class, name)), "{name} waits");
        }
        for name in ["Olroth's Hubris", "Olroth's Conviction"] {
            assert_eq!(
                route(&gem("Support Gems", name)),
                Route::Exchange {
                    name: name.into(),
                    types: vec!["LineageSupportGems"],
                }
            );
        }
    }

    /// Audit (2026-12-18): a Normal charm waited for Search though a
    /// charm's search never does; and two alloys whose names hold "Rune"
    /// were guessed to be runes.
    #[test]
    fn a_normal_charm_doesnt_wait_and_alloys_are_alloys() {
        let charm =
            item("Item Class: Charms\nRarity: Normal\nRuby Charm\n--------\nItem Level: 80\n");
        assert_eq!(category::trade_category(&charm), Some("flask.charm"));
        assert!(!waits_for_search(&charm));
        for name in [
            "The Runefather's Alloy",
            "The Runebinder's Alloy",
            "Runic Alloy",
        ] {
            assert_eq!(guessed_types(name), ["Verisium"], "{name}");
        }
        assert_eq!(guessed_types("Greater Iron Rune")[0], "Runes");
    }

    #[test]
    fn the_exchange_s_category_comes_before_the_name_s_guess() {
        assert_eq!(
            ninja_types("Conquerors", "Currency"),
            Some(&["Forgemarks"][..])
        );
        assert_eq!(ninja_types("Expedition", "Alloys"), Some(&["Verisium"][..]));
        assert_eq!(
            ninja_types("Expedition", "Fluxes"),
            Some(&["Expedition"][..])
        );
        assert_eq!(
            ninja_types("Breach", "Pinnacle Fragments"),
            Some(&["Fragments", "Breach"][..])
        );
        assert_eq!(ninja_types("Next League", "Currency"), None);

        assert_eq!(
            ninja_types("Abyss", "Omens"),
            Some(&["Ritual", "Abyss"][..])
        );
        // The exchange's types lead; the name's guesses follow.
        assert_eq!(
            with_known(Some(&["Abyss"]), vec!["Ritual", "Abyss"]),
            ["Abyss", "Ritual"]
        );
        // A new league's currency with no words for it: the category alone.
        assert_eq!(
            with_known(Some(&["Forgemarks"]), vec!["Currency"]),
            ["Forgemarks", "Currency"]
        );
        assert_eq!(with_known(None, vec!["Currency"]), ["Currency"]);
    }

    #[test]
    fn the_game_s_exchange_list_routes_by_category() {
        // Made-up names, so the other tests' routes don't change.
        let item = |name: &str, category: &str| ExchangeItem {
            name: name.into(),
            category: category.into(),
            subcategory: "Currency".into(),
        };
        let unknown = use_exchange(&[
            item("Testing Ingot", "Conquerors"),
            item("Testing Token", "Next League"),
            item("Testing Coin", "Next League"),
        ]);
        assert_eq!(unknown, [("Next League".to_owned(), "Currency".to_owned())]);
        let types = |name| match currency(name) {
            Route::Exchange { types, .. } => types,
            other => panic!("{name}: {other:?}"),
        };
        assert_eq!(types("Testing Ingot"), ["Forgemarks", "Currency"]);
        assert_eq!(types("Testing Token"), ["Currency"]);
    }

    #[test]
    fn stackables_go_to_the_likely_exchange_types() {
        let types = |name| match currency(name) {
            Route::Exchange { types, .. } => types,
            other => panic!("{name}: {other:?}"),
        };
        assert_eq!(types("Exalted Orb"), ["Currency"]);
        assert_eq!(types("Greater Essence of Haste"), ["Essences"]);
        assert_eq!(types("Omen of Light"), ["Ritual", "Abyss"]);
        assert_eq!(types("Greater Iron Rune"), ["Runes", "SoulCores"]);
        assert_eq!(types("Soul Core of Tacati"), ["SoulCores"]);
        assert_eq!(types("Refined Reaver Catalyst"), ["Breach", "Fragments"]);
        assert_eq!(types("Liquid Paranoia"), ["Delirium"]);
        assert_eq!(types("Liquid Verisium"), ["Verisium"]);
        assert_eq!(types("Preserved Jawbone"), ["Abyss"]);
        assert_eq!(types("Ancient Crisis Fragment"), ["Fragments"]);
        assert_eq!(types("Fox Idol"), ["Idols"]);
        for name in [
            "Crimson Iron",
            "Sovereign Iron",
            "Undying Hide",
            "Crimson Leather",
            "Auric Gold",
            "Crimson Silver",
            "Raw Bloodstone",
            "Bloodstone of Sevira",
            "Bloodvial of Komaki",
        ] {
            assert_eq!(types(name), ["Forgemarks"], "{name}");
        }
    }
}
