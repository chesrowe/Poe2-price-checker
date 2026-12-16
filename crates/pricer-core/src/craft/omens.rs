//! Omens: while one is active, the next orb of its kind behaves
//! differently (adds only prefixes, removes two modifiers...). Their names
//! and the game's own text come from the game's files (`CurrencyDef`); what
//! each does follows the game's text, and Craft of Exile's simulator where
//! the text leaves room (an Omen of Sinistral Alchemy fills the prefixes,
//! then the fourth mod is a suffix; Homogenising matches the tags the game
//! shows).

use super::Affix;
use super::coe::Lich;
use super::orbs::OrbKind;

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
    SinistralCrystallisation,
    DextralCrystallisation,
    /// A Vaal Orb always changes the item.
    Corruption,
    /// An Orb of Annulment removes only desecrated mods.
    Light,
    /// A reveal's options can be rolled again once.
    AbyssalEchoes,
    /// A weapon or jewellery desecration offers an Ulaman mod.
    Sovereign,
    /// ... an Amanamu mod.
    Liege,
    /// ... a Kurgal mod.
    Blackblooded,
    /// A desecration replaces every mod with Unrevealed ones and corrupts.
    Putrefaction,
    /// A desecration adds a prefix.
    SinistralNecromancy,
    /// A desecration adds a suffix.
    DextralNecromancy,
}

/// What an omen changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    /// The next orb of this kind, whatever its tier.
    Orb(OrbKind),
    /// The next essence that removes a mod (Perfect, Corrupted, alloys).
    Essence,
    /// The next bone.
    Desecration,
    /// The next reveal at the Well of Souls.
    Reveal,
}

impl OmenKind {
    pub const ALL: [OmenKind; 26] = [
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
        OmenKind::SinistralCrystallisation,
        OmenKind::DextralCrystallisation,
        OmenKind::Corruption,
        OmenKind::Light,
        OmenKind::SinistralNecromancy,
        OmenKind::DextralNecromancy,
        OmenKind::Sovereign,
        OmenKind::Liege,
        OmenKind::Blackblooded,
        OmenKind::Putrefaction,
        OmenKind::AbyssalEchoes,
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
            OmenKind::SinistralCrystallisation => {
                "Metadata/Items/Currency/OmenOnPerfectEssencePrefix"
            }
            OmenKind::DextralCrystallisation => {
                "Metadata/Items/Currency/OmenOnPerfectEssenceSuffix"
            }
            OmenKind::Corruption => "Metadata/Items/Currency/OmenOnVaalRemoveDoNothingOutcome",
            OmenKind::Light => "Metadata/Items/Currency/OmenOnAnnulRemoveAbyssMod",
            OmenKind::AbyssalEchoes => "Metadata/Items/Currency/OmenOnAbyssRerollOptions",
            OmenKind::Sovereign => "Metadata/Items/Currency/OmenOnAbyssGuarenteeLichTypeMod1",
            OmenKind::Liege => "Metadata/Items/Currency/OmenOnAbyssGuarenteeLichTypeMod2",
            OmenKind::Blackblooded => "Metadata/Items/Currency/OmenOnAbyssGuarenteeLichTypeMod3",
            OmenKind::Putrefaction => "Metadata/Items/Currency/OmenOnAbyssVeilAllAndCorrupt",
            OmenKind::SinistralNecromancy => "Metadata/Items/Currency/OmenOnAbyssAddPrefixes",
            OmenKind::DextralNecromancy => "Metadata/Items/Currency/OmenOnAbyssAddSuffixes",
        }
    }

    /// What it changes.
    pub fn target(self) -> Target {
        match self {
            OmenKind::SinistralCrystallisation | OmenKind::DextralCrystallisation => {
                Target::Essence
            }
            OmenKind::AbyssalEchoes => Target::Reveal,
            OmenKind::Sovereign
            | OmenKind::Liege
            | OmenKind::Blackblooded
            | OmenKind::Putrefaction
            | OmenKind::SinistralNecromancy
            | OmenKind::DextralNecromancy => Target::Desecration,
            OmenKind::Corruption => Target::Orb(OrbKind::Vaal),
            OmenKind::Light => Target::Orb(OrbKind::Annulment),
            o => Target::Orb(o.orb().expect("the others change an orb")),
        }
    }

    /// The lord whose mod it guarantees.
    pub fn lich(self) -> Option<Lich> {
        match self {
            OmenKind::Sovereign => Some(Lich::Ulaman),
            OmenKind::Liege => Some(Lich::Amanamu),
            OmenKind::Blackblooded => Some(Lich::Kurgal),
            _ => None,
        }
    }

    /// The orb it changes (whatever its tier); `None` for those that change
    /// something else ([`OmenKind::target`]).
    pub fn orb(self) -> Option<OrbKind> {
        Some(match self {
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
            OmenKind::Corruption => OrbKind::Vaal,
            OmenKind::Light => OrbKind::Annulment,
            OmenKind::SinistralCrystallisation
            | OmenKind::DextralCrystallisation
            | OmenKind::AbyssalEchoes
            | OmenKind::Sovereign
            | OmenKind::Liege
            | OmenKind::Blackblooded
            | OmenKind::Putrefaction
            | OmenKind::SinistralNecromancy
            | OmenKind::DextralNecromancy => return None,
        })
    }

    /// The side a Sinistral (prefixes) or Dextral (suffixes) omen keeps to.
    pub fn side(self) -> Option<Affix> {
        match self {
            OmenKind::SinistralErasure
            | OmenKind::SinistralAlchemy
            | OmenKind::SinistralCoronation
            | OmenKind::SinistralExaltation
            | OmenKind::SinistralAnnulment
            | OmenKind::SinistralCrystallisation
            | OmenKind::SinistralNecromancy => Some(Affix::Prefix),
            OmenKind::DextralErasure
            | OmenKind::DextralAlchemy
            | OmenKind::DextralCoronation
            | OmenKind::DextralExaltation
            | OmenKind::DextralAnnulment
            | OmenKind::DextralCrystallisation
            | OmenKind::DextralNecromancy => Some(Affix::Suffix),
            _ => None,
        }
    }

    /// Whether the two can't be active together: the Sinistral and Dextral
    /// omens of one orb, of essences or of desecration (as Craft of Exile
    /// has it), and two lords' omens.
    pub fn rivals(self, other: OmenKind) -> bool {
        self != other
            && self.target() == other.target()
            && ((self.side().is_some() && other.side().is_some())
                || (self.lich().is_some() && other.lich().is_some()))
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
    /// Removes only desecrated mods (Light).
    pub desecrated_only: bool,
    /// A Vaal Orb always changes the item (Corruption).
    pub always_changes: bool,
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
                | OmenKind::DextralAnnulment
                | OmenKind::SinistralCrystallisation
                | OmenKind::DextralCrystallisation => r.remove_only = o.side(),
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
                OmenKind::Light => r.desecrated_only = true,
                OmenKind::Corruption => r.always_changes = true,
                // Desecration's and the reveal's are read where they're used.
                OmenKind::AbyssalEchoes
                | OmenKind::Sovereign
                | OmenKind::Liege
                | OmenKind::Blackblooded
                | OmenKind::Putrefaction
                | OmenKind::SinistralNecromancy
                | OmenKind::DextralNecromancy => {}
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
        assert_eq!(OmenKind::SinistralCoronation.orb(), Some(OrbKind::Regal));
        assert!(OmenKind::SinistralCrystallisation.rivals(OmenKind::DextralCrystallisation));
        assert!(!OmenKind::SinistralCrystallisation.rivals(OmenKind::DextralAnnulment));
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
        // Desecration's omens: the two sides, and two lords, are rivals.
        assert!(OmenKind::SinistralNecromancy.rivals(OmenKind::DextralNecromancy));
        assert!(OmenKind::Sovereign.rivals(OmenKind::Liege));
        assert!(!OmenKind::Sovereign.rivals(OmenKind::SinistralNecromancy));
        assert!(!OmenKind::SinistralNecromancy.rivals(OmenKind::SinistralCrystallisation));
        assert_eq!(OmenKind::Corruption.target(), Target::Orb(OrbKind::Vaal));
        assert_eq!(OmenKind::AbyssalEchoes.target(), Target::Reveal);
        assert!(Rule::of(&[OmenKind::Light]).desecrated_only);
        for o in OmenKind::ALL {
            assert_eq!(OmenKind::from_id(o.id()), Some(o));
        }
    }
}
