//! Text for the game's own search box, over a stash tab or a vendor's
//! window: what it matches lights up. "Waystones with at least 40% item
//! rarity" (Ches, 2026-12-26) becomes `"item rarity:.*([4-9]\d|\d\d\d)%"`.
//!
//! What the box understands (guides read 2026-12-26: Exiled Bench,
//! poepricecheck.eu, Mobalytics, vulkk.com):
//!
//! - Text in double quotes is a regular expression, matched against the
//!   item's lines as its tooltip shows them, capitals or not.
//! - Several quoted parts must all match; one starting with `!` must not.
//! - It takes [`LIMIT`] characters, and cuts off the rest without a word.
//!
//! The limit is why this is more than gluing words together. A mod is named
//! by the shortest run of its words that no other waystone mod has, one run
//! standing for several mods where it can ("temporal chains" for the curse
//! and its periodic kind). Whole words are tried first, since they can't
//! turn up in a rare's made-up name; only a search that wouldn't fit is
//! squeezed into bits of words ([`Squeeze`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::waystone::same;

/// The most characters the game's search box takes.
pub const LIMIT: usize = 250;

/// The highest tier a waystone has.
pub const TOP_TIER: u32 = 16;

/// The bonuses in a waystone's header, each the sum of what its mods pay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bonus {
    ItemRarity,
    PackSize,
    MonsterRarity,
    MonsterEffectiveness,
    DropChance,
}

impl Bonus {
    pub const ALL: [Bonus; 5] = [
        Bonus::ItemRarity,
        Bonus::PackSize,
        Bonus::MonsterRarity,
        Bonus::MonsterEffectiveness,
        Bonus::DropChance,
    ];

    /// Its name on the waystone.
    pub fn label(self) -> &'static str {
        match self {
            Bonus::ItemRarity => "Item Rarity",
            Bonus::PackSize => "Pack Size",
            Bonus::MonsterRarity => "Monster Rarity",
            Bonus::MonsterEffectiveness => "Monster Effectiveness",
            Bonus::DropChance => "Waystone Drop Chance",
        }
    }

    /// The end of its name, enough to tell it from the others.
    fn short(self) -> &'static str {
        match self {
            Bonus::ItemRarity => "m rarity",
            Bonus::PackSize => "k size",
            Bonus::MonsterRarity => "r rarity",
            Bonus::MonsterEffectiveness => "eness",
            Bonus::DropChance => "p chance",
        }
    }
}

/// Every mod a waystone can have, as `stats.ndjson` words them (poe2db's
/// waystone page, read 2026-12-26): what the mods to avoid and to want are
/// picked from, and what a mod's words mustn't be mistaken for.
pub const MODS: &[&str] = &[
    "#% increased Monster Damage",
    "Monsters deal #% of Damage as Extra Fire",
    "Monsters deal #% of Damage as Extra Cold",
    "Monsters deal #% of Damage as Extra Lightning",
    "Monsters deal #% of Damage as Extra Chaos",
    "Monster Damage Penetrates #% Elemental Resistances",
    "Monsters have #% increased Critical Hit Chance",
    "Monsters have #% increased Attack, Cast and Movement Speed",
    "Monsters have #% increased Accuracy Rating",
    "Monsters have #% increased Area of Effect",
    "Monsters fire # additional Projectiles",
    "Monsters have #% chance to Poison on Hit",
    "Monsters have #% chance to inflict Bleeding on Hit",
    "Monsters Break Armour equal to #% of Physical Damage dealt",
    "Monsters have #% increased Stun Buildup",
    "Monster have #% increased Elemental Ailment Application",
    "Monsters inflict # Grasping Vine on Hit",
    "#% more Monster Life",
    "#% Monster Elemental Resistances",
    "Monsters are Armoured",
    "Monsters are Evasive",
    "Monsters gain #% of maximum Life as Extra maximum Energy Shield",
    "Monsters have #% increased Ailment Threshold",
    "Monsters have #% increased Stun Threshold",
    "Monsters take #% reduced Extra Damage from Critical Hits",
    "#% less effect of Curses on Monsters",
    "#% maximum Player Resistances",
    "Players gain #% reduced Flask Charges",
    "Players have #% less Recovery Rate of Life and Energy Shield",
    "Players have #% less Cooldown Recovery Rate",
    "Players are periodically Cursed with Enfeeble",
    "Players are periodically Cursed with Temporal Chains",
    "Players are periodically Cursed with Elemental Weakness",
    "Area has patches of Ignited Ground",
    "Area has patches of Chilled Ground",
    "Area has patches of Shocked Ground",
    "Area has patches of Mana Siphoning Ground",
    "Natural Rare Monsters in Area Eat the Souls of slain Monsters in their Presence",
    "Players in Area are #% Delirious",
];

/// The rest of a waystone's tooltip. A mod's words mustn't be in it either,
/// or the search would leave out (or light up) every waystone.
const ALWAYS_THERE: &[&str] = &[
    "Waystone (Tier 15)",
    "Revives Available: 2",
    "Item Rarity: +40%",
    "Pack Size: +30%",
    "Magic Monsters: +30%",
    "Rare Monsters: +30%",
    "Monster Rarity: +30%",
    "Monster Effectiveness: +30%",
    "Waystone Drop Chance: +75%",
    "Item Level: 80",
    "Can be used in a Map Device, allowing you to enter a Map. Waystones can only be used once.",
    "Corrupted",
    "Unidentified",
];

/// What to look for in a tab of waystones.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Waystones {
    /// The lowest tier; 0: any.
    pub tier: u32,
    /// The least of each bonus, in percent; one missing or 0: any.
    pub least: BTreeMap<Bonus, u32>,
    /// Leave out the ones with a mod to avoid (the waystone check's list).
    pub leave_out: bool,
    /// Only the ones with at least one of the mods wanted (its other list).
    pub must_have: bool,
}

impl Default for Waystones {
    /// Ches's own example, so the window opens with a search that works.
    fn default() -> Self {
        Waystones {
            tier: 0,
            least: BTreeMap::from([(Bonus::ItemRarity, 40)]),
            leave_out: true,
            must_have: false,
        }
    }
}

/// A mod to look for on gear, at a vendor or in a tab.
pub struct GearMod {
    /// What the kept settings call it: never changed.
    pub id: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    /// Its line, as `stats.ndjson` has it: its one number first.
    pub line: &'static str,
    /// The start of what follows the number, enough to tell it from the
    /// other mods.
    short: &'static str,
    /// The least looked for until the player says otherwise.
    pub usual: u32,
    /// Whether the number is a percentage.
    pub percent: bool,
}

const fn gear(
    id: &'static str,
    group: &'static str,
    label: &'static str,
    line: &'static str,
    short: &'static str,
    usual: u32,
    percent: bool,
) -> GearMod {
    GearMod {
        id,
        group,
        label,
        line,
        short,
        usual,
        percent,
    }
}

/// The gear mods offered, by group: what any class looks for at a vendor.
/// Only mods whose whole worth is in one number at the start of the line.
#[rustfmt::skip]
pub const GEAR: &[GearMod] = &[
    gear("movement", "Boots", "Movement speed", "#% increased Movement Speed", "% increased mov", 30, true),
    gear("life", "Life and defence", "Life", "# to maximum Life", " to maximum l", 60, false),
    gear("mana", "Life and defence", "Mana", "# to maximum Mana", " to maximum m", 60, false),
    gear("energy_shield", "Life and defence", "Energy shield", "# to maximum Energy Shield", " to maximum e", 40, false),
    gear("spirit", "Life and defence", "Spirit", "# to Spirit", " to spi", 30, false),
    gear("fire", "Resistances", "Fire resistance", "#% to Fire Resistance", "% to fir", 25, true),
    gear("cold", "Resistances", "Cold resistance", "#% to Cold Resistance", "% to col", 25, true),
    gear("lightning", "Resistances", "Lightning resistance", "#% to Lightning Resistance", "% to lig", 25, true),
    gear("all_elemental", "Resistances", "All elemental resistances", "#% to all Elemental Resistances", "% to all e", 10, true),
    gear("chaos", "Resistances", "Chaos resistance", "#% to Chaos Resistance", "% to chaos r", 10, true),
    gear("strength", "Attributes", "Strength", "# to Strength", " to str", 20, false),
    gear("dexterity", "Attributes", "Dexterity", "# to Dexterity", " to dex", 20, false),
    gear("intelligence", "Attributes", "Intelligence", "# to Intelligence", " to int", 20, false),
    gear("physical", "Attacks", "Increased physical damage", "#% increased Physical Damage", "% increased ph", 50, true),
    gear("attack_speed", "Attacks", "Attack speed", "#% increased Attack Speed", "% increased attack s", 10, true),
    gear("critical", "Attacks", "Critical hit chance", "#% increased Critical Hit Chance", "% increased critical h", 20, true),
    gear("melee_levels", "Attacks", "Levels of melee skills", "# to Level of all Melee Skills", " to level of all me", 1, false),
    gear("projectile_levels", "Attacks", "Levels of projectile skills", "# to Level of all Projectile Skills", " to level of all pr", 1, false),
    gear("spell_damage", "Spells and minions", "Spell damage", "#% increased Spell Damage", "% increased spell d", 30, true),
    gear("cast_speed", "Spells and minions", "Cast speed", "#% increased Cast Speed", "% increased cast", 10, true),
    gear("spell_levels", "Spells and minions", "Levels of spell skills", "# to Level of all Spell Skills", " to level of all sp", 1, false),
    gear("minion_levels", "Spells and minions", "Levels of minion skills", "# to Level of all Minion Skills", " to level of all mi", 1, false),
    gear("rarity", "Loot", "Rarity of items found", "#% increased Rarity of Items found", "% increased ra", 10, true),
];

/// What to look for on gear.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gear {
    /// The [`GEAR`] ticked, by id, each with the least of it.
    pub least: BTreeMap<String, u32>,
    /// An item needs every one of them, not just one.
    pub all: bool,
}

impl Default for Gear {
    fn default() -> Self {
        Gear {
            least: BTreeMap::from([("movement".to_owned(), 30)]),
            all: false,
        }
    }
}

/// How much the search is shortened, from not at all on: the first that
/// fits [`LIMIT`] is used.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Squeeze {
    /// Two whole words or more: no rare waystone's name has them.
    Words,
    /// Any run of at least this many characters.
    Bits(usize),
}

const SQUEEZES: [Squeeze; 3] = [
    Squeeze::Words,
    Squeeze::Bits(6),
    // No shorter: four characters ("ed c") turn up in a rare's name or by
    // chance across two words of another line.
    Squeeze::Bits(5),
];

/// The search text for waystones; empty when nothing is asked for. It can
/// come out longer than [`LIMIT`], which the caller must say.
pub fn waystones(ask: &Waystones, avoid: &[String], want: &[String]) -> String {
    let avoid: &[String] = if ask.leave_out { avoid } else { &[] };
    let want: &[String] = if ask.must_have { want } else { &[] };
    fitting(|squeeze| {
        let mut parts = Vec::new();
        if ask.tier > 0 {
            parts.push(tier(ask.tier));
        }
        for (bonus, least) in ask.least.iter().filter(|(_, least)| **least > 0) {
            let name = match squeeze {
                Squeeze::Words => bonus.label().to_lowercase(),
                Squeeze::Bits(_) => bonus.short().to_owned(),
            };
            // `.*` for the plus sign, and whatever else GGG puts there.
            parts.push(format!("{name}:.*{}%", at_least(*least)));
        }
        let wanted = names(want, squeeze);
        if !wanted.is_empty() {
            parts.push(wanted.join("|"));
        }
        let avoided = names(avoid, squeeze);
        // "None of these" alone is true of everything else in a mixed tab.
        if !avoided.is_empty() && parts.is_empty() {
            parts.push("waystone".to_owned());
        }
        if !avoided.is_empty() {
            parts.push(format!("!{}", avoided.join("|")));
        }
        quoted(&parts)
    })
}

/// The search text for gear; empty when nothing is ticked.
pub fn gear_search(ask: &Gear) -> String {
    fitting(|squeeze| {
        // In the window's order, whatever order they are kept in.
        let mods: Vec<String> = GEAR
            .iter()
            .filter_map(|m| Some((m, *ask.least.get(m.id)?)))
            .map(|(m, least)| {
                let after = match squeeze {
                    Squeeze::Words => m.line.trim_start_matches('#').to_lowercase(),
                    Squeeze::Bits(_) => m.short.to_owned(),
                };
                format!("{}{after}", at_least(least))
            })
            .collect();
        match ask.all {
            true => quoted(&mods),
            false if mods.is_empty() => String::new(),
            false => quoted(&[mods.join("|")]),
        }
    })
}

/// How long a search is, as the game's box counts it.
pub fn length(search: &str) -> usize {
    search.chars().count()
}

/// The least squeezed text that fits, or the most squeezed.
fn fitting(build: impl Fn(Squeeze) -> String) -> String {
    let mut text = String::new();
    for squeeze in SQUEEZES {
        text = build(squeeze);
        if length(&text) <= LIMIT {
            break;
        }
    }
    text
}

fn quoted(parts: &[String]) -> String {
    let parts: Vec<String> = parts.iter().map(|p| format!("\"{p}\"")).collect();
    parts.join(" ")
}

/// `Waystone (Tier 15)` of this tier or a higher one.
fn tier(least: u32) -> String {
    let least = least.min(TOP_TIER);
    let ones = |from: u32, to: u32| match from == to {
        true => from.to_string(),
        false => format!("[{from}-{to}]"),
    };
    let teens = format!("1{}", ones(least.max(10) - 10, TOP_TIER - 10));
    match least {
        0..10 => format!(r"tier ({}|{teens})\)", ones(least.max(1), 9)),
        _ => format!(r"tier {teens}\)"),
    }
}

/// A pattern for whole numbers from `least` up (to 999). It isn't told
/// where the number starts, which is no matter: a longer number ending in
/// one big enough is bigger still.
fn at_least(least: u32) -> String {
    let least = least.clamp(1, 999);
    let digits: Vec<u32> = least
        .to_string()
        .chars()
        .filter_map(|c| c.to_digit(10))
        .collect();
    let class = |from: u32| match from {
        0 => r"\d".to_owned(),
        9 => "9".to_owned(),
        _ => format!("[{from}-9]"),
    };
    // 45 is 4[5-9] or [5-9]\d. 40 is [4-9]\d alone: after its last digit
    // that isn't 0 come any.
    let last = digits.iter().rposition(|d| *d != 0).unwrap_or(0);
    let mut kinds: Vec<String> = Vec::new();
    for at in (0..=last).rev() {
        let from = if at == last {
            digits[at]
        } else {
            digits[at] + 1
        };
        if from > 9 {
            continue;
        }
        let before: String = digits[..at].iter().map(u32::to_string).collect();
        let after = r"\d".repeat(digits.len() - at - 1);
        kinds.push(format!("{before}{}{after}", class(from)));
    }
    if digits.len() < 3 {
        kinds.push(r"\d".repeat(digits.len() + 1));
    }
    match kinds.as_slice() {
        [one] => one.clone(),
        _ => format!("({})", kinds.join("|")),
    }
}

/// Words that name each of these mods and no other mod, fewest first: a
/// run that several of them share stands for them all.
fn names(mods: &[String], squeeze: Squeeze) -> Vec<String> {
    let lower = |s: &str| s.to_lowercase();
    let mut out: Vec<String> = Vec::new();
    let mut left: Vec<String> = Vec::new();
    for m in mods {
        match in_header(m) {
            Some(name) if !out.iter().any(|o| o == name) => out.push(name.to_owned()),
            Some(_) => {}
            None => left.push(lower(m)),
        }
    }
    let others: Vec<String> = MODS
        .iter()
        .filter(|m| !mods.iter().any(|marked| same(marked, m)))
        .chain(ALWAYS_THERE)
        .map(|m| lower(m))
        .collect();
    while let Some(first) = left.first().cloned() {
        let covered = |run: &str| left.iter().filter(|m| m.contains(run)).count();
        let best = runs(&first, squeeze)
            .into_iter()
            .filter(|run| !others.iter().any(|o| o.contains(run)))
            // The first of the best: `min_by_key` keeps the earliest.
            .min_by_key(|run| (std::cmp::Reverse(covered(run)), run.len()));
        // All of its words are in another mod too: its longest part, which
        // then takes that mod along.
        let name = best.unwrap_or_else(|| {
            parts(&first)
                .into_iter()
                .max_by_key(|p| p.len())
                .unwrap_or_default()
        });
        left.retain(|m| *m != first && (name.is_empty() || !m.contains(&name)));
        if !name.is_empty() {
            out.push(name);
        }
    }
    out
}

/// "Map has #% increased number of Rare Monsters" and its like aren't
/// written among a waystone's mods: they are sums in its header.
fn in_header(template: &str) -> Option<&'static str> {
    const HEADER: [(&str, &str); 3] = [
        (
            "Map has #% increased number of Rare Monsters",
            "rare monsters:",
        ),
        ("Map has #% increased Magic Monsters", "magic monsters:"),
        ("Map has #% increased Monster Rarity", "monster rarity:"),
    ];
    HEADER
        .iter()
        .find(|(line, _)| same(line, template))
        .map(|(_, name)| *name)
}

/// A mod's text between its numbers. Only letters, spaces and commas: the
/// rest would have to be escaped, or (a line break) can't be matched.
fn parts(lower: &str) -> Vec<String> {
    lower
        .split(|c: char| !(c.is_ascii_lowercase() || c == ' ' || c == ','))
        .map(|p| p.trim_matches([' ', ',']).to_owned())
        .filter(|p| !p.is_empty())
        .collect()
}

/// The runs of a mod's text that may name it.
fn runs(lower: &str, squeeze: Squeeze) -> Vec<String> {
    let mut out = Vec::new();
    for part in parts(lower) {
        match squeeze {
            Squeeze::Words => {
                let words: Vec<&str> = part.split(' ').collect();
                for from in 0..words.len() {
                    for to in from + 2..=words.len() {
                        out.push(words[from..to].join(" "));
                    }
                }
            }
            Squeeze::Bits(least) => {
                // ASCII only (see `parts`), so bytes are characters.
                for from in 0..part.len() {
                    for to in from + least..=part.len() {
                        let run = &part[from..to];
                        if run.trim() == run {
                            out.push(run.to_owned());
                        }
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::waystone::{AVOID, WANT};

    fn owned(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    /// Whether the game's box, as the guides describe it, lights an item.
    fn lights(search: &str, item: &str) -> bool {
        assert!(!search.is_empty());
        search
            .split('"')
            .filter(|p| !p.trim().is_empty())
            .all(|part| {
                let (not, pattern) = match part.strip_prefix('!') {
                    Some(rest) => (true, rest),
                    None => (false, part),
                };
                let re = regex::Regex::new(&format!("(?i){pattern}")).unwrap();
                re.is_match(item) != not
            })
    }

    fn fixture(name: &str) -> String {
        let path = format!("{}/../../fixtures/items/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(path).unwrap()
    }

    fn waystone(rarity: u32, mods: &[&str]) -> String {
        format!(
            "Blasted Control\nWaystone (Tier 15)\nRevives Available: 0\nPack Size: +20%\n\
             Item Rarity: +{rarity}%\nMonster Rarity: +32%\nWaystone Drop Chance: +90%\n\
             Item Level: 79\n{}\nCan be used in a Map Device, allowing you to enter a Map. \
             Waystones can only be used once.\nCorrupted",
            mods.join("\n").replace('#', "24")
        )
    }

    fn only(bonus: Bonus, least: u32) -> Waystones {
        Waystones {
            tier: 0,
            least: BTreeMap::from([(bonus, least)]),
            leave_out: false,
            must_have: false,
        }
    }

    #[test]
    fn a_number_from_the_least_up_matches_and_no_smaller_one() {
        for least in 1..=999 {
            let re = regex::Regex::new(&format!("^a:.*{}%$", at_least(least))).unwrap();
            for n in 1..=999 {
                assert_eq!(re.is_match(&format!("a: +{n}%")), n >= least, "{least} {n}");
            }
        }
    }

    #[test]
    fn at_least_40_item_rarity_is_chess_example() {
        let search = waystones(&only(Bonus::ItemRarity, 40), &[], &[]);
        assert_eq!(search, r#""item rarity:.*([4-9]\d|\d\d\d)%""#);
        assert!(!lights(&search, &waystone(39, &[])));
        assert!(lights(&search, &waystone(40, &[])));
        assert!(lights(&search, &waystone(104, &[])));
        // Its Monster Rarity (32%) is another line; so is 17% on a real one.
        assert!(!lights(
            &search,
            &fixture("ee2_rare_map_fake_all_props.txt")
        ));
    }

    #[test]
    fn a_bonus_is_told_from_the_others_short_or_long() {
        let real = fixture("ee2_rare_map_fake_all_props.txt");
        for (bonus, has) in [
            (Bonus::ItemRarity, 17),
            (Bonus::PackSize, 20),
            (Bonus::MonsterRarity, 32),
            (Bonus::MonsterEffectiveness, 45),
            (Bonus::DropChance, 90),
        ] {
            assert!(lights(&waystones(&only(bonus, has), &[], &[]), &real));
            assert!(!lights(&waystones(&only(bonus, has + 1), &[], &[]), &real));
            let short = |least| format!("\"{}:.*{}%\"", bonus.short(), at_least(least));
            assert!(lights(&short(has), &real));
            assert!(!lights(&short(has + 1), &real), "{bonus:?}");
        }
    }

    #[test]
    fn a_tier_and_higher() {
        for least in 1..=TOP_TIER {
            let ask = Waystones {
                tier: least,
                least: BTreeMap::new(),
                leave_out: false,
                must_have: false,
            };
            let search = waystones(&ask, &[], &[]);
            for t in 1..=TOP_TIER {
                let item = format!("Waystone (Tier {t})\nItem Level: 80");
                assert_eq!(lights(&search, &item), t >= least, "{search} {t}");
            }
        }
    }

    /// Any one mod avoided leaves out the maps with it and no others, at
    /// every length of search.
    #[test]
    fn each_mod_is_told_from_every_other() {
        for squeeze in SQUEEZES {
            for m in MODS {
                let name = names(&owned(&[m]), squeeze);
                assert_eq!(name.len(), 1, "{m}");
                let search = format!("\"{}\"", name[0]);
                for other in MODS {
                    assert_eq!(
                        lights(&search, &waystone(50, &[other])),
                        m == other,
                        "{search} for {m:?} on {other:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_default_marks_leave_out_what_they_name() {
        let ask = Waystones::default();
        let search = waystones(&ask, &owned(AVOID), &owned(WANT));
        assert!(length(&search) <= LIMIT, "{search}");
        for m in MODS {
            let avoided = AVOID.contains(m);
            assert_eq!(lights(&search, &waystone(60, &[m])), !avoided, "{m}");
        }
        // Both kinds of the curse go by the words they share.
        assert_eq!(search.matches("temporal").count(), 1, "{search}");
    }

    #[test]
    fn every_mod_avoided_still_says_what_it_can() {
        let all = owned(MODS);
        let search = waystones(&Waystones::default(), &all, &[]);
        for m in MODS {
            assert!(!lights(&search, &waystone(60, &[m])), "{m}");
        }
        // 20 of them fit: far more than a build avoids.
        let half = waystones(&Waystones::default(), &all[..20], &[]);
        assert!(length(&half) <= LIMIT, "{} {half}", length(&half));
        for (i, m) in MODS.iter().enumerate() {
            assert_eq!(lights(&half, &waystone(60, &[m])), i >= 20, "{half} {m}");
        }
    }

    #[test]
    fn avoiding_alone_lights_only_waystones() {
        let ask = Waystones {
            least: BTreeMap::new(),
            ..Waystones::default()
        };
        let search = waystones(&ask, &owned(AVOID), &[]);
        assert!(lights(&search, &waystone(5, &[])));
        assert!(!lights(&search, "Ruby Ring\n+30% to Cold Resistance"));
        assert_eq!(waystones(&ask, &[], &[]), "", "nothing asked for");
    }

    #[test]
    fn a_wanted_mod_must_be_there() {
        let ask = Waystones {
            must_have: true,
            leave_out: false,
            least: BTreeMap::new(),
            tier: 0,
        };
        let want = owned(&[WANT[0], "Monsters are Armoured"]);
        let search = waystones(&ask, &[], &want);
        // More rare monsters is a line of the header, not a mod's.
        assert!(lights(&search, &fixture("ee2_rare_map.txt")));
        assert!(lights(&search, &waystone(5, &["Monsters are Armoured"])));
        assert!(!lights(&search, &waystone(5, &["Monsters are Evasive"])));
    }

    #[test]
    fn every_line_is_one_the_game_writes() {
        let index = crate::stats::index();
        for line in MODS.iter().copied().chain(GEAR.iter().map(|g| g.line)) {
            // By its wording, not its stat's name: "less" is the "more"
            // stat's other way round.
            assert!(
                index.lookup(line).next().is_some(),
                "{line:?} isn't in stats.ndjson"
            );
        }
    }

    /// Each gear mod's short text finds its own line, and among the other
    /// gear mods offered no other.
    #[test]
    fn a_gear_mod_is_told_from_the_others_short_or_long() {
        for g in GEAR {
            let full = gear_search(&Gear {
                least: BTreeMap::from([(g.id.to_owned(), 20)]),
                all: false,
            });
            let short = format!("\"{}{}\"", at_least(20), g.short);
            for other in GEAR {
                let on = |n: &str| format!("Test Coil\n{}", other.line.replace('#', n));
                for search in [&full, &short] {
                    assert_eq!(lights(search, &on("25")), g.id == other.id, "{search}");
                    assert!(!lights(search, &on("19")), "{search}");
                }
            }
        }
    }

    #[test]
    fn any_or_all_of_the_gear_mods() {
        let ring = "Ruby Ring\n+80 to maximum Life\n+30% to Cold Resistance";
        let mut ask = Gear {
            least: BTreeMap::from([("life".to_owned(), 70), ("fire".to_owned(), 20)]),
            all: false,
        };
        assert!(lights(&gear_search(&ask), ring));
        ask.all = true;
        assert!(!lights(&gear_search(&ask), ring));
        ask.least = BTreeMap::from([("life".to_owned(), 70), ("cold".to_owned(), 30)]);
        assert!(lights(&gear_search(&ask), ring));
        // One from a newer version of the app, or none: no search at all.
        ask.least = BTreeMap::from([("not_known".to_owned(), 1)]);
        assert_eq!(gear_search(&ask), "");
        ask.all = false;
        assert_eq!(gear_search(&ask), "");
    }

    #[test]
    fn boots_with_30_movement_speed() {
        let search = gear_search(&Gear::default());
        assert_eq!(search, r#""([3-9]\d|\d\d\d)% increased movement speed""#);
        assert!(lights(&search, "Boots\n30% increased Movement Speed"));
        assert!(!lights(&search, "Boots\n25% increased Movement Speed"));
    }

    #[test]
    fn a_long_gear_list_is_shortened_to_fit() {
        let ask = Gear {
            least: GEAR
                .iter()
                .take(8)
                .map(|g| (g.id.to_owned(), g.usual))
                .collect(),
            all: false,
        };
        let search = gear_search(&ask);
        assert!(length(&search) <= LIMIT, "{} {search}", length(&search));
    }
}
