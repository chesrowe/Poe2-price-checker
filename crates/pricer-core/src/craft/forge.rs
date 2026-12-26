//! Reforging (Conquerors of Wraeclast, 1.0): Forgemarks, Upgrading
//! Forgemarks and Bloodmarks.
//!
//! A material marks a modifier the person picks on a Rare item: the mark
//! takes the modifier's place. At the Reforging Bench every mark becomes a
//! Fractured modifier. The rules, and where each comes from:
//!
//! - In the game's own words (its keyword pop-ups, 1.0.1): Forgemarks turn
//!   into "new Fractured Modifiers from the pool of Modifiers that could
//!   normally appear on the item"; "there is no limit to the number of
//!   Forgemarks an item can have, but you cannot Forgemark an item that
//!   already has a Fractured Modifier" (so an item is reforged once);
//!   Greater ones have a Minimum Modifier Level of 35, Perfect ones of 50;
//!   Upgrading ones "do not roll a new modifier" but raise the marked one a
//!   tier, on items of level 35 at most; a Bloodmark turns into "exclusive
//!   Bloodforged Modifiers", one to an item.
//! - From the guides (poe2crafting.com, exilewise.com, 2026-12-26): the new
//!   modifier is on the marked one's side; the plain materials take items of
//!   level 64 at most, as Gnawed bones do; Bloodvials replace a suffix.
//! - From the game's `Mods` table: every Bloodforged modifier is a suffix of
//!   level 65, and its tags say whose it is: `conquerors_karui_mod`
//!   (Komaki's), `..._ezomyte_...` (Eldra's), `..._maraketh_...`
//!   (Rithva's), `..._vampire_...` (Sevira's). Amulets take two vials and
//!   have modifiers of both. The guides disagree on whether the vial then
//!   matters; here it does, because two amulet modifiers carry both tags,
//!   which would mean nothing if either vial gave any.
//!
//! **Not known, and said in the window:** the chance of each result. The
//! weights are on GGG's servers. A Forgemark's are taken to be the orbs'
//! (Craft of Exile's estimates), a Bloodmark's to be even.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use super::coe::{BoneSlot, CoeData};
use super::orbs::Tier;
use super::{Affix, BaseDef};

/// Which items a material marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ForgeSlot {
    /// Iron, Resin: weapons and quivers.
    Weapon,
    /// Hide, Thread: armour and belts.
    Armour,
    /// Gold, Oil: amulets and rings.
    Jewellery,
}

impl ForgeSlot {
    /// The slot `base` is of (none: nothing marks it). As the bones' slots,
    /// but a belt is armour here and jewellery there.
    pub fn of(base: &BaseDef, coe: &CoeData) -> Option<ForgeSlot> {
        Some(match coe.bone_slot(&base.id)? {
            BoneSlot::Jawbone => ForgeSlot::Weapon,
            BoneSlot::Rib => ForgeSlot::Armour,
            BoneSlot::Collarbone if base.class == "Belts" => ForgeSlot::Armour,
            BoneSlot::Collarbone => ForgeSlot::Jewellery,
        })
    }
}

/// Whose Bloodvial: its people's modifiers are what the Bloodmark can
/// become.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Vial {
    Komaki,
    Eldra,
    Rithva,
    Sevira,
}

impl Vial {
    pub const ALL: [Vial; 4] = [Vial::Komaki, Vial::Eldra, Vial::Rithva, Vial::Sevira];

    pub fn name(self) -> &'static str {
        match self {
            Vial::Komaki => "Komaki",
            Vial::Eldra => "Eldra",
            Vial::Rithva => "Rithva",
            Vial::Sevira => "Sevira",
        }
    }

    /// The tag the game gives the vial's modifiers.
    fn tag(self) -> &'static str {
        match self {
            Vial::Komaki => "conquerors_karui_mod",
            Vial::Eldra => "conquerors_ezomyte_mod",
            Vial::Rithva => "conquerors_maraketh_mod",
            Vial::Sevira => "conquerors_vampire_mod",
        }
    }
}

/// A mark on an item: what the bench makes of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mark {
    /// A random modifier, by the material's tier.
    Forge(Tier),
    /// The marked modifier, a tier up.
    Upgrade,
    /// One of the vial's Bloodforged modifiers.
    Blood(Vial),
}

impl Mark {
    /// The lowest level of the modifiers it becomes.
    pub fn min_level(self) -> u32 {
        match self {
            Mark::Forge(Tier::Greater) => 35,
            Mark::Forge(Tier::Perfect) => 50,
            _ => 0,
        }
    }

    pub fn label(self) -> String {
        match self {
            Mark::Forge(Tier::Normal) => "Forgemark".into(),
            Mark::Forge(Tier::Greater) => "Greater Forgemark".into(),
            Mark::Forge(Tier::Perfect) => "Perfect Forgemark".into(),
            Mark::Upgrade => "Upgrading Forgemark".into(),
            Mark::Blood(v) => format!("Bloodmarked by {}", v.name()),
        }
    }

    /// The mark an item's line names. The words are the trade site's
    /// (`Greater Forgemark (Weapons)`, `Bloodmarked by Komaki`): no copy of
    /// a marked item was at hand on 2026-12-26 to check the game writes the
    /// same.
    pub fn from_line(line: &str) -> Option<Mark> {
        let line = line.trim();
        if let Some(who) = line.strip_prefix("Bloodmarked by ") {
            return Vial::ALL
                .into_iter()
                .find(|v| who.trim() == v.name())
                .map(Mark::Blood);
        }
        [
            ("Forgemark", Mark::Forge(Tier::Normal)),
            ("Greater Forgemark", Mark::Forge(Tier::Greater)),
            ("Perfect Forgemark", Mark::Forge(Tier::Perfect)),
            ("Upgrading Forgemark", Mark::Upgrade),
        ]
        .into_iter()
        .find(|(words, _)| {
            line.strip_prefix(words)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(" ("))
        })
        .map(|(_, m)| m)
    }
}

/// A material: the mark it leaves, and on what.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Material {
    pub mark: Mark,
    /// The items it takes; `None` for a Bloodvial, which takes those it has
    /// modifiers for ([`Blood::pool`]).
    pub slot: Option<ForgeSlot>,
}

const REFORGE: &str = "Metadata/Items/Currency/ConquerorsReforge";

impl Material {
    /// The material with this game id. The jewels' two aren't simulated (no
    /// jewel is), nor the quest's copy of the Resin.
    pub fn from_id(id: &str) -> Option<Material> {
        let rest = id.strip_prefix(REFORGE)?;
        let vial = match rest {
            "Karui" => Some(Vial::Komaki),
            "Ezomyte" => Some(Vial::Eldra),
            "Maraketh" => Some(Vial::Rithva),
            "VampireJewellery" => Some(Vial::Sevira),
            _ => None,
        };
        if let Some(v) = vial {
            return Some(Material {
                mark: Mark::Blood(v),
                slot: None,
            });
        }
        let (slot, kind) = [
            ("Weapon", ForgeSlot::Weapon),
            ("Armour", ForgeSlot::Armour),
            ("Jewellery", ForgeSlot::Jewellery),
        ]
        .into_iter()
        .find_map(|(word, slot)| Some((slot, rest.strip_prefix(word)?)))?;
        // The game's `Low`, plain and `High` are the plain, Greater and
        // Perfect ones: Crimson, Sanguine and Sovereign Iron.
        let mark = match kind {
            "Low" => Mark::Forge(Tier::Normal),
            "" => Mark::Forge(Tier::Greater),
            "High" => Mark::Forge(Tier::Perfect),
            "ModTier" => Mark::Upgrade,
            _ => return None,
        };
        Some(Material {
            mark,
            slot: Some(slot),
        })
    }

    /// Why an item of this level can't take it, or `None`.
    pub fn level_refuses(self, item_level: u32) -> Option<String> {
        let most = match self.mark {
            Mark::Forge(Tier::Normal) => Some(64),
            Mark::Upgrade => Some(35),
            _ => None,
        };
        if let Some(most) = most.filter(|&m| item_level > m) {
            return Some(format!("Takes items of level {most} at most"));
        }
        let least = self.mark.min_level();
        (item_level < least).then(|| format!("Needs an item of level {least} or more"))
    }
}

/// A Bloodforged modifier: where it can be, and whose.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BloodMod {
    id: String,
    /// The base tags it goes by, in order: the first the base has says
    /// whether it can be there.
    tags: Vec<(String, bool)>,
    vials: Vec<Vial>,
}

/// Which Bloodforged modifiers each base takes. Path of Building's files
/// (made from the game's tables) say it, in the app's own copy; the
/// modifiers' ranges and words come from the game's files, as the rest's do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Blood {
    mods: Vec<BloodMod>,
    /// Each base's tags, by the game's base id.
    base_tags: HashMap<String, Vec<String>>,
}

static MOD_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^\s*\["(\w+)"\] = \{.*?weightKey = \{(.*?)\}, weightVal = \{(.*?)\}, modTags = \{(.*?)\}"#,
    )
    .expect("a fixed pattern")
});
static BASE_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^itemBases\["([^"]+)"\]"#).expect("a fixed pattern"));

impl Blood {
    /// Reads `Data/ModBloodmarked.lua` and the `Data/Bases/*.lua` files.
    pub fn parse_pob<'a>(mods: &str, bases: impl IntoIterator<Item = &'a str>) -> Blood {
        let words = |list: &str| -> Vec<String> {
            list.split(',')
                .map(|w| w.trim().trim_matches('"').to_owned())
                .filter(|w| !w.is_empty())
                .collect()
        };
        let mods = mods
            .lines()
            .filter_map(|line| {
                let c = MOD_LINE.captures(line)?;
                let tags = words(&c[4]);
                Some(BloodMod {
                    id: c[1].to_owned(),
                    tags: words(&c[2])
                        .into_iter()
                        .zip(words(&c[3]).iter().map(|w| w != "0"))
                        .collect(),
                    vials: Vial::ALL
                        .into_iter()
                        .filter(|v| tags.iter().any(|t| t == v.tag()))
                        .collect(),
                })
            })
            .collect();
        let mut base_tags = HashMap::new();
        for text in bases {
            let mut base: Option<String> = None;
            for line in text.lines() {
                if let Some(c) = BASE_LINE.captures(line) {
                    base = Some(c[1].to_owned());
                } else if let Some(list) = line.trim().strip_prefix("tags = {")
                    && let Some(id) = base.take()
                {
                    let tags = list
                        .split(',')
                        .filter_map(|t| t.trim().strip_suffix("= true"))
                        .map(|t| t.trim().to_owned())
                        .collect();
                    base_tags.insert(id, tags);
                }
            }
        }
        Blood { mods, base_tags }
    }

    /// Whether the list isn't in (no copy of Path of Building yet).
    pub fn is_empty(&self) -> bool {
        self.mods.is_empty() || self.base_tags.is_empty()
    }

    /// The modifiers (the game's ids) a Bloodmark can become on `base`:
    /// `vial`'s, or every vial's.
    pub fn pool(&self, base_id: &str, vial: Option<Vial>) -> Vec<&str> {
        let Some(tags) = self.base_tags.get(base_id) else {
            return Vec::new();
        };
        self.mods
            .iter()
            .filter(|m| vial.is_none_or(|v| m.vials.contains(&v)))
            .filter(|m| {
                m.tags
                    .iter()
                    .find(|(t, _)| tags.contains(t))
                    .is_some_and(|(_, yes)| *yes)
            })
            .map(|m| m.id.as_str())
            .collect()
    }
}

/// The side a Bloodvial marks: every Bloodforged modifier is a suffix.
pub const BLOOD_SIDE: Affix = Affix::Suffix;

#[cfg(test)]
mod tests {
    use super::*;

    /// In the shape of Path of Building's generated files (hand-written).
    const MODS: &str = r#"return {
	["BloodAny"] = { type = "Suffix", affix = "of Blood", "Strikes deal Splash Damage", statOrder = { 1 }, level = 65, group = "A", weightKey = { "mace", "sword", "default", }, weightVal = { 1, 1, 0 }, modTags = { "conquerors_karui_mod", "attack" }, tradeHashes = { [1] = { "x" }, } },
	["BloodTwoHand"] = { type = "Suffix", affix = "of Blood", "y", statOrder = { 1 }, level = 65, group = "B", weightKey = { "one_hand_weapon", "sword", "default", }, weightVal = { 0, 1, 0 }, modTags = { "conquerors_karui_mod" }, tradeHashes = { } },
	["BloodAmuletBoth"] = { type = "Suffix", affix = "of Blood", "z", statOrder = { 1 }, level = 65, group = "C", weightKey = { "amulet", "default", }, weightVal = { 1, 0 }, modTags = { "conquerors_maraketh_mod", "conquerors_vampire_mod" }, tradeHashes = { } },
	["BloodAmuletSevira"] = { type = "Suffix", affix = "of Blood", "w", statOrder = { 1 }, level = 65, group = "D", weightKey = { "amulet", "default", }, weightVal = { 1, 0 }, modTags = { "conquerors_vampire_mod" }, tradeHashes = { } },
}"#;
    const BASES: &str = r#"itemBases["Sword1"] = {
	name = "Blade",
	tags = { default = true, one_hand_weapon = true, sword = true, },
}
itemBases["Sword2"] = {
	name = "Greatblade",
	tags = { default = true, sword = true, two_hand_weapon = true, },
}
itemBases["Amulet1"] = {
	tags = { amulet = true, default = true, },
}"#;

    #[test]
    fn bloodforged_modifiers_go_by_the_bases_tags_in_order_and_the_vial() {
        let b = Blood::parse_pob(MODS, [BASES]);
        assert!(!b.is_empty());
        assert_eq!(b.pool("Sword1", None), ["BloodAny"], "not one-handed");
        assert_eq!(b.pool("Sword2", None), ["BloodAny", "BloodTwoHand"]);
        assert_eq!(b.pool("Amulet1", Some(Vial::Rithva)), ["BloodAmuletBoth"]);
        assert_eq!(
            b.pool("Amulet1", Some(Vial::Sevira)),
            ["BloodAmuletBoth", "BloodAmuletSevira"]
        );
        assert!(b.pool("Sword1", Some(Vial::Eldra)).is_empty());
        assert!(b.pool("Unknown", None).is_empty());
        assert!(Blood::default().is_empty());
    }

    #[test]
    fn materials_are_known_by_the_games_ids() {
        let m = |id: &str| Material::from_id(&format!("{REFORGE}{id}"));
        assert_eq!(
            m("WeaponHigh"),
            Some(Material {
                mark: Mark::Forge(Tier::Perfect),
                slot: Some(ForgeSlot::Weapon)
            })
        );
        assert_eq!(
            m("Jewellery").map(|m| m.mark),
            Some(Mark::Forge(Tier::Greater))
        );
        assert_eq!(m("ArmourModTier").map(|m| m.mark), Some(Mark::Upgrade));
        assert_eq!(m("Karui").map(|m| m.mark), Some(Mark::Blood(Vial::Komaki)));
        // Jewels aren't simulated; the quest's Resin is the Resin again.
        for id in ["Jewel", "VampireJewel", "WeaponLowQuest"] {
            assert_eq!(m(id), None, "{id}");
        }
    }

    #[test]
    fn materials_keep_to_the_item_levels() {
        let m = |mark| Material { mark, slot: None };
        let plain = m(Mark::Forge(Tier::Normal));
        assert_eq!(plain.level_refuses(64), None);
        assert!(plain.level_refuses(65).is_some());
        let perfect = m(Mark::Forge(Tier::Perfect));
        assert!(perfect.level_refuses(49).is_some());
        assert_eq!(perfect.level_refuses(82), None);
        assert!(m(Mark::Upgrade).level_refuses(36).is_some());
    }

    #[test]
    fn marks_are_read_from_the_trade_sites_words() {
        for (line, mark) in [
            ("Forgemark (Weapons)", Some(Mark::Forge(Tier::Normal))),
            (
                "Greater Forgemark (Jewellery)",
                Some(Mark::Forge(Tier::Greater)),
            ),
            ("Upgrading Forgemark", Some(Mark::Upgrade)),
            ("Bloodmarked by Eldra", Some(Mark::Blood(Vial::Eldra))),
            ("Forgemarked for death", None),
            ("+12 to Strength", None),
        ] {
            assert_eq!(Mark::from_line(line), mark, "{line}");
        }
    }
}
