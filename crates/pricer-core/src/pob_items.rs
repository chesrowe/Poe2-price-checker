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

#[cfg(test)]
mod tests {
    use super::*;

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
