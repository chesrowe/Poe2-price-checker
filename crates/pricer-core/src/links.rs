//! Links out from the panel: the item on poe2db and the wiki. (Crafting
//! is the app's own simulator, so there's no Craft of Exile link.)
//!
//! URL forms checked on 2026-12-12: poe2db's pages are the name with
//! underscores for spaces and no apostrophes (`Xopecs_Soul_Core_of_Power`;
//! with `%27` it answers 404); the wiki (MediaWiki) takes the name with
//! underscores.

use serde::Serialize;

use crate::item::{ParsedItem, Rarity};

/// One link out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Link {
    /// The button's text.
    pub label: &'static str,
    pub url: String,
    /// What it opens, for the button's hover.
    pub hint: String,
}

const POE2DB: &str = "https://poe2db.tw/us/";
const WIKI: &str = "https://www.poe2wiki.net/wiki/";

/// The page an item is about: a unique's own name, gear's base, else the
/// item's name (currency, gems).
pub fn subject(item: &ParsedItem) -> &str {
    let gear = matches!(item.rarity, Rarity::Normal | Rarity::Magic | Rarity::Rare)
        || (item.rarity == Rarity::Unique && item.flags.unidentified);
    if gear {
        item.base_type.as_deref().unwrap_or(&item.name)
    } else {
        &item.name
    }
}

/// The links for an item, most used first.
pub fn for_item(item: &ParsedItem) -> Vec<Link> {
    let name = subject(item);
    if name.trim().is_empty() {
        return Vec::new();
    }
    vec![
        Link {
            label: "poe2db",
            url: format!("{POE2DB}{}", page(name, false)),
            hint: format!("{name} on poe2db: mods, tiers and weights"),
        },
        Link {
            label: "wiki",
            url: format!("{WIKI}{}", page(name, true)),
            hint: format!("{name} on the Path of Exile 2 wiki"),
        },
    ]
}

/// A page name: spaces become underscores; the wiki keeps apostrophes,
/// poe2db drops them; anything else outside plain ASCII is %-encoded.
fn page(name: &str, keep_apostrophes: bool) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        match c {
            ' ' => out.push('_'),
            '\'' if keep_apostrophes => out.push('\''),
            '\'' => {}
            c if c.is_ascii_alphanumeric() || "-_.~(),".contains(c) => out.push(c),
            c => {
                let mut buf = [0; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> ParsedItem {
        let path = format!("{}/../../fixtures/items/{name}", env!("CARGO_MANIFEST_DIR"));
        crate::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn urls(item: &ParsedItem) -> Vec<(&'static str, String)> {
        for_item(item)
            .into_iter()
            .map(|l| (l.label, l.url))
            .collect()
    }

    #[test]
    fn a_rare_links_its_base() {
        let wand = fixture("ee2_wand_rare_item.txt");
        assert_eq!(
            urls(&wand),
            [
                ("poe2db", "https://poe2db.tw/us/Withered_Wand".to_owned()),
                (
                    "wiki",
                    "https://www.poe2wiki.net/wiki/Withered_Wand".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn a_unique_links_its_own_name_and_isnt_crafted() {
        let unique = fixture("ee2_unique_item.txt");
        let links = urls(&unique);
        assert_eq!(links.len(), 2, "{links:?}");
        assert!(
            links[0]
                .1
                .ends_with(&unique.name.replace(' ', "_").replace('\'', ""))
        );
    }

    #[test]
    fn poe2db_drops_apostrophes_and_the_wiki_keeps_them() {
        assert_eq!(
            page("Xopec's Soul Core of Power", false),
            "Xopecs_Soul_Core_of_Power"
        );
        assert_eq!(page("Hinekora's Lock", false), "Hinekoras_Lock");
        assert_eq!(
            page("Xopec's Soul Core of Power", true),
            "Xopec's_Soul_Core_of_Power"
        );
        assert_eq!(page("Mjölner", false), "Mj%C3%B6lner");
    }
}
