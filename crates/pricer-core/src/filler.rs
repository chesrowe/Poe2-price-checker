//! Filler mods: ones that rarely add to an item's price, so the search
//! leaves them out by default (searching for them only narrows the
//! listings) and the panel marks them. They don't lower a price either:
//! what they cost an item is the affix slot they take.
//!
//! Kept short on purpose: a mod some builds pay for (accuracy, mana
//! regeneration, flask and charm charges, ailment threshold) isn't here.
//!
//! Each filler mod also says how it could be taken off: an Orb of
//! Annulment (magic and rare items) or a Chaos Orb (rares) steered to its
//! side (prefix or suffix) by an omen, with the odds that it is the one
//! hit. A unique's mods can't be taken off.

use serde::Serialize;

use crate::item::{Affix, ModKind, ParsedItem, Rarity};

/// A filler mod: why, and what could take it off the item.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Filler {
    pub why: &'static str,
    /// One line per way to remove it (or why nothing can), best first.
    pub remove: Vec<Removal>,
}

/// One way to remove a filler mod, or a note about removing it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Removal {
    /// The trade ids of the omen and currency it takes, in the order used
    /// (also their icons' names); empty for a note.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub uses: Vec<&'static str>,
    pub text: String,
}

impl Removal {
    fn note(text: impl Into<String>) -> Self {
        Self {
            uses: Vec::new(),
            text: text.into(),
        }
    }
}

const ANNUL: &str = "annul";
const CHAOS: &str = "chaos";

/// The stat templates (`stats.ndjson`'s `ref`) counted as filler, with why.
/// A stat counted as filler: its template (`stats.ndjson`'s `ref`), why,
/// and, for a mod whose good rolls do matter, the roll from which it stops
/// being filler.
struct Entry {
    reference: &'static str,
    why: &'static str,
    below: Option<f64>,
}

/// Life on kill's middle tier (of Vanquishing, 29-40; the top is of Legend,
/// 69-84): real sustain while mapping for attack builds, so from there on
/// it is searched like any mod. Tiers 5 to 8 (4-28) are filler.
const LIFE_ON_KILL_GOOD: f64 = 29.0;
/// Mana on kill's middle tier (of Consumption, 15-20; the top is of
/// Assimilation, 36-45). Tiers 5 to 8 (2-14) are filler.
const MANA_ON_KILL_GOOD: f64 = 15.0;

/// The stats counted as filler.
const FILLER: &[Entry] = &[
    Entry {
        reference: "#% increased Light Radius",
        why: "Light radius doesn't help in a fight",
        below: None,
    },
    Entry {
        reference: "#% increased Attribute Requirements",
        why: "Lower attribute requirements rarely matter",
        below: None,
    },
    Entry {
        reference: "Gain # Life per enemy killed",
        why: "Life on kill this low is too little to matter",
        below: Some(LIFE_ON_KILL_GOOD),
    },
    Entry {
        reference: "Gain # Mana per enemy killed",
        why: "Mana on kill this low is too little to matter",
        below: Some(MANA_ON_KILL_GOOD),
    },
    Entry {
        reference: "# to Stun Threshold",
        why: "Flat stun threshold is small next to the rest",
        below: None,
    },
    Entry {
        reference: "# to # Physical Thorns damage",
        why: "Thorns matter only to thorns builds",
        below: None,
    },
    Entry {
        reference: "# to # Fire Thorns damage",
        why: "Thorns matter only to thorns builds",
        below: None,
    },
    Entry {
        reference: "# to # Cold Thorns damage",
        why: "Thorns matter only to thorns builds",
        below: None,
    },
    Entry {
        reference: "# to # Lightning Thorns damage",
        why: "Thorns matter only to thorns builds",
        below: None,
    },
    Entry {
        reference: "#% increased Knockback Distance",
        why: "Knockback rarely helps (and can hurt)",
        below: None,
    },
    Entry {
        reference: "#% reduced Freeze Duration on you",
        why: "Shorter ailments on you rarely matter",
        below: None,
    },
    Entry {
        reference: "#% reduced Shock duration on you",
        why: "Shorter ailments on you rarely matter",
        below: None,
    },
    Entry {
        reference: "#% reduced Chill Duration on you",
        why: "Shorter ailments on you rarely matter",
        below: None,
    },
    Entry {
        reference: "#% reduced Ignite Duration on you",
        why: "Shorter ailments on you rarely matter",
        below: None,
    },
    Entry {
        reference: "#% increased Poison Duration on you",
        why: "Shorter ailments on you rarely matter",
        below: None,
    },
    Entry {
        reference: "#% increased Duration of Bleeding on You",
        why: "Shorter ailments on you rarely matter",
        below: None,
    },
];

/// Why a stat (by its template, rolled `value`) is filler, if it is. A
/// mod that is filler only on low rolls isn't without a value.
pub fn reason(reference: &str, value: Option<f64>) -> Option<&'static str> {
    let entry = FILLER.iter().find(|e| e.reference == reference)?;
    match entry.below {
        Some(good) if !value.is_some_and(|v| v < good) => None,
        _ => Some(entry.why),
    }
}

/// The stat `text` (from the item's mod `mod_index`, rolled `value`) as
/// filler, if its template is on the list (and the roll is low enough).
pub fn of(
    reference: &str,
    value: Option<f64>,
    text: &str,
    item: &ParsedItem,
    mod_index: usize,
) -> Option<Filler> {
    Some(Filler {
        why: reason(reference, value)?,
        remove: removal(item, mod_index, text),
    })
}

/// Mods an Orb of Annulment or a Chaos Orb can pick.
fn removable(kind: ModKind) -> bool {
    matches!(
        kind,
        ModKind::Explicit | ModKind::Desecrated | ModKind::Crafted
    )
}

/// How the mod `mod_index` could be taken off `item`.
fn removal(item: &ParsedItem, mod_index: usize, text: &str) -> Vec<Removal> {
    let f = &item.flags;
    let locked = [
        (f.corrupted, "corrupted"),
        (f.mirrored, "mirrored"),
        (f.sanctified, "sanctified"),
        (f.unmodifiable, "unmodifiable"),
    ];
    if let Some((_, why)) = locked.iter().find(|(on, _)| *on) {
        return vec![Removal::note(format!(
            "The item is {why}: no currency can change it."
        ))];
    }
    let Some(m) = item.mods.get(mod_index) else {
        return Vec::new();
    };
    let not_an_affix = match m.kind {
        ModKind::Fractured => Some("It's fractured: no currency can remove it."),
        ModKind::Implicit => Some("It's an implicit: Annulment and Chaos Orbs don't touch it."),
        ModKind::Rune => Some("It comes from a socketed rune, not an affix."),
        ModKind::Enchant => Some("It's an enchantment, not an affix."),
        _ => None,
    };
    if let Some(line) = not_an_affix {
        return vec![Removal::note(line)];
    }
    if item.rarity == Rarity::Unique {
        return vec![Removal::note(
            "It's a unique's mod: no currency removes it.",
        )];
    }
    // A Chaos Orb (and so the Erasure and Whittling omens) works on rares
    // only; an Orb of Annulment on magic items too.
    let chaos = item.rarity == Rarity::Rare;
    let mut out = Vec::new();
    match m.affix {
        Some(affix) => {
            let (side, omen, annulment, erasure) = match affix {
                Affix::Prefix => (
                    "prefix",
                    "Sinistral",
                    "omen-of-sinistral-annulment",
                    "omen-of-sinistral-erasure",
                ),
                Affix::Suffix => (
                    "suffix",
                    "Dextral",
                    "omen-of-dextral-annulment",
                    "omen-of-dextral-erasure",
                ),
            };
            let n = item
                .mods
                .iter()
                .filter(|o| o.affix == Some(affix) && removable(o.kind))
                .count()
                .max(1);
            let odds = if n == 1 {
                format!("it's the only {side}, so it's this one")
            } else {
                format!("1 in {n}: the item has {n} {side}es")
            };
            out.push(Removal {
                uses: vec![annulment, ANNUL],
                text: format!(
                    "Omen of {omen} Annulment + Orb of Annulment: removes a random {side} ({odds})."
                ),
            });
            if chaos {
                out.push(Removal {
                    uses: vec![erasure, CHAOS],
                    text: format!(
                        "Omen of {omen} Erasure + Chaos Orb: replaces a random {side} with a new mod ({odds})."
                    ),
                });
            }
        }
        None => {
            let n = item
                .mods
                .iter()
                .filter(|o| removable(o.kind))
                .count()
                .max(1);
            out.push(Removal {
                uses: vec![ANNUL],
                text: format!(
                    "Orb of Annulment: removes a random mod (1 in {n}). Copy the item with \
                     Ctrl+Alt+C to know its side, for an omen to aim it."
                ),
            });
        }
    }
    if chaos {
        out.push(Removal {
            uses: vec!["omen-of-whittling", CHAOS],
            text: "Omen of Whittling + Chaos Orb: replaces the item's lowest-level mod, if this is it."
                .to_owned(),
        });
    }
    let others: Vec<&str> = m
        .lines
        .iter()
        .map(|l| l.text.as_str())
        .filter(|l| !text.contains(l))
        .collect();
    if !others.is_empty() {
        out.push(Removal::note(format!(
            "It's one mod with \"{}\": that goes too.",
            others.join(" / ")
        )));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_filler_template_is_a_stat_ee2_knows() {
        let index = crate::stats::index();
        for Entry { reference, .. } in FILLER {
            assert!(
                index.has_reference(reference),
                "{reference:?} isn't in stats.ndjson"
            );
        }
    }

    fn wand(extra: &str) -> ParsedItem {
        crate::parse(&format!(
            "Item Class: Wands\nRarity: Rare\nDoom Bite\nWithered Wand\n--------\nItem Level: 82\n--------\n\
             {{ Prefix Modifier \"Malignant\" (Tier: 4) }}\n71% increased Chaos Damage\n\
             {{ Suffix Modifier \"of Radiance\" (Tier: 1) }}\n+57 to Accuracy Rating\n15% increased Light Radius\n\
             {{ Suffix Modifier \"of the Sage\" (Tier: 1) }}\n22% increased Mana Regeneration Rate\n{extra}"
        ))
        .unwrap()
    }

    #[test]
    fn a_filler_suffix_is_aimed_at_with_dextral_omens_and_its_odds() {
        let item = wand("");
        let i = item
            .mods
            .iter()
            .position(|m| m.lines.iter().any(|l| l.text.contains("Light Radius")))
            .unwrap();
        let f = of(
            "#% increased Light Radius",
            Some(15.0),
            "15% increased Light Radius",
            &item,
            i,
        )
        .unwrap();
        assert_eq!(f.why, "Light radius doesn't help in a fight");
        assert!(
            f.remove[0]
                .text
                .starts_with("Omen of Dextral Annulment + Orb of Annulment"),
            "{:?}",
            f.remove
        );
        assert!(
            f.remove[0].text.contains("1 in 2"),
            "two suffixes: {:?}",
            f.remove
        );
        assert!(
            f.remove[1]
                .text
                .starts_with("Omen of Dextral Erasure + Chaos Orb")
        );
        assert!(
            f.remove
                .iter()
                .any(|l| l.text.contains("+57 to Accuracy Rating")),
            "a hybrid: the accuracy goes too"
        );
        let uses: Vec<&[&str]> = f.remove.iter().map(|r| r.uses.as_slice()).collect();
        assert_eq!(
            uses[..3],
            [
                &["omen-of-dextral-annulment", "annul"][..],
                &["omen-of-dextral-erasure", "chaos"][..],
                &["omen-of-whittling", "chaos"][..],
            ],
            "trade ids, which name the icons"
        );
    }

    #[test]
    fn filler_on_a_corrupted_item_cannot_be_removed() {
        let corrupted = wand("--------\nCorrupted\n");
        let i = corrupted
            .mods
            .iter()
            .position(|m| m.lines.iter().any(|l| l.text.contains("Light Radius")))
            .unwrap();
        let f = of(
            "#% increased Light Radius",
            Some(15.0),
            "15% increased Light Radius",
            &corrupted,
            i,
        )
        .unwrap();
        assert_eq!(
            f.remove,
            [Removal::note(
                "The item is corrupted: no currency can change it."
            )]
        );
    }

    /// The removal lines for the item's first Light Radius mod.
    fn removal_texts(text: &str) -> Vec<String> {
        let item = crate::parse(text).unwrap();
        let i = item
            .mods
            .iter()
            .position(|m| m.lines.iter().any(|l| l.text.contains("Light Radius")))
            .unwrap();
        let line = &item.mods[i].lines[0].text;
        of("#% increased Light Radius", Some(15.0), line, &item, i)
            .unwrap()
            .remove
            .into_iter()
            .map(|r| r.text)
            .collect()
    }

    /// A Chaos Orb (so the Erasure and Whittling omens too) works on rares
    /// only; an Orb of Annulment on magic and rare items; neither on a
    /// unique.
    #[test]
    fn filler_removal_advice_fits_the_rarity() {
        let magic = removal_texts(
            "Item Class: Rings\nRarity: Magic\nGlowing Ruby Ring\n--------\nItem Level: 40\n--------\n\
             { Prefix Modifier \"Glowing\" (Tier: 3) }\n15(10-15)% increased Light Radius",
        );
        assert!(
            magic.iter().all(|t| !t.contains("Chaos Orb")),
            "magic: {magic:#?}"
        );
        assert!(
            magic[0].starts_with("Omen of Sinistral Annulment + Orb of Annulment"),
            "magic: {magic:#?}"
        );
        let unique = removal_texts(
            "Item Class: Rings\nRarity: Unique\nBlackheart\nIron Ring\n--------\nItem Level: 40\n--------\n\
             { Unique Modifier }\n15(10-15)% increased Light Radius",
        );
        assert!(
            unique.iter().all(|t| !t.contains("Annulment")
                && !t.contains("Chaos Orb")
                && !t.contains("Ctrl+Alt+C")),
            "unique: {unique:#?}"
        );
        assert_eq!(unique.len(), 1, "unique: {unique:#?}");
        let rare = removal_texts(
            "Item Class: Rings\nRarity: Rare\nX\nRuby Ring\n--------\nItem Level: 40\n--------\n\
             { Prefix Modifier \"Glowing\" (Tier: 3) }\n15(10-15)% increased Light Radius",
        );
        assert!(
            rare.iter().any(|t| t.contains("Erasure + Chaos Orb"))
                && rare.iter().any(|t| t.contains("Whittling")),
            "rare: {rare:#?}"
        );
    }

    #[test]
    fn light_radius_is_filler_and_accuracy_is_not() {
        assert!(reason("#% increased Light Radius", Some(15.0)).is_some());
        assert_eq!(reason("# to Accuracy Rating", Some(57.0)), None);
    }

    #[test]
    fn life_and_mana_on_kill_are_filler_only_on_low_tiers() {
        let life = "Gain # Life per enemy killed";
        let mana = "Gain # Mana per enemy killed";
        // Of Success (4-6) and of Conquest's best (28): filler.
        assert!(reason(life, Some(5.0)).is_some());
        assert!(reason(life, Some(28.0)).is_some());
        // Of Vanquishing (29-40) and up to of Legend (69-84): searched.
        assert_eq!(reason(life, Some(29.0)), None);
        assert_eq!(reason(life, Some(80.0)), None);
        assert!(reason(mana, Some(14.0)).is_some());
        assert_eq!(reason(mana, Some(15.0)), None);
        assert_eq!(reason(mana, Some(40.0)), None);
        // Without a roll it isn't called filler.
        assert_eq!(reason(life, None), None);
    }
}
