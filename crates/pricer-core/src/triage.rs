//! A rare's first look: "probably trash" or "worth a search", from its mods'
//! ratings alone, before any trade request is sent.
//!
//! Since 2026-12-19 (Ches asked that it use them) the verdict weighs the
//! same ratings the top-mods search picks by ([`crate::quick`]): each mod
//! worth 0 to 10, what buyers pay for it at its tier. The ones rated
//! [`quick::FLOOR`] or more, at most [`quick::LIMIT`] (what the search
//! would ask for), make the item's score. One mod rated [`STRONG`] or more,
//! or a score of [`SCORE`] or more, is worth a search; less rarely sells.
//! Before, a fixed list of sought-after stats counted as "good" in their
//! top 3 tiers (one T1, or two good, was a search); the ratings cover
//! every stat, and weigh a T2 movement speed above a T2 strength.
//!
//! Two rules stay from before, because a rating alone misses them: +3 or
//! more skill levels, or 30% movement speed, is worth a search at any tier
//! (a jackpot), and boots under 25% movement speed rarely sell, whatever
//! else they have. It is a guess, said as one: the search still decides.
//!
//! Tiers are the game's own (`Tier: 1` is the best), so it needs the
//! advanced copy the hotkey makes; without tiers there is no verdict.

use serde::Serialize;

use crate::category;
use crate::item::{ModKind, ParsedItem, Rarity};
use crate::matching;
use crate::quick;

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

/// One mod rated this or more is worth a search on its own: a T1 life
/// (6.5), a T2 attack speed (7.2), a T3 spirit (7.2), an extra projectile.
pub const STRONG: f64 = 6.5;
/// The score (the top-mods search's mods' ratings added up) worth a search:
/// a T2 life with a T3 resistance (5.85 + 4.4) makes it, a T3 life with a
/// T5 resistance (5.2, the other under the floor) doesn't. Set from the
/// fixtures and the earlier rule's cases (two good mods in their top 3
/// tiers).
pub const SCORE: f64 = 10.0;
/// Boots this slow rarely sell, whatever else they have.
const BOOTS_SPEED: f64 = 25.0;
/// Skill levels: every `# to Level of all ... Skills` stat is sought after.
const LEVELS: &str = "# to Level of all ";
/// This many levels is worth a search however it rolled.
const LEVELS_JACKPOT: f64 = 3.0;
/// Boots' movement speed from which they are worth a search on it alone.
const SPEED_JACKPOT: f64 = 30.0;

/// "+levels of projectile skills", for a skill-levels stat.
fn levels_name(reference: &str) -> Option<String> {
    let rest = reference.strip_prefix(LEVELS)?;
    let what = rest
        .strip_suffix("Skill Gems")
        .or_else(|| rest.strip_suffix("Skills"))
        .unwrap_or(rest)
        .replace("# ", "");
    let what = what.trim().to_lowercase();
    Some(if what.is_empty() {
        "+levels of all skills".to_owned()
    } else {
        format!("+levels of {what} skills")
    })
}

/// Whether the first look applies: an identified rare piece of gear.
pub fn applies(item: &ParsedItem) -> bool {
    item.rarity == Rarity::Rare
        && !item.flags.unidentified
        && category::trade_category(item).is_some_and(|c| {
            c.starts_with("weapon.") || c.starts_with("armour.") || c.starts_with("accessory.")
        })
}

/// "+95 to maximum Life (5.9)": a rated mod as the verdict names it.
fn named(r: &quick::Rated) -> String {
    format!("{} ({:.1})", r.name, r.worth)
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
    let stats: Vec<_> = matched.stats.iter().filter(|s| rolled(s.kind)).collect();

    // The mods the top-mods search would ask for, and their score.
    let picked: Vec<quick::Rated> = quick::rated(item)
        .into_iter()
        .filter(|r| r.worth >= quick::FLOOR)
        .take(quick::LIMIT)
        .collect();
    let score: f64 = picked.iter().map(|r| r.worth).sum();
    let best = picked.first().map_or(0.0, |r| r.worth);
    let reasons: Vec<String> = picked.iter().map(named).collect();

    let mut jackpot: Option<String> = None;
    for s in &stats {
        let value = s.value.unwrap_or(0.0);
        if let Some(name) = levels_name(&s.reference)
            && value >= LEVELS_JACKPOT
        {
            jackpot.get_or_insert(format!("+{value} {}", name.trim_start_matches('+')));
        }
        if s.reference == "#% increased Movement Speed" && value >= SPEED_JACKPOT {
            jackpot.get_or_insert(format!("{value}% movement speed"));
        }
    }
    if let Some(j) = jackpot {
        let mut why = vec![j];
        why.extend(reasons.into_iter().take(3));
        return Some(Triage {
            call: Call::Search,
            why: why.join(", "),
        });
    }

    let boots = category::trade_category(item) == Some("armour.boots");
    let speed = stats
        .iter()
        .filter(|s| s.reference == "#% increased Movement Speed")
        .filter_map(|s| s.value)
        .fold(0.0, f64::max);
    // A boot's other mods rarely make up for being slow (three strong ones
    // still might).
    if boots && speed < BOOTS_SPEED && picked.len() < 3 {
        return Some(Triage {
            call: Call::Trash,
            why: if speed > 0.0 {
                format!("boots with {speed}% movement speed rarely sell")
            } else {
                "boots without movement speed rarely sell".to_owned()
            },
        });
    }
    if best >= STRONG || score >= SCORE {
        return Some(Triage {
            call: Call::Search,
            why: reasons.join(", "),
        });
    }
    Some(Triage {
        call: Call::Trash,
        why: if reasons.is_empty() {
            format!("no mod rated {:.1} or more", quick::FLOOR)
        } else {
            format!(
                "rated {score:.1}, under the {SCORE:.0} a search needs: {}",
                reasons.join(", ")
            )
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

    /// Ches's example: its T1 life is rated 6.5 on its own, which is a
    /// search; the verdict names what the top-mods search will ask for.
    #[test]
    fn the_verdict_names_the_rated_mods_the_search_uses() {
        let t = triage(&fixture("rare_blood_mantle_cuirass.txt")).unwrap();
        assert_eq!(t.call, Call::Search);
        assert_eq!(t.why, "+241 total maximum Life (6.5), defence mods (3.5)");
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
        assert_eq!(
            t.why,
            "rated 6.4, under the 10 a search needs: +125 total maximum Life (6.4)"
        );

        let two = rare(
            "Rings",
            "Ruby Ring",
            "{ Prefix Modifier \"Hale\" (Tier: 2) — Life }\n+95(90-99) to maximum Life\n\
             { Suffix Modifier \"of the Kiln\" (Tier: 3) — Elemental, Fire, Resistance }\n+36(36-40)% to Fire Resistance\n",
        );
        let t = triage(&two).unwrap();
        assert_eq!(t.call, Call::Search);
        assert_eq!(
            t.why,
            "+95 total maximum Life (5.8), +36% total Elemental Resistance (4.4)"
        );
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
        assert_eq!(t.why, "+180 total maximum Life (6.5)");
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
        assert_eq!(
            t.why,
            "+87% total Elemental Resistance (5.3), +80 total maximum Life (5.2)"
        );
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
        assert_eq!(
            t.why,
            "30% movement speed, 30% increased Movement Speed (9.0)"
        );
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
