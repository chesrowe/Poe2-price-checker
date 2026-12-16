//! Corruption: the Vaal Orb, Architect's Orb and the Orbs of Sacrifice.
//!
//! The game's text says only "Modifies an item unpredictably and Corrupts
//! it". The outcomes and their odds are Craft of Exile's simulator's
//! (`package_worker_simulator_processor_poe2.js`, 1.0.0.1), which the
//! guides agree with: on gear, four outcomes, each a quarter:
//!
//! - nothing but the corruption;
//! - a Chaos Orb's effect one, two or three times (a random modifier
//!   removed and a random one added, each time);
//! - a corruption enchantment added (the base's own list, by Craft of
//!   Exile's weights);
//! - beyond the item's limits: a socket on armour and martial weapons;
//!   up to 10% quality up or down on wands, staves and sceptres (quality
//!   isn't simulated); nothing on rings, amulets, belts and quivers.
//!
//! On a unique, the Chaos Orb's outcome is replaced: each modifier's roll
//! is scaled by 78% to 122% (the guides' "wild divine"). An Omen of
//! Corruption takes the "nothing" outcome away.
//!
//! Architect's Orb, on a corrupted item: destroyed, or a second
//! corruption enchantment (of another kind), each half. An Orb of
//! Sacrifice upgrades a corruption enchantment on a rare item of its slot
//! and removes a random modifier.

use super::coe::BoneSlot;

/// The game's ids.
pub const VAAL_ORB: &str = "Metadata/Items/Currency/CurrencyCorrupt";
pub const ARCHITECTS_ORB: &str = "Metadata/Items/Currency/CurrencyIncursionDoubleCorrupt";
const SACRIFICE: &str = "Metadata/Items/Currency/CurrencyIncursionMutateCorruptionEnchant";

/// The corrupting currency the simulator uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Corrupting {
    Vaal,
    Architect,
    /// An Orb of Sacrifice, for the slot's items (Yaomac's for weapons and
    /// quivers, Kopec's for armour, Kamasa's for jewellery).
    Sacrifice(BoneSlot),
}

impl Corrupting {
    pub fn from_id(id: &str) -> Option<Corrupting> {
        match id {
            VAAL_ORB => Some(Corrupting::Vaal),
            ARCHITECTS_ORB => Some(Corrupting::Architect),
            _ => Some(Corrupting::Sacrifice(match id.strip_prefix(SACRIFICE)? {
                "Weapon" => BoneSlot::Jawbone,
                "Armour" => BoneSlot::Rib,
                "Jewellery" => BoneSlot::Collarbone,
                _ => return None,
            })),
        }
    }

    pub fn id(self) -> String {
        match self {
            Corrupting::Vaal => VAAL_ORB.to_owned(),
            Corrupting::Architect => ARCHITECTS_ORB.to_owned(),
            Corrupting::Sacrifice(slot) => format!(
                "{SACRIFICE}{}",
                match slot {
                    BoneSlot::Jawbone => "Weapon",
                    BoneSlot::Rib => "Armour",
                    BoneSlot::Collarbone => "Jewellery",
                }
            ),
        }
    }
}

/// What a Vaal Orb or Architect's Orb did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// Corrupted, nothing more.
    NoChange,
    /// A Chaos Orb's effect, this many times.
    Reroll(u8),
    /// A corruption enchantment added.
    Enchant,
    /// Beyond the item's limits ([`Extra`]).
    Extra(Extra),
    /// A unique's rolls scaled by 78% to 122%.
    Values,
    /// The item is gone (Architect's Orb).
    Destroyed,
}

/// The "beyond its limits" outcome, by the item's class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Extra {
    Socket,
    /// Up to 10% quality, up or down (not simulated).
    Quality,
    /// Rings, amulets, belts and quivers take no socket.
    Nothing,
}

impl Extra {
    /// By the game's item class name.
    pub fn of(class: &str) -> Extra {
        match class {
            "Rings" | "Amulets" | "Belts" | "Quivers" => Extra::Nothing,
            "Wands" | "Staves" | "Sceptres" => Extra::Quality,
            _ => Extra::Socket,
        }
    }
}

impl Outcome {
    /// How the window names it.
    pub fn label(self) -> String {
        match self {
            Outcome::NoChange => "No change (only corrupted)".into(),
            Outcome::Reroll(1) => "One modifier replaced, as by a Chaos Orb".into(),
            Outcome::Reroll(n) => format!("{n} modifiers replaced, as by Chaos Orbs"),
            Outcome::Enchant => "A corruption enchantment added".into(),
            Outcome::Extra(Extra::Socket) => "A socket added, past the item's limit".into(),
            Outcome::Extra(Extra::Quality) => {
                "Quality changed by up to 10%, up or down (not simulated)".into()
            }
            Outcome::Extra(Extra::Nothing) => {
                "A socket, which this item can't hold: no change".into()
            }
            Outcome::Values => "Each modifier's roll scaled by 78% to 122%".into(),
            Outcome::Destroyed => "Destroyed".into(),
        }
    }
}

/// A Vaal Orb's outcomes on an item of `class`, each with its chance in
/// percent: `unique` for a unique, `no_nothing` with an Omen of
/// Corruption.
pub fn vaal_outcomes(class: &str, unique: bool, no_nothing: bool) -> Vec<(Outcome, f64)> {
    let mut groups: Vec<Vec<Outcome>> = Vec::new();
    if !no_nothing {
        groups.push(vec![Outcome::NoChange]);
    }
    groups.push(if unique {
        vec![Outcome::Values]
    } else {
        vec![Outcome::Reroll(1), Outcome::Reroll(2), Outcome::Reroll(3)]
    });
    groups.push(vec![Outcome::Enchant]);
    groups.push(vec![Outcome::Extra(Extra::of(class))]);
    let each = 100.0 / groups.len() as f64;
    groups
        .iter()
        .flat_map(|g| g.iter().map(move |&o| (o, each / g.len() as f64)))
        .collect()
}

/// Architect's Orb's outcomes.
pub fn architect_outcomes() -> Vec<(Outcome, f64)> {
    vec![(Outcome::Destroyed, 50.0), (Outcome::Enchant, 50.0)]
}

/// The multiplier range of [`Outcome::Values`], in percent.
pub const WILD_DIVINE: (i64, i64) = (78, 122);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vaal_orb_has_four_even_outcomes_and_the_omen_takes_one_away() {
        let ring = vaal_outcomes("Rings", false, false);
        let total: f64 = ring.iter().map(|(_, c)| c).sum();
        assert!((total - 100.0).abs() < 1e-9);
        assert_eq!(ring[0], (Outcome::NoChange, 25.0));
        assert!((ring[1].1 - 25.0 / 3.0).abs() < 1e-9);
        assert_eq!(ring.last().unwrap().0, Outcome::Extra(Extra::Nothing));
        let omen = vaal_outcomes("Body Armours", false, true);
        assert!(!omen.iter().any(|(o, _)| *o == Outcome::NoChange));
        assert!(
            (omen.iter().find(|(o, _)| *o == Outcome::Enchant).unwrap().1 - 100.0 / 3.0).abs()
                < 1e-9
        );
        assert_eq!(omen.last().unwrap().0, Outcome::Extra(Extra::Socket));
        let unique = vaal_outcomes("Wands", true, false);
        assert!(unique.contains(&(Outcome::Values, 25.0)));
        assert!(unique.contains(&(Outcome::Extra(Extra::Quality), 25.0)));
    }

    #[test]
    fn the_currency_is_known_by_the_games_ids() {
        for c in [
            Corrupting::Vaal,
            Corrupting::Architect,
            Corrupting::Sacrifice(BoneSlot::Jawbone),
            Corrupting::Sacrifice(BoneSlot::Rib),
            Corrupting::Sacrifice(BoneSlot::Collarbone),
        ] {
            assert_eq!(Corrupting::from_id(&c.id()), Some(c));
        }
        assert_eq!(
            Corrupting::from_id(
                "Metadata/Items/Currency/CurrencyIncursionMutateCorruptionEnchantJewel"
            ),
            None
        );
        assert_eq!(
            Corrupting::from_id("Metadata/Items/Currency/CurrencyAddModToRare"),
            None
        );
    }
}
