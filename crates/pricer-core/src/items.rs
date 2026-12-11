//! The item names the game knows (EE2's `items.ndjson`): base types, uniques
//! and gems, read once from the embedded data.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::data;

/// Which list an item name belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Namespace {
    /// A base type (gear, currency, waystones...).
    Item,
    Unique,
    Gem,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemInfo {
    pub name: String,
    pub namespace: Namespace,
    /// EE2's craftable category, e.g. `Bow`, `Currency`, `Support Skill Gem`.
    pub category: Option<String>,
    /// For a unique, its base type.
    pub unique_base: Option<String>,
}

pub struct ItemIndex {
    items: Vec<ItemInfo>,
    by_name: HashMap<String, Vec<usize>>,
    /// Base types, longest name first, for finding one inside a magic item's name.
    bases_longest_first: Vec<usize>,
}

/// The index, built on first use.
pub fn index() -> &'static ItemIndex {
    static INDEX: OnceLock<ItemIndex> = OnceLock::new();
    INDEX.get_or_init(|| ItemIndex::from_ndjson(data::ITEMS_NDJSON))
}

#[derive(Deserialize)]
struct RawItem {
    name: Option<String>,
    namespace: String,
    craftable: Option<RawCraftable>,
    unique: Option<RawUnique>,
}

#[derive(Deserialize)]
struct RawCraftable {
    category: String,
}

#[derive(Deserialize)]
struct RawUnique {
    base: String,
}

impl ItemIndex {
    /// Builds an index from EE2's ndjson. Lines that don't parse, and the
    /// nameless placeholders EE2 keeps, are left out.
    pub fn from_ndjson(ndjson: &str) -> Self {
        let items: Vec<ItemInfo> = data::lines(ndjson)
            .filter_map(|line| serde_json::from_str::<RawItem>(line).ok())
            .filter_map(|raw| {
                let namespace = match raw.namespace.as_str() {
                    "ITEM" => Namespace::Item,
                    "UNIQUE" => Namespace::Unique,
                    "GEM" => Namespace::Gem,
                    _ => Namespace::Other,
                };
                Some(ItemInfo {
                    name: raw.name?,
                    namespace,
                    category: raw.craftable.map(|c| c.category),
                    unique_base: raw.unique.map(|u| u.base),
                })
            })
            .collect();
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, item) in items.iter().enumerate() {
            by_name.entry(item.name.clone()).or_default().push(i);
        }
        let mut bases_longest_first: Vec<usize> = by_name
            .values()
            .filter_map(|ids| {
                ids.iter()
                    .copied()
                    .find(|&i| items[i].namespace == Namespace::Item)
            })
            .collect();
        bases_longest_first.sort_by(|&a, &b| {
            items[b]
                .name
                .len()
                .cmp(&items[a].name.len())
                .then(items[a].name.cmp(&items[b].name))
        });
        Self {
            items,
            by_name,
            bases_longest_first,
        }
    }

    /// Every entry with this exact name.
    pub fn find(&self, name: &str) -> impl Iterator<Item = &ItemInfo> {
        self.by_name
            .get(name)
            .into_iter()
            .flatten()
            .map(|&i| &self.items[i])
    }

    /// The base type with this exact name.
    pub fn base(&self, name: &str) -> Option<&ItemInfo> {
        self.find(name).find(|i| i.namespace == Namespace::Item)
    }

    /// The longest base type named whole inside `text`, as in a magic item's
    /// `Crackling Temple Maul of the Brute`.
    pub fn longest_base_in(&self, text: &str) -> Option<&ItemInfo> {
        self.bases_longest_first
            .iter()
            .map(|&i| &self.items[i])
            .find(|item| contains_words(text, &item.name))
    }
}

/// Whether `needle` appears in `haystack` bounded by spaces or the ends.
fn contains_words(haystack: &str, needle: &str) -> bool {
    haystack.match_indices(needle).any(|(at, _)| {
        let before = haystack[..at].chars().next_back();
        let after = haystack[at + needle.len()..].chars().next();
        before.is_none_or(|c| c == ' ') && after.is_none_or(|c| c == ' ')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bases_uniques_and_gems_are_found() {
        let index = index();
        assert_eq!(
            index.base("Rider Bow").and_then(|b| b.category.as_deref()),
            Some("Bow")
        );
        let hh: Vec<_> = index.find("Headhunter").collect();
        assert_eq!(hh[0].namespace, Namespace::Unique);
        assert_eq!(hh[0].unique_base.as_deref(), Some("Heavy Belt"));
        assert_eq!(
            index.find("Mirage Archer").next().map(|g| g.namespace),
            Some(Namespace::Gem)
        );
        assert!(index.base("Headhunter").is_none());
    }

    #[test]
    fn the_longest_whole_base_wins() {
        let base = |text| index().longest_base_in(text).map(|b| b.name.as_str());
        assert_eq!(
            base("Crackling Temple Maul of the Brute"),
            Some("Temple Maul")
        );
        assert_eq!(
            base("Sprouting Silver Charm of the Bountiful"),
            Some("Silver Charm")
        );
        assert_eq!(base("Superior Divine Crown"), Some("Divine Crown"));
        assert_eq!(base("Sapphire Ring"), Some("Sapphire Ring"));
        assert_eq!(base("Glittering Nothing of Note"), None);
    }

    #[test]
    fn words_must_be_whole() {
        assert!(contains_words("Heavy Belt of Ice", "Heavy Belt"));
        assert!(!contains_words("Heavy Beltway", "Heavy Belt"));
        assert!(!contains_words("Rings", "Ring"));
    }
}
