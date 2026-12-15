//! The crafting simulator: an item's mods, the game's mod pool for its
//! base, and what each orb can do to it.
//!
//! Two sources, kept apart:
//!
//! - The game's own files (`pricer_bundle::craft_tables`): every mod's
//!   tiers, levels, value ranges, families and text. Exact.
//! - Craft of Exile's data ([`coe`]): which mods each base can roll, and
//!   their weights. The game's client holds neither (its weight lists are
//!   empty in 1.0; the real weights are on GGG's servers): these are
//!   community estimates, worked out with recombinators and trade
//!   listings, and the window says so.
//!
//! An orb lists every outcome it can have; the person picks one, or rolls
//! one by the estimated weights.

pub mod coe;
pub mod desc;
pub mod item;
pub mod kit;
pub mod omens;
pub mod orbs;
pub mod pool;
pub mod priced;
pub mod session;

use serde::{Deserialize, Serialize};

pub use orbs::Orb;

/// Prefix or suffix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Affix {
    Prefix,
    Suffix,
}

impl Affix {
    pub fn label(self) -> &'static str {
        match self {
            Affix::Prefix => "Prefix",
            Affix::Suffix => "Suffix",
        }
    }
}

/// One stat of a mod and the range it rolls in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatRange {
    pub id: String,
    pub min: i64,
    pub max: i64,
}

/// A mod of the game's `Mods` table that can roll as a prefix or suffix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModDef {
    /// The game's id, e.g. `Strength8`.
    pub id: String,
    /// The affix name the item shows, e.g. `of the Titan`.
    pub name: String,
    pub affix: Affix,
    /// The item level it needs.
    pub level: u32,
    /// Its families: an item has at most one mod of a family.
    pub families: Vec<String>,
    pub stats: Vec<StatRange>,
}

/// An item base of the game's `BaseItemTypes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaseDef {
    /// The game's id, e.g. `Metadata/Items/Rings/FourRing1`.
    pub id: String,
    pub name: String,
    /// The item class's name, e.g. `Rings`.
    pub class: String,
    pub drop_level: u32,
}

/// What the simulator reads from the game: the gear mods that roll as
/// prefixes and suffixes, the gear bases, the descriptions of the mods'
/// stats, and the Greater and Perfect orbs' levels.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CraftData {
    pub mods: Vec<ModDef>,
    pub bases: Vec<BaseDef>,
    pub descriptions: Vec<desc::Description>,
    /// Each orb tier's lowest mod level, from the game (`Greater Exalted
    /// Orb`: 35). An orb missing here isn't offered.
    pub orb_levels: Vec<(String, u32)>,
    /// The omens the simulator applies, as the game names and describes
    /// them.
    #[serde(default)]
    pub omens: Vec<CurrencyDef>,
    /// The essences and alloys, as the game names and describes them (what
    /// each adds is Craft of Exile's).
    #[serde(default)]
    pub essences: Vec<CurrencyDef>,
}

/// An omen, essence or alloy as the game's files have it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrencyDef {
    /// The base item's id: `Metadata/Items/Currency/OmenOnExaltAddTwoMods`.
    pub id: String,
    /// `Omen of Greater Exaltation`.
    pub name: String,
    /// What it does, in the game's words.
    pub text: String,
}

impl CraftData {
    pub fn base(&self, name: &str) -> Option<&BaseDef> {
        self.bases.iter().find(|b| b.name == name)
    }

    pub fn mod_by_id(&self, id: &str) -> Option<&ModDef> {
        self.mods.iter().find(|m| m.id == id)
    }
}
