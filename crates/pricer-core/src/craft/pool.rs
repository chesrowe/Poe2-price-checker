//! Which mods a base can roll, and which of them fit an item now.
//!
//! The game's client can't say which bases a mod rolls on: its spawn lists
//! keep their tags but lost their weights, and many read two ways (whether
//! bows get the one-handed or the two-handed flat fire, say). So the pool
//! is Craft of Exile's, by the game's mod ids, and each mod's tiers,
//! ranges and families are the game's.

use std::collections::{HashMap, HashSet};

use super::coe::{CoeData, ModKind};
use super::{Affix, BaseDef, CraftData, ModDef};

/// A mod a base can roll, and Craft of Exile's weight for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry<'a> {
    pub m: &'a ModDef,
    pub weight: u32,
    /// Its tags as the game shows them (Craft of Exile's), for the
    /// Homogenising omens.
    pub tags: &'a [String],
}

/// The base's pool: Craft of Exile's mods for it that the game's files
/// have as gear prefixes or suffixes. Also says how many of Craft of
/// Exile's mods the game's files don't have (none, when both agree).
pub fn pool_for<'a>(
    data: &'a CraftData,
    coe: &'a CoeData,
    base: &BaseDef,
) -> (Vec<Entry<'a>>, usize) {
    let mut missing = 0;
    let mut out = Vec::new();
    for (id, weight) in coe.mods_of(&base.id) {
        // Mods other mechanics add (desecration, Breach, corruption) are
        // in Craft of Exile's list for the base too; no orb rolls them.
        if coe.kind_of(id) != ModKind::Affix {
            continue;
        }
        match data.mod_by_id(id) {
            Some(m) => out.push(Entry {
                m,
                weight: *weight,
                tags: coe.tags_of(id),
            }),
            // Corruption, essence and other mods that aren't prefixes or
            // suffixes are in Craft of Exile's list too; only gear affixes
            // are read from the game.
            None => missing += 1,
        }
    }
    out.sort_by(|a, b| {
        (a.m.affix == Affix::Suffix, &a.m.families, a.m.level).cmp(&(
            b.m.affix == Affix::Suffix,
            &b.m.families,
            b.m.level,
        ))
    });
    (out, missing)
}

/// A mod on an item, as the simulator holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemMod {
    /// The game's mod, when the item's mod was recognised.
    pub id: Option<String>,
    pub affix: Affix,
    pub name: String,
    /// Its families (empty when not recognised).
    pub families: Vec<String>,
    /// The lines it shows, as the item showed them or as rolled here.
    pub lines: Vec<String>,
    /// The roll of each stat, when known.
    pub values: Vec<i64>,
    pub fractured: bool,
    /// Crafted (an essence's): an item holds one at most.
    pub crafted: bool,
    /// Desecrated: revealed at the Well of Souls (or Unrevealed yet).
    pub desecrated: bool,
    /// Unrevealed: what its reveal draws from (`id` is `None` then).
    pub veil: Option<super::abyss::Veil>,
    /// Marked for the Reforging Bench: what it becomes there. An Upgrading
    /// Forgemark keeps the modifier; any other took its place (`id` is
    /// `None` then).
    pub forge: Option<super::forge::Mark>,
}

/// Affix slots: magic items have one of each, rare items three (the
/// game's limits for gear; jewels and others aren't simulated).
pub fn slots(rare: bool) -> usize {
    if rare { 3 } else { 1 }
}

/// `entries` as a currency with a Minimum Modifier Level leaves them, by the
/// game's words for it: modifiers "are at least this level or higher,
/// except if a specific Modifier type would be excluded entirely from being
/// able to roll". Of a type with nothing that high (among `entries`, so
/// among what the item's level allows), its highest tier stays.
pub fn at_least<'a>(entries: Vec<Entry<'a>>, min_level: u32) -> Vec<Entry<'a>> {
    if min_level == 0 {
        return entries;
    }
    // The highest level of each type.
    let mut top: HashMap<Kind, u32> = HashMap::new();
    for e in &entries {
        let level = top.entry(kind(e.m)).or_default();
        *level = (*level).max(e.m.level);
    }
    entries
        .into_iter()
        .filter(|e| e.m.level >= min_level.min(top[&kind(e.m)]))
        .collect()
}

/// What makes two modifiers tiers of one type.
type Kind<'a> = (Affix, &'a [String], Vec<&'a str>);

/// A modifier's type: its side, families and stats, as [`super::orbs::tier`]
/// counts tiers.
pub fn kind(m: &ModDef) -> Kind<'_> {
    let stats = m.stats.iter().map(|s| s.id.as_str()).collect();
    (m.affix, &m.families, stats)
}

/// The entries of `pool` that could be added to an item with `mods`: at
/// most `item_level`, at least `min_level` (as [`at_least`] has it), with a
/// free slot of their affix, and of no family the item already has.
pub fn addable<'a>(
    pool: &[Entry<'a>],
    item_level: u32,
    min_level: u32,
    rare: bool,
    mods: &[ItemMod],
) -> Vec<Entry<'a>> {
    let taken: HashSet<&str> = mods
        .iter()
        .flat_map(|m| m.families.iter().map(String::as_str))
        .collect();
    let free = |a: Affix| mods.iter().filter(|m| m.affix == a).count() < slots(rare);
    let fit = pool
        .iter()
        .filter(|e| {
            let m = e.m;
            m.level <= item_level
                && free(m.affix)
                && !m.families.iter().any(|f| taken.contains(f.as_str()))
        })
        .copied()
        .collect();
    at_least(fit, min_level)
}

/// Each entry's chance of being the one added, from the weights, in
/// percent (all 0 when no entry has weight).
pub fn chances(entries: &[Entry]) -> Vec<f64> {
    let total: u64 = entries.iter().map(|e| u64::from(e.weight)).sum();
    entries
        .iter()
        .map(|e| {
            if total == 0 {
                0.0
            } else {
                100.0 * f64::from(e.weight) / total as f64
            }
        })
        .collect()
}

/// The entry a roll of `r` (0 up to the total weight, not included) lands
/// on: the weighted pick the game makes.
pub fn pick<'a>(entries: &[Entry<'a>], r: u64) -> Option<Entry<'a>> {
    let mut left = r;
    for e in entries {
        let w = u64::from(e.weight);
        if left < w {
            return Some(*e);
        }
        left -= w;
    }
    None
}

/// The total weight of `entries`, for [`pick`].
pub fn total_weight(entries: &[Entry]) -> u64 {
    entries.iter().map(|e| u64::from(e.weight)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::craft::StatRange;

    fn m(id: &str, affix: Affix, level: u32, family: &str) -> ModDef {
        ModDef {
            id: id.into(),
            name: id.into(),
            affix,
            level,
            families: vec![family.into()],
            stats: vec![StatRange {
                id: "x".into(),
                min: 1,
                max: 2,
            }],
            enchant: false,
        }
    }

    fn data() -> (CraftData, CoeData) {
        let data = CraftData {
            mods: vec![
                m("Life1", Affix::Prefix, 1, "Life"),
                m("Life8", Affix::Prefix, 80, "Life"),
                m("Mana5", Affix::Prefix, 40, "Mana"),
                m("Fire1", Affix::Suffix, 1, "FireRes"),
            ],
            bases: vec![BaseDef {
                id: "Metadata/Items/Rings/FourRing1".into(),
                name: "Iron Ring".into(),
                class: "Rings".into(),
                drop_level: 1,
            }],
            ..CraftData::default()
        };
        let mut coe = CoeData::default();
        coe.base_class
            .insert("Metadata/Items/Rings/FourRing1".into(), 33);
        coe.class_mods.insert(
            33,
            vec![
                ("Fire1".into(), 1000),
                ("Life1".into(), 1000),
                ("Life8".into(), 250),
                ("Mana5".into(), 750),
                ("CorruptionLife".into(), 1),
            ],
        );
        (data, coe)
    }

    fn ids(v: &[Entry]) -> Vec<String> {
        v.iter().map(|e| e.m.id.clone()).collect()
    }

    #[test]
    fn the_pool_is_craft_of_exiles_with_the_games_mods() {
        let (data, coe) = data();
        let (pool, missing) = pool_for(&data, &coe, &data.bases[0]);
        assert_eq!(ids(&pool), ["Life1", "Life8", "Mana5", "Fire1"]);
        assert_eq!(missing, 1, "the corruption mod isn't a gear affix");
        let unknown = BaseDef {
            id: "Metadata/Items/Other".into(),
            ..data.bases[0].clone()
        };
        assert!(pool_for(&data, &coe, &unknown).0.is_empty());
    }

    /// Craft of Exile's class lists hold mods only other mechanics add
    /// (Breach's otherworldly ones, desecrated ones): an orb never rolls them.
    #[test]
    fn only_the_bases_own_affixes_are_in_the_pool() {
        let (mut data, _) = data();
        data.mods
            .push(m("GenesisTreeRingSpellDamage", Affix::Prefix, 1, "Genesis"));
        let coe = crate::craft::coe::parse(
            r#"coedata={"items":{"entries":[
                {"id":1,"key":"Metadata/Items/Rings/FourRing1","class":33}]},
            "mods":{"entries":[
                {"id":1,"key":"Life1","group":1},
                {"id":2,"key":"GenesisTreeRingSpellDamage","group":2}]},
            "modgroups":{"entries":[
                {"id":1,"type":1,"influence":6,"tags":[]},
                {"id":2,"type":1,"influence":1010,"tags":[]}]},
            "classmods":{"33":{"1":1000,"2":1000}}};"#,
            "1.0.0.1",
        )
        .unwrap();
        let (pool, _) = pool_for(&data, &coe, &data.bases[0]);
        assert_eq!(ids(&pool), ["Life1"]);
    }

    #[test]
    fn addable_respects_levels_slots_and_families() {
        let (data, coe) = data();
        let (pool, _) = pool_for(&data, &coe, &data.bases[0]);
        assert_eq!(
            ids(&addable(&pool, 75, 0, true, &[])),
            ["Life1", "Mana5", "Fire1"]
        );
        // A Minimum Modifier Level leaves out life's low tier, but never a
        // whole type: mana and fire resistance have nothing that high, so
        // their highest tier can still roll (the game's own words).
        assert_eq!(
            ids(&addable(&pool, 82, 50, true, &[])),
            ["Life8", "Mana5", "Fire1"]
        );
        // On an item too low for the high tier, life's low one is its best.
        assert_eq!(
            ids(&addable(&pool, 75, 50, true, &[])),
            ["Life1", "Mana5", "Fire1"]
        );
        let has_life = ItemMod {
            id: Some("Life1".into()),
            affix: Affix::Prefix,
            name: "x".into(),
            families: vec!["Life".into()],
            lines: Vec::new(),
            values: Vec::new(),
            fractured: false,
            crafted: false,
            desecrated: false,
            veil: None,
            forge: None,
        };
        // Magic: the one prefix slot is taken.
        assert_eq!(
            ids(&addable(
                &pool,
                75,
                0,
                false,
                std::slice::from_ref(&has_life)
            )),
            ["Fire1"]
        );
        // Rare: life's family is taken, mana still fits.
        assert_eq!(
            ids(&addable(&pool, 75, 0, true, &[has_life])),
            ["Mana5", "Fire1"]
        );
    }

    #[test]
    fn chances_and_picks_follow_the_weights() {
        let (data, coe) = data();
        let (pool, _) = pool_for(&data, &coe, &data.bases[0]);
        let entries = addable(&pool, 75, 0, true, &[]);
        let rounded: Vec<f64> = chances(&entries)
            .iter()
            .map(|c| (c * 100.0).round() / 100.0)
            .collect();
        assert_eq!(rounded, [36.36, 27.27, 36.36]);
        assert_eq!(total_weight(&entries), 2750);
        assert_eq!(pick(&entries, 0).unwrap().m.id, "Life1");
        assert_eq!(pick(&entries, 999).unwrap().m.id, "Life1");
        assert_eq!(pick(&entries, 1000).unwrap().m.id, "Mana5");
        assert_eq!(pick(&entries, 2749).unwrap().m.id, "Fire1");
        assert_eq!(pick(&entries, 2750), None);
        assert!(chances(&[]).is_empty());
    }
}
