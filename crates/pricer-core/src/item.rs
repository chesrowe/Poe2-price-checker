//! What the parser makes of an item's clipboard text.

use serde::{Serialize, Serializer};

/// An item as the game's advanced copy describes it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParsedItem {
    /// `Item Class:`, e.g. `Bows`. Some copies (gems) have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    pub rarity: Rarity,
    /// The item's own name: a rare's or unique's name, else the whole name line.
    pub name: String,
    /// The base type, as the trade site's `type` names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_level: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stack_size: Option<StackSize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality: Option<Quality>,
    pub flags: Flags,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unidentified_tier: Option<u32>,
    pub properties: Properties,
    #[serde(skip_serializing_if = "Requirements::is_empty")]
    pub requirements: Requirements,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mods: Vec<ParsedMod>,
    /// `Grants Skill:` lines, e.g. `Level 17 Purity of Lightning`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub granted_skills: Vec<String>,
    /// The price note a seller set (`Note: ~b/o 1 exalted`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Sections of prose kept as they are: flavour text, help and gem descriptions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub text_sections: Vec<String>,
    /// Lines the parser expected to understand and didn't.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unparsed_lines: Vec<String>,
    /// The text as the game copied it (for Craft of Exile's "Import item").
    #[serde(skip)]
    pub copied: String,
}

impl ParsedItem {
    /// Every roll of every mod, in order.
    pub fn values(&self) -> impl Iterator<Item = &Roll> {
        self.mods
            .iter()
            .flat_map(|m| m.lines.iter())
            .flat_map(|l| l.rolls.iter())
    }
}

/// `Rarity:`. Text the parser doesn't know is kept in [`Rarity::Other`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rarity {
    Normal,
    Magic,
    Rare,
    Unique,
    Gem,
    Currency,
    DivinationCard,
    Quest,
    Other(String),
}

impl Rarity {
    pub fn from_text(text: &str) -> Self {
        match text {
            "Normal" => Self::Normal,
            "Magic" => Self::Magic,
            "Rare" => Self::Rare,
            "Unique" => Self::Unique,
            "Gem" => Self::Gem,
            "Currency" => Self::Currency,
            "Divination Card" => Self::DivinationCard,
            "Quest" => Self::Quest,
            other => Self::Other(other.to_owned()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::Normal => "Normal",
            Self::Magic => "Magic",
            Self::Rare => "Rare",
            Self::Unique => "Unique",
            Self::Gem => "Gem",
            Self::Currency => "Currency",
            Self::DivinationCard => "Divination Card",
            Self::Quest => "Quest",
            Self::Other(text) => text,
        }
    }
}

impl Serialize for Rarity {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StackSize {
    pub value: u32,
    pub max: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Quality {
    pub value: u32,
    /// What the quality applies to, for `Quality (Attack Modifiers): +N%`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applies_to: Option<String>,
}

/// The standalone marker lines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Flags {
    pub corrupted: bool,
    pub twice_corrupted: bool,
    pub mirrored: bool,
    pub unidentified: bool,
    pub sanctified: bool,
    pub fractured: bool,
    pub unmodifiable: bool,
    /// The copy said "You cannot use this item".
    pub cannot_use: bool,
}

/// The item's property lines.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Properties {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub armour: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evasion: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy_shield: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block_chance: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spirit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub physical_damage: Option<DamageRange>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub elemental_damage: Vec<ElementalDamage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chaos_damage: Option<DamageRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub critical_hit_chance: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attacks_per_second: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reload_time: Option<f64>,
    /// `Sockets:` as written, e.g. `S S`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sockets: Option<String>,
    /// Rune sockets: the `S` in `Sockets:`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rune_sockets: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charm_slots: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gem_level: Option<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gem_tags: Vec<String>,
    /// From `Waystone Tier:`, or the base type's `(Tier N)`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waystone_tier: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area_level: Option<u32>,
    /// What a flask or charm does: `Lasts 3.40 Seconds`, `Currently has 0 Charges`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<String>,
    /// Other `Name: value` lines, in order (waystone bonuses, gem costs...).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub other: Vec<Property>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DamageRange {
    pub min: u32,
    pub max: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Element {
    Fire,
    Cold,
    Lightning,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ElementalDamage {
    pub element: Element,
    pub min: u32,
    pub max: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Property {
    pub name: String,
    pub value: String,
}

/// `Requires:`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Requirements {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub str: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dex: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub int: Option<u32>,
    /// Anything else required, e.g. a gem's `Spear, Bow, Crossbow`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub other: Vec<String>,
}

impl Requirements {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// One modifier: a `{ ... }` header and the lines under it, or a run of
/// header-less lines marked `(rune)`, `(enchant)` and the like.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParsedMod {
    pub kind: ModKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub affix: Option<Affix>,
    /// The affix's name, e.g. `of Radiance`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// A unique's mod (`Unique Modifier`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unique: bool,
    /// Added by corruption (`Corruption Enhancement`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub from_corruption: bool,
    pub lines: Vec<ModLine>,
}

/// Which trade stat group a mod belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ModKind {
    Explicit,
    Implicit,
    Rune,
    Enchant,
    Desecrated,
    Crafted,
    Fractured,
    /// A trade site total over several mods ([`crate::pseudo`]); never parsed.
    Pseudo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Affix {
    Prefix,
    Suffix,
}

/// One line of a mod, with its roll ranges taken out of the text.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModLine {
    /// The line as the plain copy shows it: `Adds 5 to 82 Lightning Damage`.
    pub text: String,
    /// Every number in `text`, in order, with its range where the copy gave one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rolls: Vec<Roll>,
    /// Marked `— Unscalable Value`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unscalable: bool,
    /// Marked `(augmented)`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub augmented: bool,
}

/// A number in a mod line: `5(1-5)` is value 5 in the range 1 to 5.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Roll {
    pub value: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}
