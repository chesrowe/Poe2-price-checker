//! A checked item, made into the simulator's [`CraftItem`]: its base, item
//! level, rarity, and each prefix and suffix matched to the game's mod by
//! the name and tier the advanced copy shows, with its rolls worked out.

use super::coe::CoeData;
use super::desc::{Descriptions, Value};
use super::forge::Mark;
use super::orbs::{CraftItem, Rarity, Sockets};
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
    // Desecrated mods too (only a reveal gives them), so one revealed is
    // matched.
    for (id, _) in coe.mods_of(&base.id) {
        if matches!(coe.kind_of(id), super::coe::ModKind::Desecrated { .. })
            && let Some(m) = data.mod_by_id(id)
        {
            pool.push(Entry {
                m,
                weight: 0,
                tags: &[],
            });
        }
    }
    // And the Bloodforged ones (only a Bloodmark becomes one).
    for id in data.blood.pool(&base.id, None) {
        if let Some(m) = data.mod_by_id(id) {
            pool.push(Entry {
                m,
                weight: 0,
                tags: &[],
            });
        }
    }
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
    // The corruption enchantments the base can have, to match the copy's.
    let enchant_pool: Vec<Entry> = coe
        .mods_of(&base.id)
        .iter()
        .filter(|(id, _)| coe.kind_of(id) == super::coe::ModKind::Corruption)
        .filter_map(|(id, _)| data.mod_by_id(id))
        .map(|m| Entry {
            m,
            weight: 0,
            tags: &[],
        })
        .collect();
    let mut enchants = Vec::new();
    let mut mods = Vec::new();
    for m in &item.mods {
        if m.kind == ModKind::Enchant {
            enchants.push(match_enchant(m, &enchant_pool, descriptions));
            continue;
        }
        let Some(affix) = m.affix else { continue };
        if matches!(m.kind, ModKind::Implicit | ModKind::Rune | ModKind::Enchant) {
            continue;
        }
        let affix = match affix {
            item::Affix::Prefix => Affix::Prefix,
            item::Affix::Suffix => Affix::Suffix,
        };
        mods.push(match_marked(m, affix, &pool, descriptions));
    }
    mods.sort_by_key(|m| m.affix == Affix::Suffix);
    Ok((
        CraftItem {
            base: base.name.clone(),
            item_level: item.item_level.unwrap_or(1),
            rarity,
            mods,
            corrupted: item.flags.corrupted,
            unique: None,
            destroyed: false,
            enchants,
            added_sockets: 0,
            sockets: sockets_of(item),
            unique_lines: Vec::new(),
        },
        base,
    ))
}

/// The copy's rune sockets and what's in them, as worked out from its
/// rune lines (`socketables::identify`); lines no known socketable adds
/// are kept as they are. The class's limit and category are the
/// session's to set.
pub(crate) fn sockets_of(item: &ParsedItem) -> Sockets {
    let Some(found) = crate::socketables::identify(item) else {
        return Sockets {
            known: true,
            ..Sockets::default()
        };
    };
    let filled: Vec<Option<String>> = found
        .filled
        .iter()
        .flat_map(|(name, n)| std::iter::repeat_n(Some(name.clone()), *n as usize))
        .collect();
    Sockets {
        known: true,
        own: found.sockets.max(filled.len() as u32),
        max: 0,
        category: crate::socketables::category_of(item),
        filled,
        other_lines: found.unexplained,
    }
}

/// The base's corruption enchantment that shows the copy's enchant lines
/// (kept as they are when none does).
fn match_enchant(m: &ParsedMod, pool: &[Entry], d: &Descriptions) -> ItemMod {
    let lines: Vec<String> = m.lines.iter().map(|l| l.text.clone()).collect();
    let found = pool
        .iter()
        .find_map(|e| rolls_of(e.m, &lines, d).map(|v| (e.m, v)));
    ItemMod {
        id: found.as_ref().map(|(c, _)| c.id.clone()),
        affix: Affix::Prefix,
        name: String::new(),
        families: found
            .as_ref()
            .map(|(c, _)| c.families.clone())
            .unwrap_or_default(),
        lines,
        values: found.map(|(_, v)| v).unwrap_or_default(),
        fractured: false,
        crafted: false,
        desecrated: false,
        veil: None,
        forge: None,
    }
}

/// [`match_mod`], or the mark the copy's lines name ([`Mark::from_line`]).
/// An Upgrading Forgemark's line is taken off the modifier it is on.
fn match_marked(m: &ParsedMod, affix: Affix, pool: &[Entry], d: &Descriptions) -> ItemMod {
    let Some((at, mark)) = m
        .lines
        .iter()
        .enumerate()
        .find_map(|(i, l)| Some((i, Mark::from_line(&l.text)?)))
    else {
        return match_mod(m, affix, pool, d);
    };
    if mark != Mark::Upgrade || m.lines.len() == 1 {
        return super::session::marked(affix, mark);
    }
    let mut kept = m.clone();
    kept.lines.remove(at);
    ItemMod {
        forge: Some(mark),
        ..match_mod(&kept, affix, pool, d)
    }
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
        desecrated: m.kind == ModKind::Desecrated,
        veil: None,
        forge: None,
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
        if m.stats.iter().zip(&direct).all(|(s, &v)| s.holds(v)) && shows(&direct) {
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

/// The game's copy text for the item as crafted, made from the checked
/// item's copy (`copied`, the advanced copy): its class, properties,
/// requirements, implicits, runes and the rest are kept; the rarity and
/// name are the crafted item's, and its prefixes and suffixes take the
/// place of the copy's. Path of Building reads this as it reads a copy.
pub fn copy_text(copied: &str, item: &CraftItem) -> String {
    const RULE: &str = "--------";
    let copied = copied.replace("\r\n", "\n");
    let mut sections: Vec<Vec<&str>> = vec![Vec::new()];
    for line in copied.lines() {
        if line.trim() == RULE {
            sections.push(Vec::new());
        } else if let Some(last) = sections.last_mut() {
            last.push(line);
        }
    }
    let header = sections.remove(0);
    let explicit = |s: &[&str]| {
        s.iter().any(|l| {
            l.starts_with('{') && (l.contains("Prefix Modifier") || l.contains("Suffix Modifier"))
        })
    };
    let fractured_flag = |s: &[&str]| s.len() == 1 && s[0].trim() == "Fractured Item";
    let corrupted_flag = |s: &[&str]| s.len() == 1 && s[0].trim() == "Corrupted";
    let enchant = |s: &[&str]| {
        s.iter().any(|l| {
            l.ends_with("(enchant)")
                || l.starts_with("{ Corruption Enhancement")
                || l.starts_with("{ Enhancement")
        })
    };
    let before_mods = |s: &[&str]| {
        s.iter().any(|l| {
            l.ends_with("(implicit)")
                || l.starts_with("{ Implicit Modifier")
                || l.ends_with("(rune)")
                || l.starts_with("Item Level:")
                || l.starts_with("Grants Skill:")
        })
    };
    // Where the mods go: the copy's first mod section, else after the
    // last section that comes before mods in a copy. The enchantments go
    // where the copy's were, else after the item level.
    let mut at = None;
    let mut after = None;
    let mut enchants_at = None;
    let mut level_at = None;
    let mut kept: Vec<Vec<&str>> = Vec::new();
    for s in sections.into_iter().filter(|s| !s.is_empty()) {
        if explicit(&s) || s.iter().any(|l| l.starts_with("{ Unique Modifier")) {
            at.get_or_insert(kept.len());
        } else if enchant(&s) {
            enchants_at.get_or_insert(kept.len());
            after = Some(kept.len());
        } else if !fractured_flag(&s) && !corrupted_flag(&s) {
            if s.iter().any(|l| l.starts_with("Item Level:")) {
                level_at = Some(kept.len() + 1);
            }
            if before_mods(&s) {
                after = Some(kept.len() + 1);
            }
            kept.push(s);
        }
    }

    let mut head: Vec<String> = header
        .iter()
        .filter(|l| l.starts_with("Item Class:"))
        .map(|l| (*l).to_owned())
        .collect();
    head.push(format!(
        "Rarity: {}",
        match item.rarity {
            Rarity::Normal => "Normal",
            Rarity::Magic => "Magic",
            Rarity::Rare => "Rare",
            Rarity::Unique => "Unique",
        }
    ));
    if let Some(name) = item
        .unique
        .as_deref()
        .filter(|_| item.rarity == Rarity::Unique)
    {
        head.push(name.to_owned());
    }
    if item.rarity == Rarity::Rare {
        // A rare's own name, kept from a rare copy (its last line is the base).
        let was_rare = header.iter().any(|l| l.trim() == "Rarity: Rare");
        let named = header
            .iter()
            .filter(|l| !l.starts_with("Item Class:") && !l.starts_with("Rarity:"))
            .copied()
            .collect::<Vec<_>>();
        let name = match (was_rare, named.as_slice()) {
            (true, [name, _base]) => (*name).to_owned(),
            _ => "Crafted Item".to_owned(),
        };
        head.push(name);
    }
    head.push(item.base.clone());

    let mut kept: Vec<Vec<String>> = kept
        .into_iter()
        .map(|s| s.into_iter().map(str::to_owned).collect())
        .collect();
    // A section put in at `place`: the places noted after it move down.
    fn insert(
        kept: &mut Vec<Vec<String>>,
        place: usize,
        lines: Vec<String>,
        marks: [&mut Option<usize>; 4],
    ) {
        kept.insert(place, lines);
        for m in marks {
            *m = m.map(|a| a + usize::from(a >= place));
        }
    }
    // Its sockets: its own, and a Vaal Orb's.
    let copied = kept
        .iter()
        .flatten()
        .find_map(|l| l.strip_prefix("Sockets:"))
        .map_or(0, |s| s.split_whitespace().filter(|t| *t == "S").count());
    let count = if item.sockets.known {
        item.socket_count() as usize
    } else {
        copied + item.added_sockets as usize
    };
    let sockets = format!("Sockets: {}", vec!["S"; count].join(" "));
    match kept
        .iter_mut()
        .flatten()
        .find(|l| l.starts_with("Sockets:"))
    {
        Some(line) if count > 0 => *line = sockets,
        Some(_) => {}
        None if count > 0 => {
            let place = level_at.map_or(0, |l| l - 1);
            insert(
                &mut kept,
                place,
                vec![sockets],
                [&mut at, &mut after, &mut enchants_at, &mut level_at],
            );
        }
        None => {}
    }
    // What its socketables add, where the copy had its rune lines (else
    // after the item level); emptied when nothing is socketed.
    let runes: Vec<String> = if item.sockets.known {
        item.rune_lines()
            .into_iter()
            .map(|l| format!("{l} (rune)"))
            .collect()
    } else {
        Vec::new()
    };
    // In the copy's order where it had the same stat.
    let shape = |l: &str| -> String {
        l.chars()
            .filter(|c| !c.is_ascii_digit() && !matches!(c, '.' | '+' | '-'))
            .collect()
    };
    let mut runes = runes;
    match kept
        .iter()
        .position(|s| s.iter().any(|l| l.ends_with("(rune)")))
    {
        Some(r) if item.sockets.known => {
            let order: Vec<String> = kept[r].iter().map(|l| shape(l)).collect();
            runes.sort_by_key(|l| {
                order
                    .iter()
                    .position(|o| *o == shape(l))
                    .unwrap_or(usize::MAX)
            });
            kept[r] = runes;
        }
        Some(_) => {}
        None if !runes.is_empty() => {
            let place = level_at.unwrap_or(kept.len()).min(kept.len());
            insert(
                &mut kept,
                place,
                runes,
                [&mut at, &mut after, &mut enchants_at, &mut level_at],
            );
        }
        None => {}
    }
    let at = at.or(after).unwrap_or(kept.len());
    // The enchantments, as the copy shows them.
    if !item.enchants.is_empty() {
        let mut lines = vec!["{ Corruption Enhancement }".to_owned()];
        for e in &item.enchants {
            lines.extend(e.lines.iter().map(|l| format!("{l} (enchant)")));
        }
        let place = enchants_at.or(level_at).unwrap_or(0).min(kept.len());
        kept.insert(place, lines);
        let at = if at >= place { at + 1 } else { at };
        return finish(head, kept, at, item);
    }
    finish(head, kept, at, item)
}

/// The copy's text from its parts: the header, the kept sections with the
/// mods at `at`, and the flags at the end.
fn finish(head: Vec<String>, kept: Vec<Vec<String>>, at: usize, item: &CraftItem) -> String {
    const RULE: &str = "--------";
    let mut mods = Vec::new();
    if item.rarity == Rarity::Unique && !item.unique_lines.is_empty() {
        mods.push("{ Unique Modifier }".to_owned());
        mods.extend(item.unique_lines.iter().map(super::uniques::Rolled::text));
    }
    // An Unrevealed modifier or a mark has nothing for Path of Building to
    // count (a mark on a kept modifier has: `id` is there).
    for m in item
        .mods
        .iter()
        .filter(|m| m.veil.is_none() && (m.forge.is_none() || m.id.is_some()))
    {
        let side = match m.affix {
            Affix::Prefix => "Prefix",
            Affix::Suffix => "Suffix",
        };
        let fractured = if m.fractured {
            "Fractured "
        } else if m.desecrated {
            "Desecrated "
        } else {
            ""
        };
        mods.push(if m.name.is_empty() {
            format!("{{ {fractured}{side} Modifier }}")
        } else {
            format!("{{ {fractured}{side} Modifier \"{}\" }}", m.name)
        });
        mods.extend(m.lines.iter().cloned());
    }

    let mut out: Vec<String> = vec![head.join("\n")];
    for (i, s) in kept.iter().enumerate() {
        if i == at && !mods.is_empty() {
            out.push(mods.join("\n"));
        }
        // A section emptied (rune lines, nothing socketed now) goes.
        if !s.is_empty() {
            out.push(s.join("\n"));
        }
    }
    if at >= kept.len() && !mods.is_empty() {
        out.push(mods.join("\n"));
    }
    if item.corrupted {
        out.push("Corrupted".to_owned());
    }
    if item.mods.iter().any(|m| m.fractured) {
        out.push("Fractured Item".to_owned());
    }
    let mut text = out.join(&format!("\n{RULE}\n"));
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    fn item_mod(affix: Affix, name: &str, lines: &[&str]) -> ItemMod {
        ItemMod {
            id: Some(format!("{name}1")),
            affix,
            name: name.into(),
            families: Vec::new(),
            lines: lines.iter().map(|l| (*l).to_owned()).collect(),
            values: Vec::new(),
            fractured: false,
            crafted: false,
            desecrated: false,
            veil: None,
            forge: None,
        }
    }

    #[test]
    fn a_chanced_unique_is_copied_by_its_name() {
        let copied = include_str!("../../../../fixtures/items/craft_magic_iron_ring.txt");
        let item = CraftItem {
            base: "Iron Ring".into(),
            item_level: 80,
            rarity: Rarity::Unique,
            mods: Vec::new(),
            corrupted: false,
            unique: Some("Blackheart".into()),
            destroyed: false,
            enchants: Vec::new(),
            added_sockets: 0,
            sockets: Default::default(),
            unique_lines: Vec::new(),
        };
        let text = copy_text(copied, &item);
        assert!(
            text.starts_with("Item Class: Rings\nRarity: Unique\nBlackheart\nIron Ring\n"),
            "{text}"
        );
        let parsed = parse(&text).expect("parses");
        assert_eq!(parsed.rarity, crate::item::Rarity::Unique);
        assert_eq!(parsed.name, "Blackheart");
        assert_eq!(parsed.base_type.as_deref(), Some("Iron Ring"));
    }

    #[test]
    fn a_magic_ring_made_rare_is_copied_with_its_new_mods() {
        let copied = include_str!("../../../../fixtures/items/craft_magic_iron_ring.txt");
        let item = CraftItem {
            base: "Iron Ring".into(),
            item_level: 80,
            rarity: Rarity::Rare,
            mods: vec![
                item_mod(Affix::Prefix, "Hale", &["+80 to maximum Life"]),
                item_mod(Affix::Suffix, "of the Brute", &["+6 to Strength"]),
                item_mod(Affix::Suffix, "of the Seal", &["+30% to Cold Resistance"]),
            ],
            corrupted: false,
            unique: None,
            destroyed: false,
            enchants: Vec::new(),
            added_sockets: 0,
            sockets: Default::default(),
            unique_lines: Vec::new(),
        };
        let text = copy_text(copied, &item);
        assert_eq!(
            text,
            "Item Class: Rings\nRarity: Rare\nCrafted Item\nIron Ring\n--------\n\
             Requires: Level 8\n--------\nItem Level: 80\n--------\n\
             { Implicit Modifier — Attack, Physical }\n\
             Adds 1 to 4 Physical Damage to Attacks (implicit)\n--------\n\
             { Prefix Modifier \"Hale\" }\n+80 to maximum Life\n\
             { Suffix Modifier \"of the Brute\" }\n+6 to Strength\n\
             { Suffix Modifier \"of the Seal\" }\n+30% to Cold Resistance\n"
        );
        // And our own parser reads it back as that item.
        let parsed = parse(&text).expect("parses");
        assert_eq!(parsed.rarity, crate::item::Rarity::Rare);
        assert_eq!(parsed.base_type.as_deref(), Some("Iron Ring"));
        assert_eq!(parsed.item_level, Some(80));
        let lines: Vec<&str> = parsed
            .mods
            .iter()
            .filter(|m| m.affix.is_some())
            .flat_map(|m| m.lines.iter().map(|l| l.text.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                "+80 to maximum Life",
                "+6 to Strength",
                "+30% to Cold Resistance"
            ]
        );
    }

    #[test]
    fn sockets_and_rune_lines_are_written_from_what_is_socketed() {
        let copied = include_str!("../../../../fixtures/items/ee2_bow_three_augments.txt");
        let parsed = parse(copied).unwrap();
        let mut item = CraftItem {
            base: "Obliterator Bow".into(),
            item_level: 80,
            rarity: Rarity::Rare,
            mods: Vec::new(),
            corrupted: true,
            unique: None,
            destroyed: false,
            enchants: Vec::new(),
            added_sockets: 0,
            sockets: sockets_of(&parsed),
            unique_lines: Vec::new(),
        };
        assert_eq!(item.socket_count(), 3);
        let same = copy_text(copied, &item);
        assert!(
            same.contains(
                "Sockets: S S S\n--------\nItem Level: 80\n--------\n\
                 38% increased Physical Damage (rune)\n"
            ),
            "{same}"
        );
        assert!(same.contains("Bow Attacks fire an additional Arrow (rune)"));
        // A Perfect Iron Rune over the Greater: 40%, one line.
        let greater = (0..3)
            .find(|&i| item.in_socket(i) == Some("Greater Iron Rune"))
            .unwrap();
        item.socket(greater, "Perfect Iron Rune");
        item.added_sockets = 1;
        let text = copy_text(copied, &item);
        assert!(text.contains("Sockets: S S S S\n"), "{text}");
        assert!(
            text.contains("40% increased Physical Damage (rune)"),
            "{text}"
        );
        assert!(!text.contains("38% increased"));
        // Nothing socketed: the rune section goes, the sockets stay.
        item.sockets.filled.clear();
        let bare = copy_text(copied, &item);
        assert!(!bare.contains("(rune)"), "{bare}");
        assert!(
            bare.contains("Item Level: 80\n--------\n{ Implicit Modifier }"),
            "{bare}"
        );
        let checked = parse(&bare).unwrap();
        assert_eq!(checked.properties.rune_sockets, Some(4));
    }

    #[test]
    fn a_socket_added_to_an_item_without_any_gets_a_line_and_its_rune() {
        let copied = include_str!("../../../../fixtures/items/rare_ruby_ring.txt");
        let parsed = parse(copied).unwrap();
        let mut item = CraftItem {
            base: parsed.base_type.clone().unwrap(),
            item_level: 80,
            rarity: Rarity::Rare,
            mods: Vec::new(),
            corrupted: false,
            unique: None,
            destroyed: false,
            enchants: Vec::new(),
            added_sockets: 0,
            sockets: sockets_of(&parsed),
            unique_lines: Vec::new(),
        };
        // As if it were a helmet: one socket, a Soul Core of Tacati.
        item.sockets.own = 1;
        item.sockets.category = Some("Helmet".into());
        item.socket(0, "Soul Core of Tacati");
        let text = copy_text(copied, &item);
        let back = parse(&text).unwrap();
        assert_eq!(back.properties.rune_sockets, Some(1), "{text}");
        let runes: Vec<&str> = back
            .mods
            .iter()
            .filter(|m| m.kind == ModKind::Rune)
            .flat_map(|m| m.lines.iter().map(|l| l.text.as_str()))
            .collect();
        assert_eq!(runes, ["+13% to Chaos Resistance"], "{text}");
    }

    #[test]
    fn a_rare_keeps_its_name_runes_and_flags_and_moves_the_fractured_mark() {
        let copied = include_str!("../../../../fixtures/items/ee2_item_all_the_modifier_types.txt");
        let mut fractured = item_mod(
            Affix::Prefix,
            "Electrocuting",
            &["Adds 10 to 273 Lightning Damage"],
        );
        fractured.fractured = true;
        let item = CraftItem {
            base: "Gemini Crossbow".into(),
            item_level: 80,
            rarity: Rarity::Rare,
            mods: vec![
                fractured,
                item_mod(Affix::Suffix, "of Acclaim", &["18% increased Attack Speed"]),
            ],
            corrupted: true,
            unique: None,
            destroyed: false,
            // The copy's enchantment, as opening it reads it.
            enchants: vec![item_mod(
                Affix::Prefix,
                "",
                &["45% increased Elemental Damage with Attacks"],
            )],
            added_sockets: 0,
            sockets: Default::default(),
            unique_lines: Vec::new(),
        };
        let text = copy_text(copied, &item);
        assert!(
            text.starts_with("Item Class: Crossbows\nRarity: Rare\nStorm Core\nGemini Crossbow\n")
        );
        assert!(text.contains(
            "Item Level: 80\n--------\n{ Corruption Enhancement }\n\
             45% increased Elemental Damage with Attacks (enchant)\n--------\n\
             18% increased Physical Damage (rune)"
        ));
        for kept in [
            "Quality: +20% (augmented)",
            "Requires: Level 78, 89 Str, 89 Dex",
            "45% increased Elemental Damage with Attacks (enchant)",
            "18% increased Physical Damage (rune)",
            "Loads an additional bolt",
            "Grants Skill: Level 18 Cackling Companions",
        ] {
            assert!(text.contains(kept), "{kept} kept");
        }
        assert!(!text.contains("Razor-sharp"), "the old mods are gone");
        assert!(!text.contains("of Siphoning"));
        assert!(text.ends_with(
            "{ Fractured Prefix Modifier \"Electrocuting\" }\nAdds 10 to 273 Lightning Damage\n\
             { Suffix Modifier \"of Acclaim\" }\n18% increased Attack Speed\n--------\n\
             Corrupted\n--------\nFractured Item\n"
        ));
        let parsed = parse(&text).expect("parses");
        assert!(parsed.flags.corrupted);
        assert!(parsed.flags.fractured);

        // With no fractured mod left, the item isn't marked fractured.
        let mut plain = item.clone();
        plain.mods[0].fractured = false;
        assert!(!copy_text(copied, &plain).contains("Fractured Item"));

        // A Vaal Orb's socket and second enchantment; a desecrated mod, and
        // an Unrevealed one (not shown).
        let mut vaal = item.clone();
        vaal.added_sockets = 1;
        vaal.enchants.push(item_mod(
            Affix::Prefix,
            "",
            &["+1% to Maximum Fire Resistance"],
        ));
        vaal.mods[1].desecrated = true;
        vaal.mods.push(ItemMod {
            veil: Some(crate::craft::abyss::Veil::default()),
            ..item_mod(Affix::Suffix, "", &["Unrevealed suffix modifier"])
        });
        let text = copy_text(copied, &vaal);
        assert!(text.contains("Sockets: S S S\n"));
        assert!(text.contains("(enchant)\n+1% to Maximum Fire Resistance (enchant)\n"));
        assert!(text.contains("{ Desecrated Suffix Modifier \"of Acclaim\" }"));
        assert!(!text.contains("Unrevealed"));
        let parsed = parse(&text).expect("parses");
        assert_eq!(
            parsed
                .mods
                .iter()
                .filter(|m| m.kind == ModKind::Enchant)
                .count(),
            1,
            "one enchantment section, two lines"
        );
    }

    #[test]
    fn a_normal_item_gets_its_first_mods_after_the_implicits() {
        let copied = include_str!("../../../../fixtures/items/craft_magic_iron_ring.txt");
        let normal = CraftItem {
            base: "Iron Ring".into(),
            item_level: 80,
            rarity: Rarity::Normal,
            mods: Vec::new(),
            corrupted: false,
            unique: None,
            destroyed: false,
            enchants: Vec::new(),
            added_sockets: 0,
            sockets: Default::default(),
            unique_lines: Vec::new(),
        };
        let text = copy_text(copied, &normal);
        assert!(text.starts_with("Item Class: Rings\nRarity: Normal\nIron Ring\n"));
        assert!(text.ends_with("Adds 1 to 4 Physical Damage to Attacks (implicit)\n"));
        let magic = CraftItem {
            rarity: Rarity::Magic,
            mods: vec![item_mod(Affix::Prefix, "Hale", &["+80 to maximum Life"])],
            ..normal
        };
        let text = copy_text(copied, &magic);
        assert!(text.ends_with(
            "(implicit)\n--------\n{ Prefix Modifier \"Hale\" }\n+80 to maximum Life\n"
        ));
        assert_eq!(
            parse(&text).expect("parses").rarity,
            crate::item::Rarity::Magic
        );
    }
}
