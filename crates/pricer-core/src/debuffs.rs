//! Enemy debuffs (Poisoned, Shocked, Withered...) and the game's own
//! symbol for each, so a window that mentions one can draw it beside the
//! words (Ches, 2026-12-21: "Debuffs put on enemies should draw that
//! debuff's symbol (find them in the game files)").
//!
//! Where the pictures come from: the game's `BuffVisuals` table names
//! each buff's icon (column 8, a `.dds` path). The paths below are the
//! ones the game's own rows for these debuffs use, read from PoE2 1.0's
//! tables on 2026-12-21 (the row's id beside each). They're written here
//! rather than read from the table at run time because the table's ids
//! for them are no tidier than the paths (Bleeding's picture is on a row
//! named `spinning_blades_damage`, Electrocuted's on none at all), so a
//! patch that renamed a picture would break a looked-up id just as
//! surely. A path the game no longer has costs only its picture: the
//! worker finds no such file and the words are drawn alone.
//!
//! Matching text: a window's words ("Is the enemy Poisoned?", "Poison
//! DPS", "Turns poison Necrotic") are searched for each debuff's words,
//! whole words only and longest first, so "Necrotic Poison" is found
//! before "Poison" and "Fire Exposure" before "Exposure".

/// One debuff: what it's called, the words that name it, its picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Debuff {
    /// Its name as the game shows it on an enemy.
    pub name: &'static str,
    /// Words that name it in a window's text, any case: the condition
    /// ("Poisoned"), the ailment ("Poison"), the verb ("Poisons").
    pub words: &'static [&'static str],
    /// Its picture in the game's files.
    pub art: &'static str,
}

/// Every debuff drawn with its symbol. Longer names come first where one
/// holds another ("Necrotic Poison" before "Poison"), though [`find`]
/// doesn't rely on the order: it takes the longest match.
pub const ALL: &[Debuff] = &[
    // `stacking_poison`, `gas_cloud_poison`.
    Debuff {
        name: "Necrotic Poison",
        words: &["Necrotic Poison", "Necrotic Poisons", "Necrotic"],
        art: "Art/2DArt/BuffIcons/NecroticPoisonDebuff.dds",
    },
    // `poison` (a skill icon: the game draws Poisoned with it).
    Debuff {
        name: "Poisoned",
        words: &["Poisoned", "Poison", "Poisons", "Poisoning"],
        art: "Art/2DArt/SkillIcons/iconpoisoned.dds",
    },
    // `spinning_blades_damage`, `spinning_trap_damage_upper_prison`.
    Debuff {
        name: "Bleeding",
        words: &["Bleeding", "Bleed", "Bleeds"],
        art: "Art/2DArt/BuffIcons/buffbleed.dds",
    },
    // `ignited`.
    Debuff {
        name: "Ignited",
        words: &["Ignited", "Ignite", "Ignites"],
        art: "Art/2DArt/BuffIcons/buffonfire.dds",
    },
    // `chilled`.
    Debuff {
        name: "Chilled",
        words: &["Chilled", "Chill", "Chills"],
        art: "Art/2DArt/BuffIcons/buffchilled.dds",
    },
    // `frozen_damage_increase`, `myrmidon_frozen` (the `frozen` row has none).
    Debuff {
        name: "Frozen",
        words: &["Frozen", "Freeze", "Freezes"],
        art: "Art/2DArt/BuffIcons/bufffrozen.dds",
    },
    // `shocked`.
    Debuff {
        name: "Shocked",
        words: &["Shocked", "Shock", "Shocks"],
        art: "Art/2DArt/BuffIcons/buffshocked.dds",
    },
    // No row: the game's status icon file.
    Debuff {
        name: "Electrocuted",
        words: &["Electrocuted", "Electrocute", "Electrocutes"],
        art: "Art/2DArt/BuffIcons/statuselectrocuted.dds",
    },
    // `wither_resistance` (the Wither skill's icon).
    Debuff {
        name: "Withered",
        words: &["Withered", "Wither", "Withers"],
        art: "Art/2DArt/SkillIcons/Wither.dds",
    },
    // `blinded`.
    Debuff {
        name: "Blinded",
        words: &["Blinded", "Blind", "Blinds"],
        art: "Art/2DArt/BuffIcons/buffblinded.dds",
    },
    // `maim`.
    Debuff {
        name: "Maimed",
        words: &["Maimed", "Maim", "Maims"],
        art: "Art/2DArt/BuffIcons/MaimBuff.dds",
    },
    // `hinder`.
    Debuff {
        name: "Hindered",
        words: &["Hindered", "Hinder", "Hinders"],
        art: "Art/2DArt/BuffIcons/CrippleDebuff.dds",
    },
    // `impale`.
    Debuff {
        name: "Impaled",
        words: &["Impaled", "Impale", "Impales"],
        art: "Art/2DArt/BuffIcons/ImpaleBuff.dds",
    },
    // `armour_broken`.
    Debuff {
        name: "Armour Broken",
        words: &[
            "Armour Broken",
            "Broken Armour",
            "Fully Broken Armour",
            "Armour Break",
            "Breaks Armour",
        ],
        art: "Art/2DArt/BuffIcons/ArmourBreak2BuffIcon.dds",
    },
    // `fire_exposure`, `cold_exposure`, `lightning_exposure`, `elemental_exposure`.
    Debuff {
        name: "Fire Exposure",
        words: &["Fire Exposure"],
        art: "Art/2DArt/BuffIcons/resistfire.dds",
    },
    Debuff {
        name: "Cold Exposure",
        words: &["Cold Exposure"],
        art: "Art/2DArt/BuffIcons/resistcold.dds",
    },
    Debuff {
        name: "Lightning Exposure",
        words: &["Lightning Exposure"],
        art: "Art/2DArt/BuffIcons/resistlightning.dds",
    },
    Debuff {
        name: "Exposure",
        words: &["Exposure", "Elemental Exposure"],
        art: "Art/2DArt/BuffIcons/GenericElementalExposure.dds",
    },
    // `intimidated`.
    Debuff {
        name: "Intimidated",
        words: &["Intimidated", "Intimidate"],
        art: "Art/2DArt/BuffIcons/Intimidate.dds",
    },
    // `unnerved`.
    Debuff {
        name: "Unnerved",
        words: &["Unnerved", "Unnerve"],
        art: "Art/2DArt/BuffIcons/Unnerve.dds",
    },
    // `dazed`.
    Debuff {
        name: "Dazed",
        words: &["Dazed", "Daze"],
        art: "Art/2DArt/BuffIcons/DazedDebuffIcon2.dds",
    },
    // `ring_of_bone_pinned`, `ripwire_pinned`.
    Debuff {
        name: "Pinned",
        // Not "Pin": too common a word in a window ("pin the window").
        words: &["Pinned"],
        art: "Art/2DArt/BuffIcons/PinnedDebuff.dds",
    },
    // `corrupted_blood`.
    Debuff {
        name: "Corrupted Blood",
        words: &["Corrupted Blood"],
        art: "Art/2DArt/BuffIcons/chargeblood.dds",
    },
    // `shrine_curses`: a curse by name is a skill, drawn with its skill
    // icon; this is for "Cursed" alone.
    Debuff {
        name: "Cursed",
        words: &["Cursed"],
        art: "Art/2DArt/BuffIcons/shrine_curses.dds",
    },
];

/// The debuff `text` names, if any: the longest of every debuff's words
/// found in it as whole words, any case ("Is the enemy Poisoned?" is
/// Poisoned; "Necrotic Poison DPS" is Necrotic Poison, not Poisoned).
pub fn find(text: &str) -> Option<&'static Debuff> {
    let lower = text.to_lowercase();
    let mut best: Option<(&'static Debuff, usize)> = None;
    for d in ALL {
        for w in d.words {
            if w.len() > best.map_or(0, |(_, l)| l) && has_word(&lower, &w.to_lowercase()) {
                best = Some((d, w.len()));
            }
        }
    }
    best.map(|(d, _)| d)
}

/// Every debuff `text` names, in the order they first appear, each once
/// ("Poisoned, Shocked" is both), a longer name's words not counted again
/// as a shorter one's ("Necrotic Poison" is not also Poisoned).
pub fn find_all(text: &str) -> Vec<&'static Debuff> {
    let lower = text.to_lowercase();
    // (start, end, debuff) of every whole-word match.
    let mut hits: Vec<(usize, usize, &'static Debuff)> = Vec::new();
    for d in ALL {
        for w in d.words {
            let w = w.to_lowercase();
            let mut from = 0;
            while let Some(at) = lower[from..].find(&w) {
                let start = from + at;
                let end = start + w.len();
                if bounded(&lower, start, end) {
                    hits.push((start, end, d));
                }
                from = end;
            }
        }
    }
    // Longest first, then drop any inside one already kept.
    hits.sort_by(|a, b| (b.1 - b.0).cmp(&(a.1 - a.0)).then(a.0.cmp(&b.0)));
    let mut kept: Vec<(usize, usize, &'static Debuff)> = Vec::new();
    for h in hits {
        if !kept.iter().any(|k| h.0 < k.1 && k.0 < h.1) {
            kept.push(h);
        }
    }
    kept.sort_by_key(|k| k.0);
    let mut out: Vec<&'static Debuff> = Vec::new();
    for (_, _, d) in kept {
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// Whether `word` is in `text` with no letter on either side.
fn has_word(text: &str, word: &str) -> bool {
    let mut from = 0;
    while let Some(at) = text[from..].find(word) {
        let start = from + at;
        let end = start + word.len();
        if bounded(text, start, end) {
            return true;
        }
        from = end;
    }
    false
}

fn bounded(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
}

/// A debuff by its name or any of its words ("Poison", "Shocked").
pub fn named(name: &str) -> Option<&'static Debuff> {
    ALL.iter()
        .find(|d| d.name.eq_ignore_ascii_case(name))
        .or_else(|| {
            ALL.iter()
                .find(|d| d.words.iter().any(|w| w.eq_ignore_ascii_case(name)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_debuff_is_found_by_its_words_longest_first() {
        assert_eq!(
            find("Is the enemy Poisoned?").map(|d| d.name),
            Some("Poisoned")
        );
        assert_eq!(
            find("Necrotic Poison DPS").map(|d| d.name),
            Some("Necrotic Poison")
        );
        assert_eq!(
            find("Turns poison Necrotic").map(|d| d.name),
            Some("Necrotic Poison")
        );
        assert_eq!(
            find("Fire Exposure on the enemy").map(|d| d.name),
            Some("Fire Exposure")
        );
        assert_eq!(find("enemy is SHOCKED").map(|d| d.name), Some("Shocked"));
        assert_eq!(find("Bleed DPS").map(|d| d.name), Some("Bleeding"));
    }

    /// Whole words only: "Blind" isn't in "Blindside", "Pinned" isn't in
    /// "Unpinned", "Maim" isn't in "Maimer".
    #[test]
    fn a_word_inside_another_is_not_a_debuff() {
        assert_eq!(find("Unpinned"), None);
        assert_eq!(find("Blindside"), None);
        assert_eq!(find("Maimer"), None);
        assert_eq!(find("Hits DPS"), None);
    }

    #[test]
    fn every_debuff_in_a_line_once_in_order() {
        let names = |t: &str| find_all(t).iter().map(|d| d.name).collect::<Vec<_>>();
        assert_eq!(names("Poisoned, Shocked"), ["Poisoned", "Shocked"]);
        assert_eq!(
            names("1.0 Poison, 2.0 Necrotic Poison"),
            ["Poisoned", "Necrotic Poison"],
            "Necrotic Poison isn't also counted as Poison"
        );
        assert_eq!(names("Poison 10 · Poison 20"), ["Poisoned"]);
        assert!(names("Ambushing, in Stealth").is_empty());
    }

    #[test]
    fn named_takes_a_name_or_a_word() {
        assert_eq!(named("Poison").map(|d| d.name), Some("Poisoned"));
        assert_eq!(named("withered").map(|d| d.name), Some("Withered"));
        assert_eq!(named("Stealth"), None);
    }

    /// Every picture is a `.dds` under the game's art, each named once.
    #[test]
    fn every_picture_is_a_game_art_path() {
        for d in ALL {
            assert!(
                d.art.starts_with("Art/2DArt/") && d.art.ends_with(".dds"),
                "{}",
                d.name
            );
            assert!(!d.words.is_empty(), "{}", d.name);
        }
    }
}
