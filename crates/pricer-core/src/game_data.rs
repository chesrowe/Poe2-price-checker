//! What the overlay reads out of the game's own data tables
//! (`pricer_bundle::tables` reads them; the app keeps them in its cache):
//! every area with its name, act and level, and every item the in-game
//! Currency Exchange trades with its category.

use serde::{Deserialize, Serialize};

/// An area (`worldareas`): `G1_4` is "The Grelwood", act 1, level 4.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AreaInfo {
    pub id: String,
    pub name: String,
    /// The act the game files it under: the campaign act for campaign
    /// areas (maps are under 10, hideouts under 1).
    pub act: u32,
    pub town: bool,
    pub waypoint: bool,
    pub level: u32,
}

/// An item of the Currency Exchange (`currencyexchange`): its name and the
/// exchange's category and subcategory ("Essences", "Greater Essences").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExchangeItem {
    pub name: String,
    pub category: String,
    pub subcategory: String,
}

/// A gem's picture (`BaseItemTypes` -> `ItemVisualIdentity`): "Viper
/// Strike" is `Art/2DItems/Gems/...dds`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GemArt {
    pub name: String,
    pub art: String,
}

/// An anoint (`BlightCraftingRecipes` -> `BlightCraftingResults` ->
/// `PassiveSkills`): the notable whose id is `node` (Path of Building's
/// `stringId`, "ailments38") is anointed with these three Distilled
/// Emotions, by their short names ("Paranoia", "Greed", "Isolation").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anoint {
    pub node: String,
    pub emotions: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameData {
    #[serde(default)]
    pub areas: Vec<AreaInfo>,
    #[serde(default)]
    pub exchange: Vec<ExchangeItem>,
    /// Every skill and support gem's picture.
    #[serde(default)]
    pub gem_art: Vec<GemArt>,
    /// Every other item's picture (gear, flasks, runes...), by its base
    /// name: EE2's list misses many.
    #[serde(default)]
    pub item_art: Vec<GemArt>,
    /// Every active skill's icon (the skill bar's), by the name the game
    /// shows: skills with no gem (granted by an item or the ascendancy)
    /// have one too.
    #[serde(default)]
    pub skill_art: Vec<GemArt>,
    /// Why the skills' icons weren't read (the rest still was).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_art_error: Option<String>,
    /// Why the gems' pictures weren't read (the rest still was).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gem_art_error: Option<String>,
    /// Every notable an anoint gives, with its emotions.
    #[serde(default)]
    pub anoints: Vec<Anoint>,
    /// Why the anoints weren't read (the rest still was).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anoint_error: Option<String>,
}

impl GameData {
    /// The area with this id (as the game's log writes it).
    pub fn area(&self, id: &str) -> Option<&AreaInfo> {
        self.areas.iter().find(|a| a.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_are_found_by_id_and_old_caches_still_load() {
        let data = GameData {
            areas: vec![AreaInfo {
                id: "G1_4".into(),
                name: "The Grelwood".into(),
                act: 1,
                town: false,
                waypoint: true,
                level: 4,
            }],
            exchange: Vec::new(),
            gem_art: Vec::new(),
            item_art: Vec::new(),
            gem_art_error: None,
            skill_art: Vec::new(),
            skill_art_error: None,
            anoints: Vec::new(),
            anoint_error: None,
        };
        assert_eq!(
            data.area("G1_4").map(|a| a.name.as_str()),
            Some("The Grelwood")
        );
        assert_eq!(data.area("G1_5"), None);
        let empty: GameData = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, GameData::default());
    }
}
