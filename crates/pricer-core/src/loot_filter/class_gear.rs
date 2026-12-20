//! "Hide white and blue gear my character can't use" (Ches asked on
//! 2026-12-20): normal and magic armour of a defence the character's class
//! doesn't use, and weapons of a class the character doesn't wield, hidden.
//!
//! Why it goes by these two things:
//! - **Armour by the class's attributes.** PoE2's armour bases are split by
//!   defence, and each defence by attribute: armour needs Strength, evasion
//!   Dexterity, energy shield Intelligence. A class starts strong in one or
//!   two attributes and its passive tree leans there, so a Shadow (Dex/Int)
//!   wears evasion, energy shield and evasion/energy shield pieces, never
//!   armour ones (pure or hybrid). The game's filter can say this directly
//!   (`BaseArmour > 0`, as NeverSink's own rules do), so no base list is
//!   needed and new bases are covered.
//! - **Weapons by what the build holds.** Any class can wield any weapon in
//!   PoE2, so attributes say little (a Shadow could use a bow); the weapons
//!   in the build's weapon slots (both sets: a trap or a swap weapon counts)
//!   are what the player actually uses, plus any the player ticks by hand.
//!   With none known nothing is hidden for its weapon class: a guess would
//!   hide the player's next weapon.
//!
//! Rares and uniques are never touched (a rare's mods may sell; uniques
//! follow their price rules), and everything our rules show above (valuable
//! or exceptional bases, chance bases, quality, the player's groups)
//! comes first in the file, so it wins.

use crate::pob::Build;

/// A character attribute, as a base's defence asks for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attr {
    Str,
    Dex,
    Int,
}

/// Each PoE2 class's attributes: the ones its armour is chosen by. Taken
/// from PoB-PoE2's passive tree for 1.0 (`src/TreeData/1_0/tree.json`,
/// `classes[].base_str/base_dex/base_int`, read 2026-12-20): an attribute
/// a class starts high in (11 or 15, against 7) is one it uses. So the
/// Huntress, who shares the Ranger's start, is Dexterity alone (she
/// leans on spears and evasion, not armour). Every class of 1.0 is here;
/// a class not here (a new one, a typo) hides no armour, and the caller
/// says so.
const CLASS_ATTRIBUTES: &[(&str, &[Attr])] = &[
    ("Warrior", &[Attr::Str]),
    ("Ranger", &[Attr::Dex]),
    ("Huntress", &[Attr::Dex]),
    ("Witch", &[Attr::Int]),
    ("Sorceress", &[Attr::Int]),
    ("Mercenary", &[Attr::Str, Attr::Dex]),
    ("Duelist", &[Attr::Str, Attr::Dex]),
    ("Monk", &[Attr::Dex, Attr::Int]),
    ("Shadow", &[Attr::Dex, Attr::Int]),
    ("Druid", &[Attr::Str, Attr::Int]),
];

/// The classes the window offers when not following the character.
pub fn classes() -> impl Iterator<Item = &'static str> {
    CLASS_ATTRIBUTES.iter().map(|(c, _)| *c)
}

/// A class's attributes, by its name in any case.
pub fn class_attributes(class: &str) -> Option<&'static [Attr]> {
    CLASS_ATTRIBUTES
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(class.trim()))
        .map(|(_, a)| *a)
}

/// The filter's condition for a base with that attribute's defence.
pub fn defence_condition(attr: Attr) -> &'static str {
    match attr {
        Attr::Str => "BaseArmour > 0",
        Attr::Dex => "BaseEvasion > 0",
        Attr::Int => "BaseEnergyShield > 0",
    }
}

/// The classes chosen by defence: body armour, helmets, gloves, boots, and
/// the off-hands with a defence (shields of each kind, foci).
pub const ARMOUR_CLASSES: &[&str] = &[
    "Body Armours",
    "Boots",
    "Bucklers",
    "Crest Shields",
    "Foci",
    "Gloves",
    "Helmets",
    "Targes",
    "Tower Shields",
];

/// The weapon classes, as the filter names them, by EE2's item category
/// (`items::ItemIndex::category_of_base`). Flails and axes have no class
/// NeverSink's filter names yet (the game would refuse the filter), so
/// they're left out until it does.
const WEAPONS: &[(&str, &str)] = &[
    ("Bow", "Bows"),
    ("Crossbow", "Crossbows"),
    ("Dagger", "Daggers"),
    ("One Hand Mace", "One Hand Maces"),
    ("One Hand Sword", "One Hand Swords"),
    ("Quiver", "Quivers"),
    ("Sceptre", "Sceptres"),
    ("Spear", "Spears"),
    ("Staff", "Staves"),
    ("Talisman", "Talismans"),
    ("TrapTool", "Traps"),
    ("Two Hand Mace", "Two Hand Maces"),
    ("Two Hand Sword", "Two Hand Swords"),
    ("Wand", "Wands"),
    ("Warstaff", "Quarterstaves"),
];

/// Every weapon class the switch can hide, in the window's order.
pub fn weapon_classes() -> impl Iterator<Item = &'static str> {
    WEAPONS.iter().map(|(_, c)| *c)
}

/// The filter's weapon class for a base, if it's a weapon (or quiver).
pub fn weapon_class_of_base(base: &str) -> Option<&'static str> {
    let category = crate::items::index().category_of_base(base)?;
    WEAPONS
        .iter()
        .find(|(cat, _)| *cat == category)
        .map(|(_, c)| *c)
}

/// The weapon classes in the build's weapon slots, in every item set (a
/// set kept for a later stage still says what the player means to use),
/// sorted, each once.
pub fn build_weapons(build: &Build) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for set in &build.sets {
        for (slot, id) in &set.slots {
            // "Weapon 1", "Weapon 2 Swap", PoB 0.27's "Weapon 1 Set 3"...:
            // every weapon set, main and off hand (an off hand may be a
            // second weapon or a quiver).
            if !slot.starts_with("Weapon ") {
                continue;
            }
            let Some(class) = build
                .items
                .get(id)
                .and_then(|item| weapon_class_of_base(&item.base))
            else {
                continue;
            };
            if !out.iter().any(|c| c == class) {
                out.push(class.to_owned());
            }
        }
    }
    out.sort();
    out
}

/// The weapon classes to hide when `kept` are the ones used: the rest, but
/// quivers stay with a bow (a bow needs one). Empty when none are known.
pub fn hidden_weapons(kept: &[String]) -> Vec<String> {
    if kept.is_empty() {
        return Vec::new();
    }
    let keeps = |c: &str| {
        kept.iter().any(|k| k.eq_ignore_ascii_case(c)) || (c == "Quivers" && keeps_bows(kept))
    };
    weapon_classes()
        .filter(|c| !keeps(c))
        .map(str::to_owned)
        .collect()
}

fn keeps_bows(kept: &[String]) -> bool {
    kept.iter().any(|k| k.eq_ignore_ascii_case("Bows"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shadow_uses_evasion_and_energy_shield() {
        assert_eq!(
            class_attributes("shadow"),
            Some(&[Attr::Dex, Attr::Int][..])
        );
        assert_eq!(class_attributes("Nobody"), None);
    }

    #[test]
    fn every_class_of_1_0_is_known_with_its_trees_attributes() {
        // PoB's tree for 1.0: (class, base str, dex, int).
        let tree = [
            ("Ranger", 7, 15, 7),
            ("Huntress", 7, 15, 7),
            ("Warrior", 15, 7, 7),
            ("Duelist", 11, 11, 7),
            ("Mercenary", 11, 11, 7),
            ("Druid", 11, 7, 11),
            ("Witch", 7, 7, 15),
            ("Sorceress", 7, 7, 15),
            ("Shadow", 7, 11, 11),
            ("Monk", 7, 11, 11),
        ];
        for (class, s, d, i) in tree {
            let want: Vec<Attr> = [(s, Attr::Str), (d, Attr::Dex), (i, Attr::Int)]
                .into_iter()
                .filter(|(n, _)| *n > 7)
                .map(|(_, a)| a)
                .collect();
            assert_eq!(class_attributes(class), Some(&want[..]), "{class}");
        }
        assert_eq!(classes().count(), tree.len());
    }

    #[test]
    fn weapon_bases_map_to_the_filters_classes() {
        assert_eq!(weapon_class_of_base("Glass Shank"), Some("Daggers"));
        assert_eq!(weapon_class_of_base("Cavalry Bow"), Some("Bows"));
        // Armour and jewellery aren't weapons.
        assert_eq!(weapon_class_of_base("Gold Ring"), None);
    }

    #[test]
    fn unused_weapons_are_hidden_but_a_bows_quiver_stays() {
        let hidden = hidden_weapons(&["Daggers".into(), "Traps".into()]);
        assert!(hidden.contains(&"Bows".to_owned()));
        assert!(hidden.contains(&"Quivers".to_owned()));
        assert!(!hidden.iter().any(|c| c == "Daggers" || c == "Traps"));
        let bow = hidden_weapons(&["Bows".into()]);
        assert!(!bow.contains(&"Quivers".to_owned()));
        // Nothing known: nothing hidden.
        assert!(hidden_weapons(&[]).is_empty());
    }

    #[test]
    fn the_builds_weapons_are_read_from_every_weapon_slot() {
        let xml = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/pob/build.xml"
        ))
        .unwrap();
        let build = crate::pob::read(&xml).unwrap();
        assert_eq!(build_weapons(&build), ["Crossbows"]);
    }
}
