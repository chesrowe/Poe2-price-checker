//! Filler mods: ones that rarely add to an item's price, so the search
//! leaves them out by default (searching for them only narrows the
//! listings) and the panel marks them. They don't lower a price either:
//! what they cost an item is the affix slot they take.
//!
//! Kept short on purpose: a mod some builds pay for (accuracy, mana
//! regeneration, flask and charm charges, ailment threshold) isn't here.
//!
//! Each filler mod also says how it could be taken off: an Orb of
//! Annulment or a Chaos Orb steered to its side (prefix or suffix) by an
//! omen, with the odds that it is the one hit.

use serde::Serialize;

use crate::item::{Affix, ModKind, ParsedItem};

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
const FILLER: &[(&str, &str)] = &[
    (
        "#% increased Light Radius",
        "Light radius doesn't help in a fight",
    ),
    (
        "#% increased Attribute Requirements",
        "Lower attribute requirements rarely matter",
    ),
    (
        "Gain # Life per enemy killed",
        "Life on kill is too little to matter",
    ),
    (
        "Gain # Mana per enemy killed",
        "Mana on kill is too little to matter",
    ),
    (
        "# to Stun Threshold",
        "Flat stun threshold is small next to the rest",
    ),
    (
        "# to # Physical Thorns damage",
        "Thorns matter only to thorns builds",
    ),
    (
        "# to # Fire Thorns damage",
        "Thorns matter only to thorns builds",
    ),
    (
        "# to # Cold Thorns damage",
        "Thorns matter only to thorns builds",
    ),
    (
        "# to # Lightning Thorns damage",
        "Thorns matter only to thorns builds",
    ),
    (
        "#% increased Knockback Distance",
        "Knockback rarely helps (and can hurt)",
    ),
    (
        "#% reduced Freeze Duration on you",
        "Shorter ailments on you rarely matter",
    ),
    (
        "#% reduced Shock duration on you",
        "Shorter ailments on you rarely matter",
    ),
    (
        "#% reduced Chill Duration on you",
        "Shorter ailments on you rarely matter",
    ),
    (
        "#% reduced Ignite Duration on you",
        "Shorter ailments on you rarely matter",
    ),
    (
        "#% increased Poison Duration on you",
        "Shorter ailments on you rarely matter",
    ),
    (
        "#% increased Duration of Bleeding on You",
        "Shorter ailments on you rarely matter",
    ),
];

/// Why a stat (by its template) is filler, if it is.
pub fn reason(reference: &str) -> Option<&'static str> {
    FILLER
        .iter()
        .find(|(r, _)| *r == reference)
        .map(|(_, why)| *why)
}

/// The stat `text` (from the item's mod `mod_index`) as filler, if its
/// template is on the list.
pub fn of(reference: &str, text: &str, item: &ParsedItem, mod_index: usize) -> Option<Filler> {
    Some(Filler {
        why: reason(reference)?,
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
            out.push(Removal {
                uses: vec![erasure, CHAOS],
                text: format!(
                    "Omen of {omen} Erasure + Chaos Orb: replaces a random {side} with a new mod ({odds})."
                ),
            });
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
    out.push(Removal {
        uses: vec!["omen-of-whittling", CHAOS],
        text: "Omen of Whittling + Chaos Orb: replaces the item's lowest-level mod, if this is it."
            .to_owned(),
    });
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
        for (reference, _) in FILLER {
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

    #[test]
    fn light_radius_is_filler_and_accuracy_is_not() {
        assert!(reason("#% increased Light Radius").is_some());
        assert_eq!(reason("# to Accuracy Rating"), None);
    }
}
