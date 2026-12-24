//! Every reward of the game's Runeshape Combinations page, priced: the
//! "Runeshape Rewards" tab of "Market at a glance".
//!
//! Why it exists: the page lists what a remnant's runes can make by name
//! only, and Ches wanted to see at a glance which one is worth most
//! (2026-12-24, over four Sagas). The rewards are spread over six poe.ninja
//! categories, some oddly filed (the Sagas are among the omens), so this
//! puts them side by side, as the page words them: "3x Chaos Orb" is priced
//! as three. The gems poe.ninja doesn't list come from the trade site
//! ([`crate::kalguuran`]).
//!
//! Left out, having no one price: the random uniques ("Unique Ring", "Rare
//! Unique Item"), "5x Random Currency", and the low uncut gems, whose level
//! the page doesn't say.

use serde::Serialize;

use crate::kalguuran;
use crate::market::{self, Board, Row};
use crate::ninja::ExchangeOverview;
use crate::price::Rates;

const SAGAS: &str = "Sagas";
const CURRENCY: &str = "Currency";
const RUNES: &str = "Runes";
const ALLOYS: &str = "Alloys and fluxes";
const UNCUT: &str = "Uncut gems";
const SKILLS: &str = "Skill gems";
const SUPPORTS: &str = "Support gems";

/// The kinds of reward, in the order they are offered to pick from.
pub const SECTIONS: &[&str] = &[SAGAS, CURRENCY, RUNES, ALLOYS, UNCUT, SKILLS, SUPPORTS];

/// Rewards poe.ninja has no category for, so none is asked: only named as
/// having no price.
const NOT_ON_NINJA: &[&str] = &["Krillson's Bay Key", "Verisium Pile"];

/// Rewards of one kind that come in the same amounts.
struct Group {
    /// The poe.ninja category that lists them.
    ninja: &'static str,
    section: &'static str,
    /// How many of it the page's combinations give (one combination each).
    amounts: &'static [u32],
    names: &'static [&'static str],
}

/// The page's rewards but the Kalguuran gems, which come from the item list
/// ([`kalguuran::names`]). From poe2db's copy of the game's table (all 324
/// combinations, read 2026-12-24, patch 1.0.1). A list kept here, not read
/// from the game's files, because nobody has worked out that table's layout;
/// a reward a later patch adds is only missing until it is added here.
#[rustfmt::skip]
const GROUPS: &[Group] = &[
    Group {
        ninja: "Ritual",
        section: SAGAS,
        amounts: &[1],
        names: &[
            "Aldur's Saga", "Medved's Saga", "Olroth's Saga", "Uhtred's Saga", "Vorana's Saga",
        ],
    },
    Group {
        ninja: "Currency",
        section: CURRENCY,
        amounts: &[1],
        names: &[
            "Mirror of Kalandra", "Hinekora's Lock", "Perfect Jeweller's Orb",
            "Greater Jeweller's Orb", "Lesser Jeweller's Orb",
        ],
    },
    Group {
        ninja: "Currency",
        section: CURRENCY,
        amounts: &[1, 2, 3, 10],
        names: &[
            "Divine Orb", "Chaos Orb",
        ],
    },
    Group {
        ninja: "Currency",
        section: CURRENCY,
        amounts: &[1, 2, 3],
        names: &[
            "Orb of Annulment", "Orb of Chance", "Exalted Orb", "Gemcutter's Prism",
            "Glassblower's Bauble", "Regal Orb", "Artificer's Orb",
        ],
    },
    Group {
        ninja: "Currency",
        section: CURRENCY,
        amounts: &[1, 3],
        names: &[
            "Perfect Chaos Orb", "Perfect Exalted Orb", "Perfect Orb of Transmutation",
            "Perfect Orb of Augmentation", "Greater Chaos Orb", "Greater Exalted Orb",
            "Greater Regal Orb", "Greater Orb of Transmutation", "Greater Orb of Augmentation",
            "Orb of Alchemy",
        ],
    },
    Group {
        ninja: "Currency",
        section: CURRENCY,
        amounts: &[3],
        names: &[
            "Perfect Regal Orb",
        ],
    },
    Group {
        ninja: "Currency",
        section: CURRENCY,
        amounts: &[1, 2],
        names: &[
            "Orb of Transmutation", "Orb of Augmentation",
        ],
    },
    Group {
        ninja: "Currency",
        section: CURRENCY,
        amounts: &[2, 4, 6],
        names: &[
            "Blacksmith's Whetstone", "Arcanist's Etcher", "Armourer's Scrap",
        ],
    },
    Group {
        ninja: "Runes",
        section: RUNES,
        amounts: &[1],
        names: &[
            "Aldur's Legacy", "Medved's Boon", "Olroth's Boon", "Uhtred's Boon",
            "Vorana's Boon", "Serle's Triumph", "Uhtred's Sidereus", "Medved's Tending",
            "Kolr's Hunt", "Thrud's Might", "Katla's Gloom", "Vorana's Carnage",
            "Cadigan's Epiphany", "Betrayal of Aldur", "Astrid's Creativity", "Ire of Aldur",
            "Passion of Aldur", "Breath of Aldur", "Farrul's Rune of the Chase",
            "Hedgewitch Assandra's Rune of Wisdom", "Countess Seske's Rune of Archery",
            "Thane Girt's Rune of Wildness", "Courtesan Mannan's Rune of Cruelty",
            "Saqawal's Rune of Memory", "Thane Grannell's Rune of Mastery",
            "Farrul's Rune of Grace", "Fenumus' Rune of Agony", "Saqawal's Rune of the Sky",
            "The Greatwolf's Rune of Willpower", "The Greatwolf's Rune of Claws",
            "Thane Leld's Rune of Spring", "Lady Hestra's Rune of Winter",
            "Thane Myrk's Rune of Summer", "Fenumus' Rune of Draining",
            "Fenumus' Rune of Spinning", "Craiceann's Rune of Recovery",
            "Farrul's Rune of the Hunt", "Saqawal's Rune of Erosion",
            "Craiceann's Rune of Warding", "Masterwork Rune", "Warding Rune of Hollowing",
            "Warding Rune of Bodyguards", "Warding Rune of Equinox",
            "Warding Rune of Obsession", "Warding Rune of Armature",
            "Warding Rune of Symbiosis", "Warding Rune of Salvaging",
            "Warding Rune of Annihilation", "Warding Rune of Heart", "Warding Rune of Glancing",
            "Warding Rune of Stability", "Warding Rune of Nourishment",
            "Warding Rune of Courage", "Warding Rune of Desperation",
            "Warding Rune of Disintegration", "Warding Rune of Protection",
            "Warding Rune of Reinforcement", "Ancient Rune of Witchcraft",
            "Ancient Rune of Decay", "Ancient Rune of Discovery", "Ancient Rune of Control",
            "Ancient Rune of Prowess", "Ancient Rune of Shattering",
            "Ancient Rune of the Titan", "Ancient Rune of Mechanism", "Ancient Rune of Blades",
            "Ancient Rune of Extraction", "Ancient Rune of Dueling",
            "Ancient Rune of Retaliation", "Ancient Rune of Detonation",
            "Ancient Rune of Animosity", "Ancient Rune of the Horde",
            "Ancient Rune of Splinters", "Rune of Confrontation", "Rune of Vital Flame",
            "Rune of Reach", "Rune of Consistency", "Rune of the Blossom", "Rune of the Prism",
            "Rune of Foundations", "Rune of Accumulation", "Rune of Renown",
            "Rune of Culmination", "Rune of Liberation", "Rune of the Hunt", "Rune of Vitality",
            "Greater Charging Rune", "Greater Ward Rune", "Greater Stone Rune",
            "Greater Robust Rune", "Greater Inspiration Rune", "Greater Mind Rune",
            "Greater Storm Rune", "Greater Rebirth Rune", "Greater Body Rune",
            "Greater Resolve Rune", "Greater Desert Rune", "Greater Iron Rune",
            "Greater Adept Rune", "Greater Glacial Rune", "Greater Vision Rune",
            "Charging Rune", "Ward Rune", "Stone Rune", "Robust Rune", "Inspiration Rune",
            "Mind Rune", "Storm Rune", "Rebirth Rune", "Body Rune", "Resolve Rune",
            "Desert Rune", "Iron Rune", "Adept Rune", "Glacial Rune", "Vision Rune",
            "Lesser Charging Rune", "Lesser Ward Rune", "Lesser Stone Rune",
            "Lesser Robust Rune", "Lesser Inspiration Rune", "Lesser Mind Rune",
            "Lesser Storm Rune", "Lesser Rebirth Rune", "Lesser Body Rune",
            "Lesser Resolve Rune", "Lesser Desert Rune", "Lesser Iron Rune",
            "Lesser Adept Rune", "Lesser Glacial Rune", "Lesser Vision Rune",
        ],
    },
    Group {
        ninja: "Verisium",
        section: ALLOYS,
        amounts: &[1],
        names: &[
            "The Runefather's Alloy", "The Runebinder's Alloy", "Transcendent Alloy",
            "Celestial Alloy", "Sovereign Alloy", "Mystic Alloy", "Prismatic Alloy",
            "Swift Alloy", "Cyclonic Alloy", "Expansive Alloy", "Protective Alloy",
            "Adaptive Alloy",
        ],
    },
    Group {
        ninja: "Verisium",
        section: ALLOYS,
        amounts: &[1, 2],
        names: &[
            "Runic Alloy",
        ],
    },
    Group {
        ninja: "Expedition",
        section: ALLOYS,
        amounts: &[1],
        names: &[
            "Perfect Flux", "Void Flux", "Crackling Flux", "Blazing Flux", "Chilling Flux",
            "Thaumaturgic Flux (Level 20)", "Thaumaturgic Flux (Level 19)",
            "Thaumaturgic Flux (Level 18)", "Thaumaturgic Flux (Level 17)",
            "Thaumaturgic Flux (Level 16)", "Thaumaturgic Flux (Level 15)",
            "Thaumaturgic Flux (Level 14)", "Thaumaturgic Flux (Level 13)",
            "Thaumaturgic Flux (Level 12)", "Thaumaturgic Flux (Level 11)",
            "Thaumaturgic Flux (Level 10)", "Thaumaturgic Flux (Level 9)",
            "Thaumaturgic Flux (Level 8)", "Thaumaturgic Flux (Level 7)",
            "Thaumaturgic Flux (Level 6)", "Thaumaturgic Flux (Level 5)",
        ],
    },
    Group {
        ninja: "UncutGems",
        section: UNCUT,
        amounts: &[1],
        names: &[
            "Uncut Skill Gem (Level 20)", "Uncut Spirit Gem (Level 20)",
            "Uncut Skill Gem (Level 19)", "Uncut Spirit Gem (Level 19)",
        ],
    },
];

/// The poe.ninja categories the tab needs, once each (the gems' own,
/// [`kalguuran::NINJA_KIND`], aside).
pub fn ninja_kinds() -> Vec<&'static str> {
    let mut kinds: Vec<&str> = Vec::new();
    for g in GROUPS {
        if !kinds.contains(&g.ninja) {
            kinds.push(g.ninja);
        }
    }
    kinds
}

/// What the tab says besides its rows.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Status {
    pub gems: kalguuran::Status,
    /// Rewards poe.ninja lists no price for.
    pub no_price: Vec<String>,
    /// The kinds missing because poe.ninja couldn't be asked just now, by
    /// their Market tabs' names.
    pub unavailable: Vec<String>,
}

/// The kind of reward a row of the tab is ([`SECTIONS`]).
pub fn section(row: &Row) -> &'static str {
    // Only the gems are of no other tab's item.
    if row.base.is_none() {
        return if kalguuran::is_support(&row.name) {
            SUPPORTS
        } else {
            SKILLS
        };
    }
    // "3x Chaos Orb": the name without the amount.
    let name = row
        .name
        .split_once("x ")
        .filter(|(n, _)| n.parse::<u32>().is_ok())
        .map_or(row.name.as_str(), |(_, name)| name);
    GROUPS
        .iter()
        .find(|g| g.names.iter().any(|n| n.eq_ignore_ascii_case(name)))
        .map_or(CURRENCY, |g| g.section)
}

/// The tab's rows, dearest first. `overviews`: each of [`ninja_kinds`] with
/// its answer, `None` where there was none. `gems`: the Kalguuran gems'
/// board ([`kalguuran::board`]).
pub fn board(
    overviews: &[(&'static str, Option<&ExchangeOverview>)],
    gems: (Board, kalguuran::Status),
    rates: &Rates,
    display: &str,
) -> (Board, Status) {
    let (gems, gem_status) = gems;
    let mut rows = gems.rows;
    let mut status = Status {
        gems: gem_status,
        no_price: NOT_ON_NINJA.iter().map(|&n| n.to_owned()).collect(),
        unavailable: Vec::new(),
    };
    for (kind, overview) in overviews {
        let Some(overview) = overview else {
            let label = market::tab(kind).map_or(*kind, |t| t.label);
            status.unavailable.push(label.to_owned());
            continue;
        };
        let lines = market::board(overview, Some(rates), display).rows;
        for group in GROUPS.iter().filter(|g| g.ninja == *kind) {
            for name in group.names {
                let line = lines.iter().find(|r| r.name.eq_ignore_ascii_case(name));
                let Some(line) = line else {
                    status.no_price.push((*name).to_owned());
                    continue;
                };
                rows.extend(
                    group
                        .amounts
                        .iter()
                        .filter_map(|&n| reward(line, n, rates, display)),
                );
            }
        }
    }
    rows.sort_by(|a, b| {
        let worth = |r: &Row| r.divines.unwrap_or(0.0);
        worth(b).total_cmp(&worth(a))
    });
    (Board { rows }, status)
}

/// `amount` of a poe.ninja row's item as one reward: the price of them all.
fn reward(line: &Row, amount: u32, rates: &Rates, display: &str) -> Option<Row> {
    let mut row = line.clone();
    row.base = Some(line.id.clone());
    if amount > 1 {
        let divines = line.divines? * f64::from(amount);
        let value = rates.to_primary(divines, "divine")?;
        // An id of its own: three Chaos Orbs are starred apart from ten.
        row.id = format!("{}-x{amount}", line.id);
        row.name = format!("{amount}x {}", line.name);
        row.price = rates.show(value, display)?;
        row.divines = Some(divines);
        row.value = rates.from_primary(value, display);
    }
    Some(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overview(name: &str) -> ExchangeOverview {
        let path = format!(
            "{}/../../fixtures/http/ninja/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    /// The board from the recorded Currency and Ritual answers, with
    /// poe.ninja's Runes out of reach.
    fn recorded() -> (Board, Status) {
        let currency = overview("exchange_currency.json");
        let ritual = overview("exchange_ritual.json");
        let rates = Rates::from_overview(&currency).unwrap();
        let mut scan = kalguuran::Scan::default();
        for name in ["Skyfall", "Runic Infusion"] {
            let price = kalguuran::GemPrice {
                exalted: Some(3.0),
                listings: 9,
                at: 1,
                alone: false,
            };
            scan.record("", "L", name, price);
        }
        board(
            &[
                ("Ritual", Some(&ritual)),
                ("Currency", Some(&currency)),
                ("Runes", None),
            ],
            kalguuran::board(&scan, "L", None, &rates, "exalted"),
            &rates,
            "exalted",
        )
    }

    #[test]
    fn the_sagas_are_there_dearest_first_and_the_omens_beside_them_are_not() {
        let (board, status) = recorded();
        let sagas: Vec<&Row> = board.rows.iter().filter(|r| section(r) == SAGAS).collect();
        // The four in Ches's screenshot (2026-12-24); poe.ninja has no
        // price for Aldur's.
        assert_eq!(sagas.len(), 4);
        assert!(sagas.windows(2).all(|w| w[0].divines >= w[1].divines));
        assert!(status.no_price.iter().any(|n| n == "Aldur's Saga"));
        assert!(!board.rows.iter().any(|r| r.name.starts_with("Omen")));
        assert!(
            board
                .rows
                .windows(2)
                .all(|w| w[0].divines.unwrap() >= w[1].divines.unwrap()),
            "and so is the whole tab"
        );
    }

    #[test]
    fn a_stack_is_priced_whole_under_an_id_of_its_own() {
        let (board, _) = recorded();
        let row = |name: &str| board.rows.iter().find(|r| r.name == name).unwrap();
        let (one, ten) = (row("Divine Orb"), row("10x Divine Orb"));
        assert!((ten.price.amount - 10.0).abs() < 1e-9, "{:?}", ten.price);
        assert!((ten.divines.unwrap() - 10.0 * one.divines.unwrap()).abs() < 1e-9);
        assert_ne!(one.id, ten.id);
        assert_eq!(one.base, ten.base, "the same picture");
        assert_eq!(section(ten), CURRENCY);
    }

    #[test]
    fn a_category_out_of_reach_is_named_not_called_unpriced() {
        let (_, status) = recorded();
        assert_eq!(status.unavailable, ["Runes"]);
        assert!(!status.no_price.iter().any(|n| n.contains("Rune")));
    }

    #[test]
    fn gems_are_told_apart_and_every_row_has_a_section() {
        let (board, _) = recorded();
        let of = |name: &str| section(board.rows.iter().find(|r| r.name == name).unwrap());
        assert_eq!(of("Skyfall"), SKILLS);
        assert_eq!(of("Runic Infusion"), SUPPORTS);
        assert!(board.rows.iter().all(|r| SECTIONS.contains(&section(r))));
    }

    #[test]
    fn the_list_names_each_reward_once_and_real_categories() {
        let mut names: Vec<_> = GROUPS.iter().flat_map(|g| g.names).collect();
        let all = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all);
        assert!(ninja_kinds().iter().all(|k| market::tab(k).is_some()));
        // The page's 324 combinations, less those with no one price (24
        // random uniques, random currency, three low uncut gems), the two
        // poe.ninja has no category for, and 51 of gems.
        let rewards: usize = GROUPS.iter().map(|g| g.amounts.len() * g.names.len()).sum();
        assert_eq!(rewards, 243);
    }
}
