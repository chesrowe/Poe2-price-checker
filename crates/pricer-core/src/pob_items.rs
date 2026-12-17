//! The Items window: Path of Building's Items tab for the build in use
//! (the character being played): what each slot wears, and every item the
//! build has with the slots it can go in, as `pob-calc`'s `items` answers.

use serde::{Deserialize, Serialize};

use crate::pob::{CalcBuild, Edits};

/// The helper's answer to `items`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemsInfo {
    #[serde(flatten)]
    pub build: CalcBuild,
    /// The slots PoB shows, in its order.
    #[serde(default)]
    pub slots: Vec<SlotWorn>,
    /// Every item the build has.
    #[serde(default)]
    pub items: Vec<BuildItem>,
    #[serde(default)]
    pub edits: Edits,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SlotWorn {
    pub slot: String,
    #[serde(default)]
    pub item: Option<BuildItem>,
}

/// An item of the build, by PoB's id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BuildItem {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    /// `NORMAL`, `MAGIC`, `RARE`, `UNIQUE`, `RELIC`.
    #[serde(default)]
    pub rarity: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    /// The slots (of those shown) it can go in.
    #[serde(default)]
    pub slots: Vec<String>,
    /// Its text, as PoB's "Edit..." shows it.
    #[serde(default)]
    pub raw: String,
}

impl ItemsInfo {
    /// The build's items that can go in `slot`, but the one worn there.
    pub fn for_slot(&self, slot: &str) -> Vec<&BuildItem> {
        let worn = self
            .slots
            .iter()
            .find(|s| s.slot == slot)
            .and_then(|s| s.item.as_ref())
            .map(|i| i.id);
        self.items
            .iter()
            .filter(|i| Some(i.id) != worn && i.slots.iter().any(|s| s == slot))
            .collect()
    }

    /// The slot an item is worn in, if any.
    pub fn worn_in(&self, id: u32) -> Option<&str> {
        self.slots
            .iter()
            .find(|s| s.item.as_ref().is_some_and(|i| i.id == id))
            .map(|s| s.slot.as_str())
    }
}

/// The kind of slot an item's class (the game's "Item Class:" line) goes
/// in, as PoB names its slots without their number.
fn slot_kind(class: &str) -> &'static str {
    let class = class.trim().to_lowercase();
    match class.as_str() {
        "rings" => "Ring",
        "amulets" => "Amulet",
        "belts" => "Belt",
        "helmets" => "Helmet",
        "body armours" => "Body Armour",
        "gloves" => "Gloves",
        "boots" => "Boots",
        "charms" => "Charm",
        c if c.ends_with("flasks") => "Flask",
        "shields" | "bucklers" | "foci" | "quivers" => "Weapon 2",
        _ => "Weapon 1",
    }
}

impl ItemsInfo {
    /// The slot an item copied from the game most likely goes in, by its
    /// "Item Class:" line: the first empty one of its kind, or the first
    /// of its kind. `None` when the text names no class.
    pub fn slot_for_text(&self, text: &str) -> Option<&str> {
        let class = text
            .lines()
            .find_map(|l| l.trim().strip_prefix("Item Class:"))?;
        let kind = slot_kind(class);
        let of_kind = |s: &&SlotWorn| {
            s.slot == kind
                || s.slot
                    .strip_prefix(kind)
                    .is_some_and(|n| n.trim().parse::<u32>().is_ok())
        };
        self.slots
            .iter()
            .filter(of_kind)
            .find(|s| s.item.is_none())
            .or_else(|| self.slots.iter().find(of_kind))
            .map(|s| s.slot.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copied_item_goes_in_a_slot_of_its_class() {
        let info: ItemsInfo = serde_json::from_str(
            r#"{"slots":[{"slot":"Weapon 1","item":{"id":1}},{"slot":"Weapon 2"},
                {"slot":"Ring 1","item":{"id":2}},{"slot":"Ring 2"},{"slot":"Ring 3"},
                {"slot":"Body Armour","item":{"id":3}},{"slot":"Flask 1","item":{"id":4}},
                {"slot":"Flask 2","item":{"id":5}}]}"#,
        )
        .unwrap();
        let slot =
            |class: &str| info.slot_for_text(&format!("Item Class: {class}\nRarity: Rare\n"));
        assert_eq!(slot("Rings"), Some("Ring 2"));
        assert_eq!(slot("Body Armours"), Some("Body Armour"));
        assert_eq!(slot("Life Flasks"), Some("Flask 1"));
        assert_eq!(slot("Quivers"), Some("Weapon 2"));
        assert_eq!(slot("Crossbows"), Some("Weapon 1"));
        assert_eq!(slot("Amulets"), None);
        assert_eq!(info.slot_for_text("Rarity: Rare"), None);
    }

    #[test]
    fn items_for_a_slot_are_the_ones_that_fit_but_the_one_worn() {
        let info: ItemsInfo = serde_json::from_str(
            r#"{"ok":true,"slots":[{"slot":"Ring 1","item":{"id":22,"name":"Doom Loop, Breach Ring",
                  "rarity":"RARE","type":"Ring"}},{"slot":"Ring 2"},{"slot":"Helmet"}],
                "items":[{"id":22,"name":"Doom Loop, Breach Ring","rarity":"RARE","type":"Ring",
                  "slots":["Ring 1","Ring 2"]},
                  {"id":5,"name":"Sapphire Ring of the Penguin","rarity":"MAGIC","slots":["Ring 1","Ring 2"]},
                  {"id":11,"name":"Grim Grasp","slots":["Gloves"]}]}"#,
        )
        .unwrap();
        let ids = |slot| info.for_slot(slot).iter().map(|i| i.id).collect::<Vec<_>>();
        assert_eq!(ids("Ring 1"), [5]);
        assert_eq!(ids("Ring 2"), [22, 5]);
        assert!(ids("Helmet").is_empty());
        assert_eq!(info.worn_in(22), Some("Ring 1"));
        assert_eq!(info.worn_in(5), None);
        assert_eq!(
            info.slots[0].item.as_ref().unwrap().kind.as_deref(),
            Some("Ring")
        );
    }
}

/// PoB's unique database or base lists, as found: up to the asked number
/// of entries, how many matched, and every type there is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemDb {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub items: Vec<DbEntry>,
    #[serde(default)]
    pub count: usize,
    #[serde(default)]
    pub types: Vec<String>,
}

/// A unique (its name in PoB's database, its title) or a base (PoB's
/// label), its base, type, the slot it goes in and the level it needs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DbEntry {
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub slot: Option<String>,
    #[serde(default)]
    pub level: Option<u32>,
    #[serde(default)]
    pub source: Option<String>,
}

#[cfg(test)]
mod db_tests {
    use super::*;
    use crate::pob::{Change, NewItem};

    #[test]
    fn the_item_database_reads_as_pob_gives_it() {
        let db: ItemDb = serde_json::from_str(
            r#"{"kind":"unique","count":68,"types":["Ring"],"items":[{"name":"Andvarius, Gold Ring",
               "title":"Andvarius","base":"Gold Ring","type":"Ring","slot":"Ring 1","level":40}]}"#,
        )
        .unwrap();
        assert_eq!(db.items[0].title.as_deref(), Some("Andvarius"));
        assert_eq!(db.items[0].level, Some(40));
    }

    #[test]
    fn a_new_item_is_asked_for_as_pob_reads_it() {
        let c = Change::AddItem {
            item: NewItem::Unique {
                name: "Andvarius, Gold Ring".into(),
            },
            wear: true,
            slot: None,
        };
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"kind":"add_item","source":"unique",
                "name":"Andvarius, Gold Ring","wear":true})
        );
        assert_eq!(serde_json::from_value::<Change>(v).unwrap(), c);
        let t: Change = serde_json::from_str(
            r#"{"kind":"add_item","source":"text","item":"Rarity: Normal\nGold Ring"}"#,
        )
        .unwrap();
        assert!(matches!(
            t,
            Change::AddItem {
                item: NewItem::Text { .. },
                wear: false,
                ..
            }
        ));
    }
}
