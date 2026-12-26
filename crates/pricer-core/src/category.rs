//! An item's trade category (`type_filters.category`), e.g. `weapon.bow`.
//!
//! Found from the base type's category in EE2's item list (EE2's
//! `CATEGORY_TO_TRADE_ID`), and failing that from the `Item Class:` line.

use crate::item::{ParsedItem, Rarity};
use crate::items::{self, Namespace};

/// EE2's item category -> the trade site's category id.
const BY_CATEGORY: &[(&str, &str)] = &[
    ("Bow", "weapon.bow"),
    ("Crossbow", "weapon.crossbow"),
    ("Wand", "weapon.wand"),
    ("Staff", "weapon.staff"),
    ("Warstaff", "weapon.warstaff"),
    ("Sceptre", "weapon.sceptre"),
    ("One Hand Mace", "weapon.onemace"),
    ("Two Hand Mace", "weapon.twomace"),
    ("Spear", "weapon.spear"),
    ("Flail", "weapon.flail"),
    ("Dagger", "weapon.dagger"),
    ("Claw", "weapon.claw"),
    ("One Hand Sword", "weapon.onesword"),
    ("Two Hand Sword", "weapon.twosword"),
    ("One Hand Axe", "weapon.oneaxe"),
    ("Two Hand Axe", "weapon.twoaxe"),
    ("Talisman", "weapon.talisman"),
    ("Trap", "weapon.trap"),
    ("TrapTool", "weapon.trap"),
    ("Body Armour", "armour.chest"),
    ("Helmet", "armour.helmet"),
    ("Gloves", "armour.gloves"),
    ("Boots", "armour.boots"),
    ("Shield", "armour.shield"),
    ("Tower Shield", "armour.shield"),
    ("Targe", "armour.shield"),
    ("Crest Shield", "armour.shield"),
    ("Buckler", "armour.buckler"),
    ("Focus", "armour.focus"),
    ("Quiver", "armour.quiver"),
    ("Amulet", "accessory.amulet"),
    ("Ring", "accessory.ring"),
    ("Belt", "accessory.belt"),
    ("Jewel", "jewel"),
    ("Charm", "flask.charm"),
    ("Flask", "flask"),
    ("Map", "map.waystone"),
    ("Waystone", "map.waystone"),
    ("TowerAugment", "map.tablet"),
    ("MapFragment", "map.fragment"),
    ("Relic", "sanctum.relic"),
    ("Active Skill Gem", "gem.activegem"),
    ("Support Skill Gem", "gem.supportgem"),
    ("MetaSkillGem", "gem.metagem"),
];

/// `Item Class:` -> EE2's item category, for bases the item list lacks.
const BY_CLASS: &[(&str, &str)] = &[
    ("Bows", "Bow"),
    ("Crossbows", "Crossbow"),
    ("Wands", "Wand"),
    ("Staves", "Staff"),
    ("Quarterstaves", "Warstaff"),
    ("Sceptres", "Sceptre"),
    ("One Hand Maces", "One Hand Mace"),
    ("Two Hand Maces", "Two Hand Mace"),
    ("Spears", "Spear"),
    ("Flails", "Flail"),
    ("Daggers", "Dagger"),
    ("Claws", "Claw"),
    ("One Hand Swords", "One Hand Sword"),
    ("Two Hand Swords", "Two Hand Sword"),
    ("One Hand Axes", "One Hand Axe"),
    ("Two Hand Axes", "Two Hand Axe"),
    ("Talismans", "Talisman"),
    ("Traps", "Trap"),
    ("Body Armours", "Body Armour"),
    ("Helmets", "Helmet"),
    ("Gloves", "Gloves"),
    ("Boots", "Boots"),
    ("Shields", "Shield"),
    ("Bucklers", "Buckler"),
    ("Foci", "Focus"),
    ("Quivers", "Quiver"),
    ("Amulets", "Amulet"),
    ("Rings", "Ring"),
    ("Belts", "Belt"),
    ("Jewels", "Jewel"),
    ("Charms", "Charm"),
    ("Life Flasks", "Flask"),
    ("Mana Flasks", "Flask"),
    ("Waystones", "Waystone"),
    ("Tablet", "TowerAugment"),
    ("Relics", "Relic"),
    ("Skill Gems", "Active Skill Gem"),
    ("Support Gems", "Support Skill Gem"),
    ("Meta Gems", "MetaSkillGem"),
];

/// The item's EE2 category, e.g. `Bow`.
pub fn item_category(item: &ParsedItem) -> Option<String> {
    let index = items::index();
    let base_name = item.base_type.as_deref().unwrap_or(&item.name);
    let from_list = if item.rarity == Rarity::Gem {
        index
            .find(&item.name)
            .find(|i| i.namespace == Namespace::Gem)
            .and_then(|g| g.category.clone())
    } else {
        index.base(base_name).and_then(|b| b.category.clone())
    };
    from_list.or_else(|| {
        let class = item.class.as_deref()?;
        BY_CLASS
            .iter()
            .find(|(c, _)| *c == class)
            .map(|(_, cat)| (*cat).to_owned())
    })
}

/// The trade site's category id for the item, if it has one.
pub fn trade_category(item: &ParsedItem) -> Option<&'static str> {
    let category = item_category(item)?;
    BY_CATEGORY
        .iter()
        .find(|(c, _)| *c == category)
        .map(|(_, id)| *id)
}

/// The trade site's category id for a base type (`Ruby Ring` ->
/// `accessory.ring`), if it has one.
pub fn of_base(name: &str) -> Option<&'static str> {
    let category = items::index().base(name)?.category.clone()?;
    BY_CATEGORY
        .iter()
        .find(|(c, _)| *c == category)
        .map(|(_, id)| *id)
}

/// The `Item Class:` line for a trade category (`armour.gloves` ->
/// `Gloves`): the first class whose EE2 category maps to it. A backtest
/// rebuilds a listing's copy text with it (`crate::backtest::game_text`),
/// since the fetch answer doesn't say the class.
pub fn class_for(trade_category: &str) -> Option<&'static str> {
    BY_CLASS.iter().find_map(|(class, cat)| {
        BY_CATEGORY
            .iter()
            .any(|(c, id)| c == cat && *id == trade_category)
            .then_some(*class)
    })
}

/// Which of a stat's local and global ids an item's mods are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalStats {
    /// Not gear with local stats: the global id.
    None,
    /// Weapons: every local id (`+# to Accuracy Rating (Local)`).
    Weapon,
    /// Armour: only its defences and block are local; accuracy or attack
    /// speed on gloves or a helmet is global.
    Armour,
}

/// The local stats an item of `trade_category` has.
pub fn local_stats(trade_category: Option<&str>) -> LocalStats {
    match trade_category {
        Some(c) if c.starts_with("weapon.") => LocalStats::Weapon,
        Some(c) if c.starts_with("armour.") => LocalStats::Armour,
        _ => LocalStats::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn category_of(text: &str) -> Option<&'static str> {
        trade_category(&parse(text).unwrap())
    }

    #[test]
    fn the_newer_item_lists_categories_map() {
        // EE2's newer list files targes and trap tools under their own
        // categories; without these a targe searched with no category,
        // rarity or item level at all.
        assert_eq!(
            category_of("Item Class: Shields\nRarity: Rare\nX\nPolished Targe"),
            Some("armour.shield")
        );
        assert_eq!(
            category_of("Item Class: Traps\nRarity: Rare\nX\nBasket Trap"),
            Some("weapon.trap")
        );
    }

    #[test]
    fn from_the_base_the_class_or_the_gem() {
        assert_eq!(
            category_of("Item Class: Bows\nRarity: Rare\nX\nRider Bow"),
            Some("weapon.bow")
        );
        assert_eq!(
            category_of("Item Class: Belts\nRarity: Unique\nHeadhunter\nHeavy Belt"),
            Some("accessory.belt")
        );
        assert_eq!(
            category_of("Item Class: Tablet\nRarity: Rare\nX\nSome Unknown Tablet"),
            Some("map.tablet")
        );
        assert_eq!(
            category_of("Item Class: Waystones\nRarity: Rare\nX\nWaystone (Tier 14)"),
            Some("map.waystone")
        );
        assert_eq!(
            category_of("Rarity: Gem\nCast on Freeze"),
            Some("gem.metagem")
        );
        assert_eq!(
            category_of("Item Class: Stackable Currency\nRarity: Currency\nExalted Orb"),
            None
        );
    }

    #[test]
    fn every_category_a_class_names_has_a_trade_id() {
        for (class, category) in BY_CLASS {
            assert!(
                BY_CATEGORY.iter().any(|(c, _)| c == category),
                "{class} -> {category} has no trade id"
            );
        }
    }
}
