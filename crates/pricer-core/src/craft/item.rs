//! A checked item, made into the simulator's [`CraftItem`]: its base, item
//! level, rarity, and each prefix and suffix matched to the game's mod by
//! the name and tier the advanced copy shows, with its rolls worked out.

use super::coe::CoeData;
use super::desc::{Descriptions, Value};
use super::orbs::{CraftItem, Rarity};
use super::pool::{self, Entry, ItemMod};
use super::{Affix, BaseDef, CraftData, ModDef};
use crate::item::{self, ModKind, ParsedItem, ParsedMod};

/// Why an item can't be opened in the simulator.
pub fn refuses(item: &ParsedItem) -> Option<&'static str> {
    if !matches!(
        item.rarity,
        item::Rarity::Normal | item::Rarity::Magic | item::Rarity::Rare
    ) {
        return Some("Only Normal, Magic and Rare items can be crafted on");
    }
    if item.flags.unidentified {
        return Some("The item is unidentified");
    }
    if item.flags.mirrored || item.flags.unmodifiable || item.flags.sanctified {
        return Some("The item can't be modified");
    }
    if item.item_level.is_none() {
        return Some("The copy has no item level");
    }
    None
}

/// The item in the simulator, and its base. Mods that aren't the base's
/// prefixes or suffixes (essence and desecrated mods, say) are kept as they
/// are: they take a slot, and can be removed.
pub fn from_parsed<'a>(
    item: &ParsedItem,
    data: &'a CraftData,
    coe: &CoeData,
    descriptions: &Descriptions,
) -> Result<(CraftItem, &'a BaseDef), String> {
    if let Some(why) = refuses(item) {
        return Err(why.into());
    }
    let name = item.base_type.as_deref().unwrap_or(&item.name);
    let named: Vec<&BaseDef> = data.bases.iter().filter(|b| b.name == name).collect();
    if named.is_empty() {
        return Err(format!("{name} isn't a gear base the game's files have"));
    }
    let base = *named
        .iter()
        .find(|b| !coe.mods_of(&b.id).is_empty())
        .ok_or_else(|| format!("Craft of Exile has no mod pool for {name}"))?;
    let (mut pool, _) = pool::pool_for(data, coe, base);
    // Essence mods too (Perfect essences' are of their own), so a mod an
    // essence added is matched.
    for e in &coe.essences {
        for id in coe.essence_mods(e, &base.id) {
            if pool.iter().any(|p| p.m.id == *id) {
                continue;
            }
            if let Some(m) = data.mod_by_id(id) {
                pool.push(Entry {
                    m,
                    weight: 0,
                    tags: &[],
                });
            }
        }
    }
    let rarity = match item.rarity {
        item::Rarity::Normal => Rarity::Normal,
        item::Rarity::Magic => Rarity::Magic,
        _ => Rarity::Rare,
    };
    let mut mods = Vec::new();
    for m in &item.mods {
        let Some(affix) = m.affix else { continue };
        if matches!(m.kind, ModKind::Implicit | ModKind::Rune | ModKind::Enchant) {
            continue;
        }
        let affix = match affix {
            item::Affix::Prefix => Affix::Prefix,
            item::Affix::Suffix => Affix::Suffix,
        };
        mods.push(match_mod(m, affix, &pool, descriptions));
    }
    mods.sort_by_key(|m| m.affix == Affix::Suffix);
    Ok((
        CraftItem {
            base: base.name.clone(),
            item_level: item.item_level.unwrap_or(1),
            rarity,
            mods,
            corrupted: item.flags.corrupted,
        },
        base,
    ))
}

/// The game's mod for one of the item's: the pool's mods of that name and
/// affix, the tier the copy shows deciding between them, then the one its
/// rolls fit.
fn match_mod(m: &ParsedMod, affix: Affix, pool: &[Entry], d: &Descriptions) -> ItemMod {
    let fractured = m.kind == ModKind::Fractured;
    let lines: Vec<String> = m.lines.iter().map(|l| l.text.clone()).collect();
    let name = m.name.clone().unwrap_or_default();
    let unknown = ItemMod {
        id: None,
        affix,
        name: name.clone(),
        families: Vec::new(),
        lines: lines.clone(),
        values: Vec::new(),
        fractured,
        crafted: m.kind == ModKind::Crafted,
    };
    // Same name and affix; the tier the copy shows first. Only a mod that
    // shows exactly the item's lines counts: a name alone could be an
    // older patch's mod (other ranges, or other stats).
    let mut candidates: Vec<&ModDef> = pool
        .iter()
        .map(|e| e.m)
        .filter(|c| c.affix == affix && c.name == name)
        .collect();
    candidates.sort_by_key(|c| {
        m.tier
            .is_some_and(|t| super::orbs::tier(c, pool) != t as usize)
    });
    let found = candidates
        .iter()
        .find_map(|c| rolls_of(c, &lines, d).map(|v| (*c, v)));
    match found {
        Some((c, values)) => ItemMod {
            id: Some(c.id.clone()),
            families: c.families.clone(),
            values,
            ..unknown
        },
        None => unknown,
    }
}

/// The rolls that make `m` show exactly `lines`: tried as the copy's
/// numbers first, then (for a few hundred thousand combinations at most)
/// every roll in the ranges.
fn rolls_of(m: &ModDef, lines: &[String], d: &Descriptions) -> Option<Vec<i64>> {
    let mut sorted = lines.to_vec();
    sorted.sort();
    let shows = |values: &[i64]| {
        let stats: Vec<(&str, Value)> = m
            .stats
            .iter()
            .zip(values)
            .map(|(s, &v)| (s.id.as_str(), Value::fixed(v)))
            .collect();
        let (mut shown, problems) = d.lines(&stats);
        shown.sort();
        problems.is_empty() && shown == sorted
    };
    let numbers: Vec<i64> = lines
        .iter()
        .flat_map(|l| crate::numbers::numbers(l))
        .map(|n| n.value)
        .filter(|v| v.fract() == 0.0)
        .map(|v| v as i64)
        .collect();
    if numbers.len() >= m.stats.len() {
        let direct: Vec<i64> = numbers[..m.stats.len()].to_vec();
        if m.stats
            .iter()
            .zip(&direct)
            .all(|(s, &v)| (s.min..=s.max).contains(&v))
            && shows(&direct)
        {
            return Some(direct);
        }
    }
    let combinations = m.stats.iter().try_fold(1u64, |n, s| {
        n.checked_mul((s.max - s.min + 1).max(1) as u64)
    })?;
    if m.stats.is_empty() || combinations > 300_000 {
        return None;
    }
    let mut values: Vec<i64> = m.stats.iter().map(|s| s.min).collect();
    loop {
        if shows(&values) {
            return Some(values);
        }
        let mut i = 0;
        loop {
            if i == values.len() {
                return None;
            }
            if values[i] < m.stats[i].max {
                values[i] += 1;
                break;
            }
            values[i] = m.stats[i].min;
            i += 1;
        }
    }
}
