//! Omens: while one is active, the next orb of its kind behaves
//! differently (adds only prefixes, removes two modifiers...). Their names
//! and the game's own text come from the game's files (`OmenDef`); what
//! each does follows the game's text, and Craft of Exile's simulator where
//! the text leaves room (an Omen of Sinistral Alchemy fills the prefixes,
//! then the fourth mod is a suffix; Homogenising matches the tags the game
//! shows).

use serde::{Deserialize, Serialize};

use super::Affix;
use super::orbs::OrbKind;

/// An omen as the game's files have it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OmenDef {
    /// The base item's id: `Metadata/Items/Currency/OmenOnExaltAddTwoMods`.
    pub id: String,
    /// `Omen of Greater Exaltation`.
    pub name: String,
    /// What it does, in the game's words.
    pub text: String,
}

/// The omens the simulator knows how to apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OmenKind {
    Whittling,
    SinistralErasure,
    DextralErasure,
    SinistralAlchemy,
    DextralAlchemy,
    SinistralCoronation,
    DextralCoronation,
    HomogenisingCoronation,
    GreaterExaltation,
    SinistralExaltation,
    DextralExaltation,
    HomogenisingExaltation,
    GreaterAnnulment,
    SinistralAnnulment,
    DextralAnnulment,
}

impl OmenKind {
    pub const ALL: [OmenKind; 15] = [
        OmenKind::Whittling,
        OmenKind::SinistralErasure,
        OmenKind::DextralErasure,
        OmenKind::SinistralAlchemy,
        OmenKind::DextralAlchemy,
        OmenKind::SinistralCoronation,
        OmenKind::DextralCoronation,
        OmenKind::HomogenisingCoronation,
        OmenKind::GreaterExaltation,
        OmenKind::SinistralExaltation,
        OmenKind::DextralExaltation,
        OmenKind::HomogenisingExaltation,
        OmenKind::GreaterAnnulment,
        OmenKind::SinistralAnnulment,
        OmenKind::DextralAnnulment,
    ];

    /// The game's base item id.
    pub fn id(self) -> &'static str {
        match self {
            OmenKind::Whittling => "Metadata/Items/Currency/OmenOnChaosLowestLevelMod",
            OmenKind::SinistralErasure => "Metadata/Items/Currency/OmenOnChaosPrefix",
            OmenKind::DextralErasure => "Metadata/Items/Currency/OmenOnChaosSuffix",
            OmenKind::SinistralAlchemy => "Metadata/Items/Currency/OmenOnAlchemyMaximumPrefixes",
            OmenKind::DextralAlchemy => "Metadata/Items/Currency/OmenOnAlchemyMaximumSuffixes",
            OmenKind::SinistralCoronation => "Metadata/Items/Currency/OmenOnRegalPrefix",
            OmenKind::DextralCoronation => "Metadata/Items/Currency/OmenOnRegalSuffix",
            OmenKind::HomogenisingCoronation => {
                "Metadata/Items/Currency/OmenOnRegalAddExistingModType"
            }
            OmenKind::GreaterExaltation => "Metadata/Items/Currency/OmenOnExaltAddTwoMods",
            OmenKind::SinistralExaltation => "Metadata/Items/Currency/OmenOnExaltAddPrefixes",
            OmenKind::DextralExaltation => "Metadata/Items/Currency/OmenOnExaltAddSuffixes",
            OmenKind::HomogenisingExaltation => {
                "Metadata/Items/Currency/OmenOnExaltAddExistingModType"
            }
            OmenKind::GreaterAnnulment => "Metadata/Items/Currency/OmenOnAnnulRemoveTwoMods",
            OmenKind::SinistralAnnulment => "Metadata/Items/Currency/OmenOnAnnulRemovePrefixes",
            OmenKind::DextralAnnulment => "Metadata/Items/Currency/OmenOnAnnulRemoveSuffixes",
        }
    }

    /// The orb it changes (whatever its tier).
    pub fn orb(self) -> OrbKind {
        match self {
            OmenKind::Whittling | OmenKind::SinistralErasure | OmenKind::DextralErasure => {
                OrbKind::Chaos
            }
            OmenKind::SinistralAlchemy | OmenKind::DextralAlchemy => OrbKind::Alchemy,
            OmenKind::SinistralCoronation
            | OmenKind::DextralCoronation
            | OmenKind::HomogenisingCoronation => OrbKind::Regal,
            OmenKind::GreaterExaltation
            | OmenKind::SinistralExaltation
            | OmenKind::DextralExaltation
            | OmenKind::HomogenisingExaltation => OrbKind::Exalted,
            OmenKind::GreaterAnnulment
            | OmenKind::SinistralAnnulment
            | OmenKind::DextralAnnulment => OrbKind::Annulment,
        }
    }

    /// The side a Sinistral (prefixes) or Dextral (suffixes) omen keeps to.
    pub fn side(self) -> Option<Affix> {
        match self {
            OmenKind::SinistralErasure
            | OmenKind::SinistralAlchemy
            | OmenKind::SinistralCoronation
            | OmenKind::SinistralExaltation
            | OmenKind::SinistralAnnulment => Some(Affix::Prefix),
            OmenKind::DextralErasure
            | OmenKind::DextralAlchemy
            | OmenKind::DextralCoronation
            | OmenKind::DextralExaltation
            | OmenKind::DextralAnnulment => Some(Affix::Suffix),
            _ => None,
        }
    }

    /// Whether the two can't be active together: the Sinistral and Dextral
    /// omens of one orb (as Craft of Exile has it).
    pub fn rivals(self, other: OmenKind) -> bool {
        self != other
            && self.orb() == other.orb()
            && self.side().is_some()
            && other.side().is_some()
    }

    /// The kind with this game id.
    pub fn from_id(id: &str) -> Option<OmenKind> {
        OmenKind::ALL.into_iter().find(|k| k.id() == id)
    }
}

/// How the active omens change one use of an orb.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rule {
    /// Adds only mods of this side.
    pub add_only: Option<Affix>,
    /// Adds mods of this side while it has room, then of the other (an
    /// Alchemy's maximum prefixes or suffixes).
    pub fill_first: Option<Affix>,
    /// Adds only mods sharing a shown tag with a mod already on the item.
    pub homogenise: bool,
    /// Removes only mods of this side.
    pub remove_only: Option<Affix>,
    /// Removes only the lowest-level mod (any of them, if tied).
    pub lowest: bool,
    /// Adds one more mod (Greater Exaltation).
    pub extra_add: bool,
    /// Removes one more mod (Greater Annulment).
    pub extra_remove: bool,
}

impl Rule {
    pub fn of(omens: &[OmenKind]) -> Rule {
        let mut r = Rule::default();
        for &o in omens {
            match o {
                OmenKind::Whittling => r.lowest = true,
                OmenKind::SinistralErasure
                | OmenKind::DextralErasure
                | OmenKind::SinistralAnnulment
                | OmenKind::DextralAnnulment => r.remove_only = o.side(),
                OmenKind::SinistralAlchemy | OmenKind::DextralAlchemy => r.fill_first = o.side(),
                OmenKind::SinistralCoronation
                | OmenKind::DextralCoronation
                | OmenKind::SinistralExaltation
                | OmenKind::DextralExaltation => r.add_only = o.side(),
                OmenKind::HomogenisingCoronation | OmenKind::HomogenisingExaltation => {
                    r.homogenise = true
                }
                OmenKind::GreaterExaltation => r.extra_add = true,
                OmenKind::GreaterAnnulment => r.extra_remove = true,
            }
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_omen_has_its_orb_side_and_rivals() {
        assert_eq!(
            OmenKind::from_id(OmenKind::Whittling.id()),
            Some(OmenKind::Whittling)
        );
        assert_eq!(OmenKind::SinistralCoronation.orb(), OrbKind::Regal);
        assert!(OmenKind::SinistralExaltation.rivals(OmenKind::DextralExaltation));
        assert!(!OmenKind::SinistralExaltation.rivals(OmenKind::GreaterExaltation));
        assert!(!OmenKind::SinistralExaltation.rivals(OmenKind::DextralAnnulment));
        // Whittling and an Erasure go together.
        assert!(!OmenKind::Whittling.rivals(OmenKind::SinistralErasure));
        let r = Rule::of(&[OmenKind::Whittling, OmenKind::DextralErasure]);
        assert_eq!((r.lowest, r.remove_only), (true, Some(Affix::Suffix)));
        assert!(Rule::of(&[OmenKind::GreaterExaltation]).extra_add);
        assert_eq!(
            Rule::of(&[OmenKind::SinistralAlchemy]).fill_first,
            Some(Affix::Prefix)
        );
    }
}
