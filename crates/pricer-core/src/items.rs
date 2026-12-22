//! The item names the game knows (EE2's `items.ndjson`): base types, uniques
//! and gems, read once from the embedded data.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use serde::Deserialize;

use crate::data;
use crate::item::{ParsedItem, Rarity};
use crate::price::Listing;
use crate::trade::art_path;

/// Base types that only add rune sockets to another; they look the same.
const BASE_PREFIXES: [&str; 2] = ["Runemastered ", "Runeforged "];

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
    /// Its picture in the game's files (`Art/2DItems/...dds`), when EE2's
    /// list has one.
    pub art: Option<String>,
    /// Tagged `runeforged`: made by the Kalguur. On a gem it marks the
    /// league's Kalguuran skills and supports ([`ItemIndex::is_kalguuran_gem`]);
    /// gear made with Verisium has the tag too.
    pub runeforged: bool,
}

pub struct ItemIndex {
    items: Vec<ItemInfo>,
    by_name: HashMap<String, Vec<usize>>,
    /// Base types, longest name first, for finding one inside a magic item's name.
    bases_longest_first: Vec<usize>,
}

/// Gem pictures from the game's own tables (`use_gem_art`), by name.
static GEM_ART: RwLock<Option<HashMap<String, String>>> = RwLock::new(None);

/// Takes gems' pictures from the game's tables from now on (they have every
/// gem; EE2's list misses the newer ones).
pub fn use_gem_art(gems: &[crate::game_data::GemArt]) {
    let map = gems
        .iter()
        .map(|g| (g.name.clone(), g.art.clone()))
        .collect();
    *GEM_ART.write().unwrap_or_else(|e| e.into_inner()) = Some(map);
}

/// Other items' pictures from the game's tables (`use_item_art`), by name.
static ITEM_ART: RwLock<Option<HashMap<String, String>>> = RwLock::new(None);

/// Takes items' pictures (gear, flasks, runes...) from the game's tables
/// from now on, where EE2's list has none.
pub fn use_item_art(items: &[crate::game_data::GemArt]) {
    let map = items
        .iter()
        .map(|g| (g.name.clone(), g.art.clone()))
        .collect();
    *ITEM_ART.write().unwrap_or_else(|e| e.into_inner()) = Some(map);
}

/// A base type's (or rune's, soul core's...) picture from the game's
/// tables, once they're read.
pub fn item_art(name: &str) -> Option<String> {
    ITEM_ART
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(name).cloned())
}

/// How many gems' pictures the game's tables gave (0: EE2's list only).
pub fn gem_art_from_game() -> usize {
    GEM_ART
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map_or(0, HashMap::len)
}

/// A skill or support gem's picture (`Art/2DItems/Gems/...dds`): the
/// game's own, else EE2's list's.
pub fn gem_art(name: &str) -> Option<String> {
    let game = GEM_ART
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(name).cloned());
    game.or_else(|| {
        index()
            .find(name)
            .filter(|i| i.namespace == Namespace::Gem)
            .find_map(|i| i.art.clone())
    })
}

/// Skills' own icons from the game's tables (`use_skill_art`), by the
/// name the game shows: the skill bar's picture, which every skill has,
/// gem or not.
static SKILL_ART: RwLock<Option<HashMap<String, String>>> = RwLock::new(None);

/// Takes skills' icons from the game's tables from now on.
pub fn use_skill_art(skills: &[crate::game_data::GemArt]) {
    let map = skills
        .iter()
        .map(|g| (g.name.clone(), g.art.clone()))
        .collect();
    *SKILL_ART.write().unwrap_or_else(|e| e.into_inner()) = Some(map);
}

/// A skill's picture, by the name a window shows it under (Path of
/// Building's, mostly): the game's own skill icon, the one its skill bar
/// and skill menu show (`ActiveSkills`), which every active skill has,
/// gem or not (one an item or the ascendancy grants, Bloodstalker); else
/// its gem's picture (a support, or before the game's tables are read).
/// PoB adds a part to some names ("Raise Zombie: Slam", "Pestilent
/// Volley (Cloud)"): the name before it is tried next.
///
/// Why the skill icon before the gem's picture: the icon is what a
/// player knows the skill by in play (the skill bar); a gem's picture is
/// how the gem looks as an item. The Skills window, drawn as the game's
/// gem menu, keeps the gems' pictures.
pub fn skill_art(name: &str) -> Option<String> {
    let exact = |name: &str| {
        SKILL_ART
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|m| m.get(name).cloned())
            .or_else(|| gem_art(name))
    };
    let name = name.trim();
    exact(name).or_else(|| {
        let cut = name.find([':', '(']).map(|at| name[..at].trim())?;
        (!cut.is_empty()).then(|| exact(cut)).flatten()
    })
}

/// The skill an item's "Grants Skill: Level 17 Purity of Lightning" line
/// names (`None` for any other line), so the line can be drawn with that
/// skill's icon.
pub fn granted_skill(line: &str) -> Option<&str> {
    let rest = line.trim().strip_prefix("Grants Skill:")?.trim();
    // "Level 17 " before the name, when the line has one.
    let name = match rest.strip_prefix("Level ") {
        Some(after) => after
            .split_once(' ')
            .filter(|(level, _)| level.chars().all(|c| c.is_ascii_digit()))
            .map_or(rest, |(_, name)| name),
        None => rest,
    };
    (!name.is_empty()).then_some(name)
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
    /// A link on GGG's image server, or `%NOT_FOUND%`.
    icon: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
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
                    art: raw.icon.as_deref().and_then(art_path),
                    runeforged: raw.tags.iter().any(|t| t == "runeforged"),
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

    /// Whether `name` is a Kalguuran gem, skill or support ("Remnants of
    /// Kalguur", "Runic Infusion").
    ///
    /// Read from the list's tag rather than a list of names here, so a
    /// refresh of EE2's data brings new ones by itself. Upper and lower case
    /// count as the same: the game's own tables don't agree on it ("Fragments
    /// Of The Past" is the gem, "Fragments of the Past" its base type), and
    /// which one a copied item shows hasn't been seen.
    pub fn is_kalguuran_gem(&self, name: &str) -> bool {
        self.kalguuran_gems()
            .any(|i| i.name.eq_ignore_ascii_case(name))
    }

    /// The list's Kalguuran gems (a name can come more than once).
    pub fn kalguuran_gems(&self) -> impl Iterator<Item = &ItemInfo> {
        self.items
            .iter()
            .filter(|i| i.runeforged && i.namespace == Namespace::Gem)
    }

    /// The uniques made on this base, by name, once each, in order.
    pub fn uniques_on(&self, base: &str) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .items
            .iter()
            .filter(|i| i.namespace == Namespace::Unique && i.unique_base.as_deref() == Some(base))
            .map(|i| i.name.as_str())
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// The base type with this exact name.
    pub fn base(&self, name: &str) -> Option<&ItemInfo> {
        self.find(name).find(|i| i.namespace == Namespace::Item)
    }

    /// A base type's craftable category (`Bow`, `Body Armour`...); a
    /// Runemastered or Runeforged base has the plain one's.
    pub fn category_of_base(&self, base: &str) -> Option<&str> {
        let plain = BASE_PREFIXES
            .iter()
            .find_map(|p| base.strip_prefix(p))
            .unwrap_or(base);
        self.base(base)
            .or_else(|| self.base(plain))
            .and_then(|b| b.category.as_deref())
    }

    /// The picture for an item, from EE2's list: a unique's own, else its
    /// base type's (a Runemastered base uses the plain one).
    pub fn art_for(&self, item: &ParsedItem) -> Option<&str> {
        let art_named = |name: &str, unique: bool| {
            self.find(name)
                .filter(|i| (i.namespace == Namespace::Unique) == unique)
                .find_map(|i| i.art.as_deref())
        };
        let unique = (item.rarity == Rarity::Unique)
            .then(|| art_named(&item.name, true))
            .flatten();
        let base = item.base_type.as_deref().unwrap_or(&item.name);
        let plain = BASE_PREFIXES
            .iter()
            .find_map(|p| base.strip_prefix(p))
            .unwrap_or(base);
        unique
            .or_else(|| art_named(base, false))
            .or_else(|| art_named(plain, false))
    }

    /// Every picture the list names, once each.
    pub fn all_art(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self.items.iter().filter_map(|i| i.art.as_deref()).collect();
        all.sort_unstable();
        all.dedup();
        all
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

/// The picture for an item the list has none for, from a listing of the same
/// item (the same unique, or the same base type) a trade search found.
pub fn art_in_listings<'a>(item: &ParsedItem, listings: &'a [Listing]) -> Option<&'a str> {
    let base = item.base_type.as_deref().unwrap_or(&item.name);
    listings
        .iter()
        .map(|l| &l.details)
        .find(|d| d.base_type == base && (item.rarity != Rarity::Unique || d.name == item.name))
        .and_then(|d| d.art.as_deref())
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

    /// EE2's list until the game's tables are read; then the game's, and
    /// EE2's for a gem they don't name.
    #[test]
    fn a_gems_picture_is_the_games_else_ee2s() {
        let ee2 = "Art/2DItems/Gems/New/NewSupport/BrutalitySupportGem.dds";
        assert_eq!(gem_art("Brutality I").as_deref(), Some(ee2));
        assert_eq!(gem_art("Viper Strike"), None, "EE2 has no picture for it");
        let viper = "Art/2DItems/Gems/New/ViperStrikeSkillGem.dds";
        use_gem_art(&[crate::game_data::GemArt {
            name: "Viper Strike".into(),
            art: viper.into(),
        }]);
        assert_eq!(gem_art("Viper Strike").as_deref(), Some(viper));
        assert_eq!(gem_art("Brutality I").as_deref(), Some(ee2));
        assert_eq!(gem_art("No Such Gem"), None);
    }

    #[test]
    fn a_grants_skill_line_names_its_skill() {
        assert_eq!(
            granted_skill("Grants Skill: Level 17 Purity of Lightning"),
            Some("Purity of Lightning")
        );
        assert_eq!(granted_skill("Grants Skill: Thorns"), Some("Thorns"));
        assert_eq!(granted_skill("Grants Skill: Level Up"), Some("Level Up"));
        assert_eq!(granted_skill("Grants Skill:"), None);
        assert_eq!(granted_skill("+10 to Strength"), None);
    }

    /// A skill is drawn with the game's skill icon, else its gem's
    /// picture (a support), PoB's part names trimmed.
    #[test]
    fn a_skills_picture_is_its_icon_else_its_gems() {
        // Only EE2's gems here (`use_gem_art` is global, and another test
        // sets it): Brutality I is in EE2's list, never in that test's.
        let gem = "Art/2DItems/Gems/New/NewSupport/BrutalitySupportGem.dds";
        let stalker = "Art/2DArt/SkillIcons/AssassinBloodstalkerSkill.dds";
        use_skill_art(&[crate::game_data::GemArt {
            name: "Bloodstalker".into(),
            art: stalker.into(),
        }]);
        assert_eq!(skill_art("Bloodstalker").as_deref(), Some(stalker));
        assert_eq!(
            skill_art("Brutality I").as_deref(),
            Some(gem),
            "no icon: the gem's"
        );
        assert_eq!(skill_art("Brutality I: Part").as_deref(), Some(gem));
        assert_eq!(
            skill_art("Bloodstalker (Stealth)").as_deref(),
            Some(stalker)
        );
        assert_eq!(skill_art("No Such Skill"), None);
        assert_eq!(skill_art(": nothing"), None);
    }

    #[test]
    fn the_uniques_on_a_base_are_listed() {
        assert_eq!(
            index().uniques_on("Gold Ring"),
            ["Andvarius", "Perandus Seal", "Ventor's Gamble"]
        );
        assert!(index().uniques_on("No Such Base").is_empty());
    }

    /// The trade site's own list (live, 2026-12-15) has six uniques on a
    /// Stellar Amulet; EE2's data of 2026-12-11 had four.
    #[test]
    fn the_uniques_on_a_base_are_the_sites() {
        assert_eq!(
            index().uniques_on("Stellar Amulet"),
            [
                "Astramentis",
                "Fellflight",
                "Fixation of Yix",
                "Hinekora's Sight",
                "Hinekora's Will",
                "Strugglescream"
            ]
        );
    }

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
            index.find("Cast on Freeze").next().map(|g| g.namespace),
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
    fn items_have_their_pictures() {
        let index = index();
        let item = |text: &str| crate::parse::parse(text).unwrap();
        let fixture = |name: &str| {
            let path = format!("{}/../../fixtures/items/{name}", env!("CARGO_MANIFEST_DIR"));
            item(&std::fs::read_to_string(path).unwrap())
        };
        assert_eq!(
            index.art_for(&fixture("ee2_unique_item.txt")),
            Some("Art/2DItems/Offhand/Foci/Uniques/EternalSpark.dds"),
            "a unique has its own"
        );
        assert_eq!(
            index.art_for(&fixture("ee2_rare_item.txt")),
            Some("Art/2DItems/Weapons/TwoHandWeapons/Bows/Basetypes/Bow05.dds"),
            "a rare has its base's"
        );
        assert_eq!(
            index.art_for(&fixture("currency_exalted_stack.txt")),
            Some("Art/2DItems/Currency/CurrencyAddModToRare.dds")
        );
        let mut runed = fixture("ee2_rare_item.txt");
        runed.base_type = Some("Runemastered Rider Bow".to_owned());
        assert_eq!(
            index.art_for(&runed),
            index.art_for(&fixture("ee2_rare_item.txt")),
            "a Runemastered base looks like the plain one"
        );
        assert!(index.all_art().len() > 2000);
    }

    #[test]
    fn a_listing_of_the_same_base_lends_its_picture() {
        let json = include_str!("../../../fixtures/http/trade/fetch_recorded.json");
        let fetched: crate::trade::FetchResponse = serde_json::from_str(json).unwrap();
        let results: Vec<_> = fetched.result.into_iter().flatten().collect();
        let summary = crate::price::summarize(
            &results,
            10,
            false,
            None,
            "exalted",
            std::time::SystemTime::now(),
            crate::estimate::SearchFacts::default(),
        );
        let mut item = crate::parse::parse(
            "Item Class: Daggers\nRarity: Rare\nBlood Song\nGlass Shank\n--------\nItem Level: 80\n",
        )
        .unwrap();
        assert_eq!(
            art_in_listings(&item, &summary.listings),
            Some("Art/2DItems/Weapons/OneHandWeapons/Daggers/Basetypes/Dagger01.dds")
        );
        item.base_type = Some("Gemini Bow".to_owned());
        assert_eq!(
            art_in_listings(&item, &summary.listings),
            None,
            "no listing of it"
        );
    }

    #[test]
    fn words_must_be_whole() {
        assert!(contains_words("Heavy Belt of Ice", "Heavy Belt"));
        assert!(!contains_words("Heavy Beltway", "Heavy Belt"));
        assert!(!contains_words("Rings", "Ring"));
    }
}
