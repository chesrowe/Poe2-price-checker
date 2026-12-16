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
            unique: None,
            destroyed: false,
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
    let before_mods = |s: &[&str]| {
        s.iter().any(|l| {
            l.ends_with("(implicit)")
                || l.starts_with("{ Implicit Modifier")
                || l.ends_with("(rune)")
                || l.ends_with("(enchant)")
                || l.starts_with("Item Level:")
                || l.starts_with("Grants Skill:")
        })
    };
    // Where the mods go: the copy's first mod section, else after the
    // last section that comes before mods in a copy.
    let mut at = None;
    let mut after = None;
    let mut kept: Vec<Vec<&str>> = Vec::new();
    for s in sections.into_iter().filter(|s| !s.is_empty()) {
        if explicit(&s) {
            at.get_or_insert(kept.len());
        } else if !fractured_flag(&s) {
            if before_mods(&s) {
                after = Some(kept.len() + 1);
            }
            kept.push(s);
        }
    }
    let at = at.or(after).unwrap_or(kept.len());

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

    let mut mods = Vec::new();
    for m in &item.mods {
        let side = match m.affix {
            Affix::Prefix => "Prefix",
            Affix::Suffix => "Suffix",
        };
        let fractured = if m.fractured { "Fractured " } else { "" };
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
        out.push(s.join("\n"));
    }
    if at >= kept.len() && !mods.is_empty() {
        out.push(mods.join("\n"));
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
        };
        let text = copy_text(copied, &item);
        assert!(
            text.starts_with("Item Class: Crossbows\nRarity: Rare\nStorm Core\nGemini Crossbow\n")
        );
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
