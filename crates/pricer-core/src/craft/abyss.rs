//! Desecration: the bones, and the Well of Souls' reveal.
//!
//! A bone adds an Unrevealed (desecrated) modifier to a rare item that has
//! none; revealing it offers three modifiers to pick one from. The game's
//! texts say which items each bone takes ("Desecrates a Rare Weapon or
//! Quiver"); the rest is Craft of Exile's simulator's (1.0.0.1), which the
//! guides agree with:
//!
//! - Gnawed bones take items of level 64 at most; Ancient ones reveal
//!   modifiers of level 40 or more; Preserved ones have no limit. An
//!   Altered Collarbone may offer Breach's otherworldly modifiers.
//! - With no free slot, a random modifier is removed first (of the
//!   omen's side, with a Sinistral or Dextral Necromancy omen); the
//!   Unrevealed one goes in a free slot, either side when both are free.
//! - A Mark of the Abyssal Lord (Essence of the Abyss) is what the bone
//!   replaces, when the item has one; the reveal's modifiers are then of
//!   at least 40% of the item's level.
//! - The reveal's three: one (80%), two (15%) or three (5%) from the
//!   desecrated-only modifiers, the rest from the base's own, each by
//!   Craft of Exile's weights, none of a kind already picked. An Omen of
//!   the Sovereign, Liege or Blackblooded makes one of them Ulaman's,
//!   Amanamu's or Kurgal's; an Omen of Abyssal Echoes allows a second set
//!   of three.

use super::coe::{BoneSlot, Lich};
use super::session::Dice;
use super::{Affix, ModDef};

/// A bone's tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoneTier {
    Gnawed,
    Preserved,
    Ancient,
    /// The Altered Collarbone: may offer otherworldly modifiers.
    Altered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Bone {
    pub tier: BoneTier,
    pub slot: BoneSlot,
}

const TICKET: &str = "Metadata/Items/Currency/AbyssalBenchTicket";

impl Bone {
    /// The bone with this game id (jewel and waystone bones aren't
    /// simulated).
    pub fn from_id(id: &str) -> Option<Bone> {
        let rest = id.strip_prefix(TICKET)?;
        if rest == "Breach" {
            return Some(Bone {
                tier: BoneTier::Altered,
                slot: BoneSlot::Collarbone,
            });
        }
        let (slot, tier) = [
            ("Weapon", BoneSlot::Jawbone),
            ("Armour", BoneSlot::Rib),
            ("Jewellery", BoneSlot::Collarbone),
        ]
        .into_iter()
        .find_map(|(word, slot)| Some((slot, rest.strip_prefix(word)?)))?;
        let tier = match tier {
            "Low" => BoneTier::Gnawed,
            "" => BoneTier::Preserved,
            "High" => BoneTier::Ancient,
            _ => return None,
        };
        Some(Bone { tier, slot })
    }

    pub fn id(self) -> String {
        if self.tier == BoneTier::Altered {
            return format!("{TICKET}Breach");
        }
        let slot = match self.slot {
            BoneSlot::Jawbone => "Weapon",
            BoneSlot::Rib => "Armour",
            BoneSlot::Collarbone => "Jewellery",
        };
        let tier = match self.tier {
            BoneTier::Gnawed => "Low",
            BoneTier::Ancient => "High",
            _ => "",
        };
        format!("{TICKET}{slot}{tier}")
    }

    /// The lowest level of the modifiers its reveal offers.
    pub fn min_level(self) -> u32 {
        if self.tier == BoneTier::Ancient {
            40
        } else {
            0
        }
    }

    /// The highest item level it takes.
    pub fn max_item_level(self) -> Option<u32> {
        (self.tier == BoneTier::Gnawed).then_some(64)
    }
}

/// The ids of Essence of the Abyss's Mark of the Abyssal Lord.
pub const ABYSS_MARKS: [&str; 2] = ["EssenceAbyssPrefix", "EssenceAbyssSuffix"];

/// What a reveal of an Unrevealed modifier draws from, as the bone left it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Veil {
    /// The lowest level of the modifiers offered.
    pub min_level: u32,
    /// An omen made one of them this lord's.
    pub lich: Option<Lich>,
    /// An Altered Collarbone's: otherworldly modifiers may be offered.
    pub otherworldly: bool,
}

/// A modifier the reveal could offer, and its weight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer<'a> {
    pub m: &'a ModDef,
    pub weight: u32,
    /// Only desecration gives it (else it is one of the base's own).
    pub desecrated: bool,
    pub lich: Option<Lich>,
}

/// The chance of each count of desecrated-only modifiers among the three,
/// as Craft of Exile has it (one 80%, two 15%, three 5%).
pub const DESECRATED_COUNT: [f64; 3] = [0.80, 0.15, 0.05];

/// The modifiers offered to pick from: three, drawn from `offers` (all
/// for the Unrevealed modifier's side) as described above.
pub fn roll_options<'a>(
    offers: &[Offer<'a>],
    lich: Option<Lich>,
    dice: &mut Dice,
) -> Vec<&'a ModDef> {
    let r = dice.below(10_000) as f64 / 10_000.0;
    let mut sum = 0.0;
    let mut desecrated_count = DESECRATED_COUNT.len();
    for (i, p) in DESECRATED_COUNT.iter().enumerate() {
        sum += p;
        if r < sum {
            desecrated_count = i + 1;
            break;
        }
    }
    let mut picked: Vec<&ModDef> = Vec::new();
    let mut draw = |picked: &mut Vec<&'a ModDef>, want: usize, keep: &dyn Fn(&Offer) -> bool| {
        while picked.len() < want {
            let left: Vec<&Offer> = offers
                .iter()
                .filter(|o| keep(o))
                .filter(|o| !picked.iter().any(|p| same_kind(p, o.m)))
                .collect();
            let total: u64 = left.iter().map(|o| u64::from(o.weight)).sum();
            if total == 0 {
                return;
            }
            let mut at = dice.below(total);
            for o in left {
                let w = u64::from(o.weight);
                if at < w {
                    picked.push(o.m);
                    break;
                }
                at -= w;
            }
        }
    };
    if let Some(lich) = lich {
        draw(&mut picked, 1, &|o: &Offer| {
            o.desecrated && o.lich == Some(lich)
        });
    }
    draw(&mut picked, desecrated_count, &|o: &Offer| o.desecrated);
    draw(&mut picked, 3, &|o: &Offer| !o.desecrated);
    picked
}

/// Two modifiers of one kind (a tier of the other): offered once at most.
fn same_kind(a: &ModDef, b: &ModDef) -> bool {
    a.id == b.id || (a.affix == b.affix && !a.families.is_empty() && a.families == b.families)
}

/// The side a desecration puts its Unrevealed modifier on: the omen's,
/// else the free one, else (both free) the one picked.
pub fn side(prefix_free: bool, suffix_free: bool, omen: Option<Affix>) -> Option<Affix> {
    match (omen, prefix_free, suffix_free) {
        (Some(a), _, _) => Some(a),
        (None, true, false) => Some(Affix::Prefix),
        (None, false, true) => Some(Affix::Suffix),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::craft::StatRange;

    fn m(id: &str, family: &str) -> ModDef {
        ModDef {
            id: id.into(),
            name: id.into(),
            affix: Affix::Prefix,
            level: 1,
            families: vec![family.into()],
            stats: vec![StatRange {
                id: "x".into(),
                min: 1,
                max: 1,
            }],
            enchant: false,
        }
    }

    #[test]
    fn bones_are_known_by_the_games_ids() {
        for tier in [BoneTier::Gnawed, BoneTier::Preserved, BoneTier::Ancient] {
            for slot in [BoneSlot::Jawbone, BoneSlot::Rib, BoneSlot::Collarbone] {
                let b = Bone { tier, slot };
                assert_eq!(Bone::from_id(&b.id()), Some(b));
            }
        }
        let altered = Bone::from_id("Metadata/Items/Currency/AbyssalBenchTicketBreach").unwrap();
        assert_eq!(altered.slot, BoneSlot::Collarbone);
        assert_eq!(
            Bone::from_id("Metadata/Items/Currency/AbyssalBenchTicketJewel"),
            None
        );
        let gnawed = Bone::from_id("Metadata/Items/Currency/AbyssalBenchTicketWeaponLow").unwrap();
        assert_eq!((gnawed.min_level(), gnawed.max_item_level()), (0, Some(64)));
        let ancient =
            Bone::from_id("Metadata/Items/Currency/AbyssalBenchTicketArmourHigh").unwrap();
        assert_eq!((ancient.min_level(), ancient.max_item_level()), (40, None));
    }

    #[test]
    fn the_reveal_offers_three_kinds_with_the_omens_lord_first() {
        let (a, b, c, d, e, f) = (
            m("AbyssUlaman", "U"),
            m("AbyssKurgal", "K"),
            m("Life1", "Life"),
            m("Life2", "Life"),
            m("Mana1", "Mana"),
            m("Str1", "Str"),
        );
        let offers = [
            Offer {
                m: &a,
                weight: 100,
                desecrated: true,
                lich: Some(Lich::Ulaman),
            },
            Offer {
                m: &b,
                weight: 100,
                desecrated: true,
                lich: Some(Lich::Kurgal),
            },
            Offer {
                m: &c,
                weight: 100,
                desecrated: false,
                lich: None,
            },
            Offer {
                m: &d,
                weight: 100,
                desecrated: false,
                lich: None,
            },
            Offer {
                m: &e,
                weight: 100,
                desecrated: false,
                lich: None,
            },
            Offer {
                m: &f,
                weight: 100,
                desecrated: false,
                lich: None,
            },
        ];
        for seed in 0..200 {
            let mut dice = Dice::new(seed);
            let got = roll_options(&offers, Some(Lich::Kurgal), &mut dice);
            assert_eq!(got.len(), 3);
            assert_eq!(got[0].id, "AbyssKurgal", "the omen's lord first");
            // Never two of a kind (Life1 and Life2 are tiers of one).
            let lives = got.iter().filter(|g| g.families == ["Life"]).count();
            assert!(lives <= 1);
        }
        let mut dice = Dice::new(7);
        let plain = roll_options(&offers, None, &mut dice);
        assert!(plain.iter().filter(|g| g.id.starts_with("Abyss")).count() >= 1);
    }

    #[test]
    fn the_side_is_the_omens_or_the_free_one() {
        assert_eq!(side(true, true, Some(Affix::Suffix)), Some(Affix::Suffix));
        assert_eq!(side(true, false, None), Some(Affix::Prefix));
        assert_eq!(side(false, true, None), Some(Affix::Suffix));
        assert_eq!(side(true, true, None), None, "picked");
    }
}
