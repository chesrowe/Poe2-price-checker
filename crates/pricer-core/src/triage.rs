//! A rare's first look: "probably trash" or "worth a search", from its mod
//! tiers alone, before any trade request is sent.
//!
//! A rare sells for its sought-after mods: life, energy shield and the
//! defences of its base, resistances, spirit, movement speed on boots, skill
//! levels, and a weapon's damage and speed (this league's meta, 1.0: mostly
//! physical attacks, bows and daggers ahead, few crit builds). One such mod
//! in its top tier, or two in their top three, is worth a search; less than
//! that rarely sells. It is a guess, said as one: the search still decides.
//!
//! Tiers are the game's own (`Tier: 1` is the best), so it needs the
//! advanced copy the hotkey makes; without tiers there is no verdict.

use serde::Serialize;

use crate::category;
use crate::item::{ModKind, ParsedItem, Rarity};
use crate::matching::{self, MatchedStat};

/// What the first look says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Call {
    /// Probably sells: search it.
    Search,
    /// Probably doesn't sell: vendor or salvage it.
    Trash,
}

/// The verdict and what it rests on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Triage {
    pub call: Call,
    /// Why, in a line: the mods that make it, or what is missing.
    pub why: String,
}

impl Triage {
    /// The verdict's headline.
    pub fn text(&self) -> &'static str {
        match self.call {
            Call::Search => "Worth a search",
            Call::Trash => "Probably trash",
        }
    }
}

/// A mod in one of its top tiers counts as good up to this tier.
pub const GOOD_TIER: u32 = 3;
/// Good mods it takes, none of them in its top tier, to be worth a search.
const GOOD_NEEDED: usize = 2;
/// Boots this slow rarely sell, whatever else they have.
const BOOTS_SPEED: f64 = 25.0;
/// Explicit resistances adding up to this much count as one good mod (a
/// "resist" piece: three middling resistances sell together).
const RESIST_TOTAL: f64 = 80.0;

/// The sought-after stats (templates from `stats.ndjson`), each with the
/// short name the verdict uses.
const SOUGHT: &[(&str, &str)] = &[
    ("# to maximum Life", "life"),
    ("#% increased maximum Life", "% life"),
    ("# to maximum Energy Shield", "energy shield"),
    ("#% increased maximum Energy Shield", "% energy shield"),
    ("#% increased Energy Shield", "% energy shield"),
    ("#% increased Armour", "% armour"),
    ("#% increased Evasion Rating", "% evasion"),
    ("#% increased Armour and Evasion", "% armour and evasion"),
    ("#% increased Armour and Energy Shield", "% armour and ES"),
    ("#% increased Evasion and Energy Shield", "% evasion and ES"),
    (
        "#% increased Armour, Evasion and Energy Shield",
        "% defences",
    ),
    ("# to Armour", "armour"),
    ("# to Evasion Rating", "evasion"),
    ("#% to Fire Resistance", "fire res"),
    ("#% to Cold Resistance", "cold res"),
    ("#% to Lightning Resistance", "lightning res"),
    ("#% to Chaos Resistance", "chaos res"),
    ("#% to all Elemental Resistances", "all res"),
    ("# to Spirit", "spirit"),
    ("#% increased Movement Speed", "movement speed"),
    ("#% increased Rarity of Items found", "rarity"),
    ("# to all Attributes", "all attributes"),
    // Weapons: attacks.
    ("#% increased Physical Damage", "% physical"),
    ("Adds # to # Physical Damage", "flat physical"),
    ("Adds # to # Fire Damage", "flat fire"),
    ("Adds # to # Cold Damage", "flat cold"),
    ("Adds # to # Lightning Damage", "flat lightning"),
    ("#% increased Attack Speed", "attack speed"),
    (
        "#% increased Elemental Damage with Attacks",
        "elemental attack damage",
    ),
    ("#% increased Critical Hit Chance", "crit chance"),
    ("#% increased Critical Damage Bonus", "crit damage"),
    // Weapons: spells.
    ("#% increased Spell Damage", "spell damage"),
    ("#% increased Cast Speed", "cast speed"),
    ("#% increased Fire Damage", "% fire"),
    ("#% increased Cold Damage", "% cold"),
    ("#% increased Lightning Damage", "% lightning"),
    ("#% increased Chaos Damage", "% chaos"),
    ("Gain #% of Damage as Extra Fire Damage", "extra fire"),
    ("Gain #% of Damage as Extra Cold Damage", "extra cold"),
    (
        "Gain #% of Damage as Extra Lightning Damage",
        "extra lightning",
    ),
    ("#% increased Critical Hit Chance for Spells", "spell crit"),
    ("Minions deal #% increased Damage", "minion damage"),
];

/// Skill levels: every `# to Level of all ... Skills` stat is sought after.
const LEVELS: &str = "# to Level of all ";
/// This many levels is worth a search however it rolled.
const LEVELS_JACKPOT: f64 = 3.0;
/// Boots' movement speed from which they are worth a search on it alone.
const SPEED_JACKPOT: f64 = 30.0;

/// How much of each resistance stat counts toward `RESIST_TOTAL`.
const RESISTS: &[(&str, f64)] = &[
    ("#% to Fire Resistance", 1.0),
    ("#% to Cold Resistance", 1.0),
    ("#% to Lightning Resistance", 1.0),
    ("#% to Chaos Resistance", 1.0),
    ("#% to Fire and Cold Resistances", 2.0),
    ("#% to Fire and Lightning Resistances", 2.0),
    ("#% to Cold and Lightning Resistances", 2.0),
    ("#% to Fire and Chaos Resistances", 2.0),
    ("#% to Cold and Chaos Resistances", 2.0),
    ("#% to Lightning and Chaos Resistances", 2.0),
    ("#% to all Elemental Resistances", 3.0),
];

/// The short name of a sought-after stat.
fn sought(reference: &str) -> Option<String> {
    if let Some(rest) = reference.strip_prefix(LEVELS) {
        let what = rest
            .strip_suffix("Skill Gems")
            .or_else(|| rest.strip_suffix("Skills"))
            .unwrap_or(rest)
            .replace("# ", "");
        let what = what.trim().to_lowercase();
        return Some(if what.is_empty() {
            "+levels of all skills".to_owned()
        } else {
            format!("+levels of {what} skills")
        });
    }
    SOUGHT
        .iter()
        .find(|(r, _)| *r == reference)
        .map(|(_, name)| (*name).to_owned())
}

/// Whether the first look applies: an identified rare piece of gear.
pub fn applies(item: &ParsedItem) -> bool {
    item.rarity == Rarity::Rare
        && !item.flags.unidentified
        && category::trade_category(item).is_some_and(|c| {
            c.starts_with("weapon.") || c.starts_with("armour.") || c.starts_with("accessory.")
        })
}

/// The first look at a rare, or `None` when it doesn't apply or the copy
/// has no tiers to go by.
pub fn triage(item: &ParsedItem) -> Option<Triage> {
    if !applies(item) {
        return None;
    }
    // Explicit-type mods a seller rolled (crafted, fractured and desecrated
    // ones count too); implicits come with the base.
    let rolled = |k: ModKind| {
        matches!(
            k,
            ModKind::Explicit | ModKind::Fractured | ModKind::Desecrated | ModKind::Crafted
        )
    };
    let tiered = item
        .mods
        .iter()
        .filter(|m| rolled(m.kind))
        .any(|m| m.tier.is_some());
    if !tiered {
        return None;
    }
    let matched = matching::match_item(item);
    let stats: Vec<&MatchedStat> = matched.stats.iter().filter(|s| rolled(s.kind)).collect();

    // One entry per mod: its best sought-after line.
    let mut good: Vec<(u32, String, usize)> = Vec::new();
    let mut jackpot: Option<String> = None;
    for s in &stats {
        let Some(name) = sought(&s.reference) else {
            continue;
        };
        let value = s.value.unwrap_or(0.0);
        if s.reference.starts_with(LEVELS) && value >= LEVELS_JACKPOT {
            jackpot.get_or_insert(format!("+{value} {}", name.trim_start_matches('+')));
        }
        if s.reference == "#% increased Movement Speed" && value >= SPEED_JACKPOT {
            jackpot.get_or_insert(format!("{value}% movement speed"));
        }
        let Some(tier) = s.tier.filter(|t| *t <= GOOD_TIER) else {
            continue;
        };
        if good.iter().any(|(_, _, i)| *i == s.mod_index) {
            continue;
        }
        good.push((tier, name, s.mod_index));
    }
    good.sort_by_key(|(t, _, _)| *t);
    let resists: f64 = stats
        .iter()
        .filter_map(|s| {
            let (_, times) = RESISTS.iter().find(|(r, _)| *r == s.reference)?;
            Some(s.value.unwrap_or(0.0) * times)
        })
        .sum();
    // Resistances already counted as good mods count again only as a total.
    let resisted = resists >= RESIST_TOTAL;

    let named: Vec<String> = good.iter().map(|(t, n, _)| format!("T{t} {n}")).collect();
    let mut reasons = named.clone();
    if resisted {
        reasons.push(format!("{resists:.0}% total resistances"));
    }
    let count = good.len() + usize::from(resisted);
    let top = good.iter().any(|(t, _, _)| *t == 1);

    let boots = category::trade_category(item) == Some("armour.boots");
    let speed = stats
        .iter()
        .filter(|s| s.reference == "#% increased Movement Speed")
        .filter_map(|s| s.value)
        .fold(0.0, f64::max);
    if let Some(j) = jackpot {
        let mut why = vec![j];
        why.extend(reasons.into_iter().take(3));
        return Some(Triage {
            call: Call::Search,
            why: why.join(", "),
        });
    }
    if boots && speed < BOOTS_SPEED && count < 3 {
        return Some(Triage {
            call: Call::Trash,
            why: if speed > 0.0 {
                format!("boots with {speed}% movement speed rarely sell")
            } else {
                "boots without movement speed rarely sell".to_owned()
            },
        });
    }
    if top || count >= GOOD_NEEDED {
        return Some(Triage {
            call: Call::Search,
            why: reasons.into_iter().take(4).collect::<Vec<_>>().join(", "),
        });
    }
    Some(Triage {
        call: Call::Trash,
        why: match reasons.first() {
            Some(one) => format!("only {one} is sought after"),
            None => format!("no sought-after mod in its top {GOOD_TIER} tiers"),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> ParsedItem {
        let path = format!("{}/../../fixtures/items/{name}", env!("CARGO_MANIFEST_DIR"));
        crate::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn rare(class: &str, base: &str, mods: &str) -> ParsedItem {
        let text = format!(
            "Item Class: {class}\nRarity: Rare\nDoom Grasp\n{base}\n--------\nItem Level: 82\n--------\n{mods}"
        );
        crate::parse(&text).unwrap()
    }

    #[test]
    fn every_sought_template_is_a_stat_ee2_knows() {
        let index = crate::stats::index();
        for (reference, _) in SOUGHT {
            assert!(
                index.has_reference(reference),
                "{reference:?} isn't in stats.ndjson"
            );
        }
        for (reference, _) in RESISTS {
            assert!(
                index.has_reference(reference),
                "{reference:?} isn't in stats.ndjson"
            );
        }
    }

    #[test]
    fn fixtures_get_the_verdicts_their_mods_earn() {
        let cases = [
            // Flat elemental at T4, T5 and T8, accuracy, light radius.
            ("ee2_rare_item.txt", Some(Call::Trash)),
            // T1 % armour and a T1 hybrid.
            ("ee2_armour_high_value_rare_item.txt", Some(Call::Search)),
            // T3 life, middling resistances.
            ("rare_cultist_gauntlets.txt", Some(Call::Trash)),
            ("rare_ruby_ring.txt", Some(Call::Trash)),
            ("ee2_unique_item.txt", None),
            ("ee2_magic_item.txt", None),
            ("ee2_unidentified_base.txt", None),
        ];
        for (name, call) in cases {
            let t = triage(&fixture(name));
            assert_eq!(t.as_ref().map(|t| t.call), call, "{name}: {t:?}");
        }
    }

    #[test]
    fn two_good_mods_are_worth_a_search_and_one_is_not() {
        let one = rare(
            "Rings",
            "Ruby Ring",
            "{ Prefix Modifier \"Hale\" (Tier: 2) — Life }\n+95(90-99) to maximum Life\n\
             { Suffix Modifier \"of the Brute\" (Tier: 6) — Attribute }\n+15(13-16) to Strength\n",
        );
        let t = triage(&one).unwrap();
        assert_eq!(t.call, Call::Trash);
        assert_eq!(t.why, "only T2 life is sought after");

        let two = rare(
            "Rings",
            "Ruby Ring",
            "{ Prefix Modifier \"Hale\" (Tier: 2) — Life }\n+95(90-99) to maximum Life\n\
             { Suffix Modifier \"of the Kiln\" (Tier: 3) — Elemental, Fire, Resistance }\n+36(36-40)% to Fire Resistance\n",
        );
        let t = triage(&two).unwrap();
        assert_eq!(t.call, Call::Search);
        assert_eq!(t.why, "T2 life, T3 fire res");
    }

    #[test]
    fn one_top_tier_mod_is_worth_a_search() {
        let item = rare(
            "Helmets",
            "Kamasan Tiara",
            "{ Prefix Modifier \"Vivid\" (Tier: 1) — Life }\n+180(170-189) to maximum Life\n",
        );
        let t = triage(&item).unwrap();
        assert_eq!(t.call, Call::Search);
        assert_eq!(t.why, "T1 life");
    }

    #[test]
    fn resistances_that_add_up_count_as_a_good_mod() {
        let item = rare(
            "Rings",
            "Iron Ring",
            "{ Prefix Modifier \"Hale\" (Tier: 3) — Life }\n+80(70-89) to maximum Life\n\
             { Suffix Modifier \"of the Seal\" (Tier: 5) — Elemental, Cold, Resistance }\n+30(26-30)% to Cold Resistance\n\
             { Suffix Modifier \"of the Squall\" (Tier: 5) — Elemental, Lightning, Resistance }\n+29(26-30)% to Lightning Resistance\n\
             { Suffix Modifier \"of the Furnace\" (Tier: 5) — Elemental, Fire, Resistance }\n+28(26-30)% to Fire Resistance\n",
        );
        let t = triage(&item).unwrap();
        assert_eq!(t.call, Call::Search, "{t:?}");
        assert_eq!(t.why, "T3 life, 87% total resistances");
    }

    #[test]
    fn boots_need_movement_speed() {
        let slow = rare(
            "Boots",
            "Leather Boots",
            "{ Prefix Modifier \"Vivid\" (Tier: 1) — Life }\n+120(110-129) to maximum Life\n\
             { Suffix Modifier \"of the Kiln\" (Tier: 3) — Elemental, Fire, Resistance }\n+36(36-40)% to Fire Resistance\n",
        );
        let t = triage(&slow).unwrap();
        assert_eq!(t.call, Call::Trash);
        assert_eq!(t.why, "boots without movement speed rarely sell");

        let fast = rare(
            "Boots",
            "Leather Boots",
            "{ Prefix Modifier \"Hellion's\" (Tier: 2) — Speed }\n30(30-34)% increased Movement Speed\n",
        );
        let t = triage(&fast).unwrap();
        assert_eq!(t.call, Call::Search);
        assert_eq!(t.why, "30% movement speed, T2 movement speed");
    }

    #[test]
    fn three_skill_levels_are_worth_a_search_at_any_tier() {
        let item = rare(
            "Amulets",
            "Gold Amulet",
            "{ Suffix Modifier \"of the Archer\" (Tier: 4) — Attack }\n+3 to Level of all Projectile Skills\n",
        );
        let t = triage(&item).unwrap();
        assert_eq!(t.call, Call::Search);
        assert!(
            t.why.starts_with("+3 levels of projectile skills"),
            "{}",
            t.why
        );
    }

    #[test]
    fn an_advanced_copy_is_needed() {
        let item = rare("Rings", "Ruby Ring", "+95 to maximum Life\n");
        assert_eq!(triage(&item), None);
    }
}
