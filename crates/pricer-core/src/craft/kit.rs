//! Everything the simulator needs, loaded once: the game's data, its stat
//! descriptions ready to show, Craft of Exile's pools and weights, and an
//! index of the mods by id (a base's pool is looked up by it).

use std::collections::HashMap;

use super::coe::CoeData;
use super::desc::Descriptions;
use super::pool::{self, Entry};
use super::session::Session;
use super::{BaseDef, CraftData, ModDef};
use crate::item::ParsedItem;

pub struct Kit {
    pub data: CraftData,
    pub descriptions: Descriptions,
    pub coe: CoeData,
    /// Uniques' mods (Path of Building's list; empty without it).
    pub uniques: Vec<super::uniques::UniqueDef>,
    index: HashMap<String, usize>,
}

/// A base's pool, by place in [`Kit::data`]'s mods, with the weights.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pool {
    ids: Vec<(usize, u32)>,
    /// Craft of Exile's mods for the base that the game's files don't have
    /// as prefixes or suffixes (corruption and essence mods, say).
    pub missing: usize,
}

impl Pool {
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

impl Kit {
    pub fn new(data: CraftData, coe: CoeData) -> Kit {
        let index = data
            .mods
            .iter()
            .enumerate()
            .map(|(i, m)| (m.id.clone(), i))
            .collect();
        Kit {
            descriptions: Descriptions::new(data.descriptions.clone()),
            data,
            coe,
            uniques: Vec::new(),
            index,
        }
    }

    pub fn pool(&self, base: &BaseDef) -> Pool {
        let (entries, missing) = pool::pool_for(&self.data, &self.coe, base);
        Pool {
            ids: entries
                .iter()
                .filter_map(|e| Some((*self.index.get(&e.m.id)?, e.weight)))
                .collect(),
            missing,
        }
    }

    /// The game's mod with this id.
    pub fn find(&self, id: &str) -> Option<&ModDef> {
        self.data.mods.get(*self.index.get(id)?)
    }

    /// The pool's entries, to hand to the session.
    pub fn entries(&self, pool: &Pool) -> Vec<Entry<'_>> {
        pool.ids
            .iter()
            .map(|&(i, weight)| Entry {
                m: &self.data.mods[i],
                weight,
                tags: self.coe.tags_of(&self.data.mods[i].id),
            })
            .collect()
    }

    /// A session on a checked item, and its base's pool.
    pub fn open(&self, item: &ParsedItem) -> Result<(Session, Pool), String> {
        let (craft, base) =
            super::item::from_parsed(item, &self.data, &self.coe, &self.descriptions)?;
        let pool = self.pool(base);
        Ok((Session::new(craft, base.clone()), pool))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::craft::orbs::Rarity;
    use crate::craft::{Affix, StatRange, desc};

    #[test]
    fn a_checked_magic_ring_opens_with_its_mod_matched() {
        let strength = |id: &str, name: &str, level, min, max| ModDef {
            id: id.into(),
            name: name.into(),
            affix: Affix::Suffix,
            level,
            families: vec!["Strength".into()],
            stats: vec![StatRange {
                id: "additional_strength".into(),
                min,
                max,
            }],
            enchant: false,
        };
        let data = CraftData {
            mods: vec![
                strength("Strength1", "of the Brute", 1, 5, 8),
                strength("Strength2", "of the Wrestler", 11, 9, 12),
            ],
            bases: vec![BaseDef {
                id: "Metadata/Items/Rings/Ring1".into(),
                name: "Iron Ring".into(),
                class: "Rings".into(),
                drop_level: 1,
            }],
            descriptions: desc::parse(
                "description\n\t1 additional_strength\n\t1\n\t\t# \"{0:+d} to Strength\"\n",
                |_| true,
            ),
            orb_levels: vec![],
            omens: vec![],
            essences: vec![],
            currencies: vec![],
            blood: Default::default(),
        };
        let mut coe = CoeData::default();
        coe.base_class
            .insert("Metadata/Items/Rings/Ring1".into(), 7);
        coe.class_mods.insert(
            7,
            vec![
                ("Strength1".into(), 1000),
                ("Strength2".into(), 1000),
                ("Corrupted9".into(), 5),
            ],
        );
        let kit = Kit::new(data, coe);
        let item = crate::parse::parse(
            "Item Class: Rings\nRarity: Magic\nIron Ring of the Wrestler\n--------\n\
             Item Level: 40\n--------\n\
             { Suffix Modifier \"of the Wrestler\" (Tier: 1) }\n+11 to Strength\n",
        )
        .unwrap();
        let (session, pool) = kit.open(&item).unwrap();
        assert_eq!(pool.missing, 1);
        assert_eq!(kit.entries(&pool).len(), 2);
        assert_eq!(kit.find("Strength2").unwrap().name, "of the Wrestler");
        assert_eq!(session.item.rarity, Rarity::Magic);
        assert_eq!(session.item.item_level, 40);
        let m = &session.item.mods[0];
        assert_eq!(
            (m.id.as_deref(), m.values.as_slice()),
            (Some("Strength2"), &[11][..])
        );
    }
}
