//! Where an item's price comes from: poe.ninja's exchange overviews for
//! stackables, its unique overviews for uniques, the trade search for the rest.
//!
//! poe.ninja's 15 exchange types don't follow the game's item classes, so a
//! stackable's types are guessed from its name, most likely first. Each type
//! is one request an hour at most, and an item on none of them falls back to
//! a trade search.

use crate::category;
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
    (&["Idol"], &["Idols"]),
    (&["Soul Core"], &["SoulCores"]),
    (&["Rune"], &["Runes", "SoulCores"]),
    (
        &["Catalyst", "Splinter", "Breachstone"],
        &["Breach", "Fragments"],
    ),
    (&["Verisium", "Alloy", "Crest of"], &["Verisium"]),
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
    (
        &["Liquid ", "Distilled", "Simulacrum Splinter"],
        &["Delirium"],
    ),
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
pub fn waits_for_search(item: &ParsedItem) -> bool {
    if route(item) != Route::Trade || item.rarity == Rarity::Unique || item.flags.unidentified {
        return false;
    }
    match category::trade_category(item) {
        None => false,
        // A normal base is priced at once (good-base detection,
        // `crate::base`): its search has nothing to choose.
        Some(c) if item.rarity == Rarity::Normal => c.starts_with("map.") || c.starts_with("flask"),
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
    if let Some((_, types)) = BY_NAME
        .iter()
        .find(|(words, _)| words.iter().any(|w| item.name.contains(w)))
    {
        return types.to_vec();
    }
    let category = items::index()
        .base(&item.name)
        .and_then(|b| b.category.clone());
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
            // poe.ninja prices it: no trade search to wait for.
            "currency_exalted_stack.txt",
        ] {
            assert!(!waits_for_search(&fixture(name)), "{name} doesn't wait");
        }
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
