//! The simulator's item as a checked item, so the price check can price it
//! as it is crafted: the copy it came from, with its prefixes and suffixes
//! swapped for the simulator's, its rarity the simulator's, and the
//! properties its local mods change (a weapon's damage and attack speed, an
//! armour piece's defences) worked out again.
//!
//! The properties are worked out the way the game adds them up: a base
//! value, plus the flat mods, times one plus the item's increases (quality
//! among them, added in). The base is taken back out of what the copy
//! shows, so it is close but not exact where the copy rounded.

use super::Affix;
use super::orbs::{CraftItem, Rarity};
use super::pool::ItemMod;
use crate::item::{
    self, DamageRange, Element, ElementalDamage, ModKind, ModLine, ParsedItem, ParsedMod,
};
use crate::numbers;

/// `found` as the simulator has made it. `tier` gives a mod's tier by the
/// game's id (the copy's `Tier: N`), for the mods the simulator added.
/// Unchanged mods are the copy's own, so an item no orb touched is `found`
/// as it was.
pub fn as_checked(
    found: &ParsedItem,
    crafted: &CraftItem,
    tier: impl Fn(&str) -> Option<u32>,
) -> ParsedItem {
    let mut out = found.clone();
    out.copied = String::new();
    out.rarity = match crafted.rarity {
        Rarity::Normal => item::Rarity::Normal,
        Rarity::Magic => item::Rarity::Magic,
        Rarity::Rare => item::Rarity::Rare,
        Rarity::Unique => item::Rarity::Unique,
    };
    if let Some(name) = crafted
        .unique
        .as_ref()
        .filter(|_| crafted.rarity == Rarity::Unique)
    {
        // An Orb of Chance's unique: priced by its name.
        out.name = name.clone();
    } else if out.rarity != found.rarity {
        // A magic item's name wraps its base in affixes; a rare's is made
        // up. Neither is searched for: the base is.
        out.name = crafted.base.clone();
    }
    out.base_type = Some(crafted.base.clone());
    // The mods the simulator doesn't hold (implicits, runes) stay, in
    // their places; the rest (prefixes, suffixes, enchantments) are the
    // simulator's.
    let simulated = |m: &ParsedMod| {
        m.kind == ModKind::Enchant
            || (m.affix.is_some() && !matches!(m.kind, ModKind::Implicit | ModKind::Rune))
    };
    let mut mods: Vec<ParsedMod> = found
        .mods
        .iter()
        .filter(|m| !simulated(m))
        .cloned()
        .collect();
    let mut unused: Vec<&ParsedMod> = found.mods.iter().filter(|m| simulated(m)).collect();
    for e in &crafted.enchants {
        let same = unused
            .iter()
            .position(|p| p.kind == ModKind::Enchant && same_lines(p, e));
        mods.push(match same {
            Some(at) => unused.remove(at).clone(),
            None => ParsedMod {
                kind: ModKind::Enchant,
                affix: None,
                from_corruption: true,
                ..new_mod(e, &tier)
            },
        });
    }
    // An Unrevealed mod shows nothing to price, and nor does a mark (but an
    // Upgrading Forgemark's keeps its modifier).
    for m in crafted
        .mods
        .iter()
        .filter(|m| m.veil.is_none() && (m.forge.is_none() || m.id.is_some()))
    {
        let same = unused.iter().position(|p| is_same(p, m));
        mods.push(match same {
            Some(at) => unused.remove(at).clone(),
            None => new_mod(m, &tier),
        });
    }
    socketed(&mut mods, &mut out, crafted);
    out.mods = mods;
    out.flags.fractured = out.mods.iter().any(|m| m.kind == ModKind::Fractured);
    out.flags.corrupted = crafted.corrupted;
    restate_properties(&mut out, found);
    out
}

/// The rune lines and sockets the simulator's socketables make: the
/// copy's own lines kept when they say the same (in any order).
fn socketed(mods: &mut Vec<ParsedMod>, out: &mut ParsedItem, crafted: &CraftItem) {
    if !crafted.sockets.known {
        // A Vaal Orb's socket on the copy's.
        if crafted.added_sockets > 0 {
            let count = out.properties.rune_sockets.unwrap_or(0) + crafted.added_sockets;
            out.properties.rune_sockets = Some(count);
            out.properties.sockets = Some(vec!["S"; count as usize].join(" "));
        }
        return;
    }
    let count = crafted.socket_count();
    out.properties.rune_sockets = (count > 0).then_some(count);
    out.properties.sockets = (count > 0).then(|| vec!["S"; count as usize].join(" "));
    let mut wanted = crafted.rune_lines();
    let mut had: Vec<String> = mods
        .iter()
        .filter(|m| m.kind == ModKind::Rune)
        .flat_map(|m| m.lines.iter().map(|l| l.text.clone()))
        .collect();
    wanted.sort();
    had.sort();
    if wanted == had {
        return;
    }
    // In the copy's place for them: before the item's other mods.
    let at = mods
        .iter()
        .position(|m| m.kind == ModKind::Rune)
        .unwrap_or(0);
    mods.retain(|m| m.kind != ModKind::Rune);
    let lines = crafted.rune_lines();
    if lines.is_empty() {
        return;
    }
    mods.insert(
        at.min(mods.len()),
        ParsedMod {
            kind: ModKind::Rune,
            affix: None,
            name: None,
            tier: None,
            rank: None,
            tags: Vec::new(),
            unique: false,
            from_corruption: false,
            lines: lines
                .iter()
                .map(|l| {
                    let (text, rolls) = numbers::take_rolls(l);
                    ModLine {
                        text,
                        rolls,
                        unscalable: false,
                        augmented: false,
                    }
                })
                .collect(),
        },
    );
}

/// The copy's mod is the simulator's, unchanged: same affix, name, lines.
fn is_same(p: &ParsedMod, m: &ItemMod) -> bool {
    let affix = match m.affix {
        Affix::Prefix => item::Affix::Prefix,
        Affix::Suffix => item::Affix::Suffix,
    };
    p.affix == Some(affix)
        && p.name.as_deref().unwrap_or("") == m.name
        && (p.kind == ModKind::Fractured) == m.fractured
        && same_lines(p, m)
}

fn same_lines(p: &ParsedMod, m: &ItemMod) -> bool {
    p.lines.len() == m.lines.len() && p.lines.iter().zip(&m.lines).all(|(l, t)| l.text == *t)
}

fn new_mod(m: &ItemMod, tier: &impl Fn(&str) -> Option<u32>) -> ParsedMod {
    let kind = if m.fractured {
        ModKind::Fractured
    } else if m.desecrated {
        ModKind::Desecrated
    } else if m.crafted {
        ModKind::Crafted
    } else {
        ModKind::Explicit
    };
    ParsedMod {
        kind,
        affix: Some(match m.affix {
            Affix::Prefix => item::Affix::Prefix,
            Affix::Suffix => item::Affix::Suffix,
        }),
        name: (!m.name.is_empty()).then(|| m.name.clone()),
        tier: m.id.as_deref().and_then(tier),
        rank: None,
        tags: Vec::new(),
        unique: false,
        from_corruption: false,
        lines: m
            .lines
            .iter()
            .map(|l| {
                let (text, rolls) = numbers::take_rolls(l);
                ModLine {
                    text,
                    rolls,
                    unscalable: false,
                    augmented: false,
                }
            })
            .collect(),
    }
}

/// What an item's local mods add up to.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Locals {
    phys: (f64, f64),
    phys_inc: f64,
    /// Fire, cold, lightning.
    ele: [(f64, f64); 3],
    speed_inc: f64,
    /// Armour, evasion, energy shield: flat, then increased.
    flat: [f64; 3],
    inc: [f64; 3],
}

const ELEMENTS: [Element; 3] = [Element::Fire, Element::Cold, Element::Lightning];

/// A mod line with each number as `#` and a leading `+` dropped, and its
/// numbers: `+12 to Armour` is `# to Armour`, [12].
fn template(text: &str) -> (String, Vec<f64>) {
    let found = numbers::numbers(text);
    let mut t = String::with_capacity(text.len());
    let mut at = 0;
    for n in &found {
        t.push_str(&text[at..n.start]);
        t.push('#');
        at = n.end;
    }
    t.push_str(&text[at..]);
    let values = found.iter().map(|n| n.value.abs()).collect();
    (t, values)
}

fn locals(mods: &[ParsedMod]) -> Locals {
    let mut l = Locals::default();
    for line in mods.iter().flat_map(|m| &m.lines) {
        let (t, v) = template(&line.text);
        let (t, sign) = match t.strip_suffix("% reduced Attack Speed") {
            Some(rest) => (format!("{rest}% increased Attack Speed"), -1.0),
            None => (t, 1.0),
        };
        let first = v.first().copied().unwrap_or(0.0) * sign;
        match (t.as_str(), v.as_slice()) {
            ("Adds # to # Physical Damage", [a, b]) => {
                l.phys.0 += a;
                l.phys.1 += b;
            }
            ("Adds # to # Fire Damage", [a, b]) => add(&mut l.ele[0], *a, *b),
            ("Adds # to # Cold Damage", [a, b]) => add(&mut l.ele[1], *a, *b),
            ("Adds # to # Lightning Damage", [a, b]) => add(&mut l.ele[2], *a, *b),
            ("#% increased Physical Damage", _) => l.phys_inc += first,
            ("#% increased Attack Speed", _) => l.speed_inc += first,
            ("# to Armour", _) => l.flat[0] += first,
            ("# to Evasion Rating", _) => l.flat[1] += first,
            ("# to maximum Energy Shield", _) => l.flat[2] += first,
            ("#% increased Armour", _) => l.inc[0] += first,
            ("#% increased Evasion Rating", _) => l.inc[1] += first,
            ("#% increased Energy Shield", _) => l.inc[2] += first,
            ("#% increased Armour and Evasion", _) => {
                l.inc[0] += first;
                l.inc[1] += first;
            }
            ("#% increased Armour and Energy Shield", _) => {
                l.inc[0] += first;
                l.inc[2] += first;
            }
            ("#% increased Evasion and Energy Shield", _) => {
                l.inc[1] += first;
                l.inc[2] += first;
            }
            ("#% increased Armour, Evasion and Energy Shield", _) => {
                for i in &mut l.inc {
                    *i += first;
                }
            }
            _ => {}
        }
    }
    l
}

fn add(to: &mut (f64, f64), a: f64, b: f64) {
    to.0 += a;
    to.1 += b;
}

/// A value the copy showed as `(base + flat) * (1 + inc%) * (1 + quality%)`,
/// again with the new flat and increase.
///
/// Quality multiplies the local increases rather than adding to them: the
/// copied numbers only come out of a whole-number base that way (e.g.
/// `ee2_high_damage_rare_item.txt`'s 414-1,043 is exactly 29-115 plus
/// 54-94, x 3.87 x 1.29), and the trade site's own "at 20% quality" value
/// scales by `1.2 / (1 + q)` alone (`query::at_quality_20`, checked live).
/// Adding quality to the increases (as this did until the 2026-12-18 audit)
/// put a removed "% increased" mod's damage 5% too high.
fn again(shown: f64, flat: f64, inc: f64, new_flat: f64, new_inc: f64, quality: f64) -> f64 {
    let q = 1.0 + quality / 100.0;
    let base = shown / (1.0 + inc / 100.0) / q - flat;
    ((base + new_flat) * (1.0 + new_inc / 100.0) * q).max(0.0)
}

fn whole(v: f64) -> u32 {
    v.round().max(0.0) as u32
}

/// The properties `out`'s local mods change, worked out again from
/// `found`'s. Only a weapon's (it has attacks per second) damage and speed,
/// and only the defences an armour piece shows: elsewhere these lines are
/// global, and the properties stay.
fn restate_properties(out: &mut ParsedItem, found: &ParsedItem) {
    let old = locals(&found.mods);
    let new = locals(&out.mods);
    if old == new {
        return;
    }
    let quality = f64::from(found.quality.as_ref().map_or(0, |q| q.value));
    let p = &mut out.properties;
    if p.attacks_per_second.is_some() {
        let (inc, new_inc) = (old.phys_inc, new.phys_inc);
        let shown = p.physical_damage.unwrap_or(DamageRange { min: 0, max: 0 });
        let min = again(
            f64::from(shown.min),
            old.phys.0,
            inc,
            new.phys.0,
            new_inc,
            quality,
        );
        let max = again(
            f64::from(shown.max),
            old.phys.1,
            inc,
            new.phys.1,
            new_inc,
            quality,
        );
        p.physical_damage = (max > 0.0).then(|| DamageRange {
            min: whole(min),
            max: whole(max),
        });
        let mut ele = Vec::new();
        for (i, element) in ELEMENTS.into_iter().enumerate() {
            let shown = p
                .elemental_damage
                .iter()
                .find(|d| d.element == element)
                .map_or((0.0, 0.0), |d| (f64::from(d.min), f64::from(d.max)));
            let min = shown.0 - old.ele[i].0 + new.ele[i].0;
            let max = shown.1 - old.ele[i].1 + new.ele[i].1;
            if max >= 0.5 {
                ele.push(ElementalDamage {
                    element,
                    min: whole(min),
                    max: whole(max),
                });
            }
        }
        p.elemental_damage = ele;
        if let Some(aps) = &mut p.attacks_per_second {
            let base = *aps / (1.0 + old.speed_inc / 100.0);
            *aps = (base * (1.0 + new.speed_inc / 100.0) * 100.0).round() / 100.0;
        }
    }
    let defences = [&mut p.armour, &mut p.evasion, &mut p.energy_shield];
    for (i, shown) in defences.into_iter().enumerate() {
        if let Some(v) = shown {
            let (inc, new_inc) = (old.inc[i], new.inc[i]);
            *v = whole(again(
                f64::from(*v),
                old.flat[i],
                inc,
                new.flat[i],
                new_inc,
                quality,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    fn fixture(name: &str) -> ParsedItem {
        let path = format!("{}/../../fixtures/items/{name}", env!("CARGO_MANIFEST_DIR"));
        parse(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    /// The item as `from_parsed` would hold it, without the game's data:
    /// each prefix and suffix, its lines as the copy shows them.
    fn held(found: &ParsedItem) -> CraftItem {
        let mods = found
            .mods
            .iter()
            .filter(|m| {
                m.affix.is_some()
                    && !matches!(m.kind, ModKind::Implicit | ModKind::Rune | ModKind::Enchant)
            })
            .map(|m| ItemMod {
                id: None,
                affix: match m.affix {
                    Some(item::Affix::Prefix) => Affix::Prefix,
                    _ => Affix::Suffix,
                },
                name: m.name.clone().unwrap_or_default(),
                families: Vec::new(),
                lines: m.lines.iter().map(|l| l.text.clone()).collect(),
                values: Vec::new(),
                fractured: m.kind == ModKind::Fractured,
                crafted: m.kind == ModKind::Crafted,
                desecrated: false,
                veil: None,
                forge: None,
            })
            .collect();
        CraftItem {
            base: found.base_type.clone().unwrap(),
            item_level: found.item_level.unwrap(),
            rarity: match found.rarity {
                item::Rarity::Normal => Rarity::Normal,
                item::Rarity::Magic => Rarity::Magic,
                _ => Rarity::Rare,
            },
            mods,
            corrupted: false,
            unique: None,
            destroyed: false,
            enchants: Vec::new(),
            added_sockets: 0,
            sockets: super::super::item::sockets_of(found),
            unique_lines: Vec::new(),
        }
    }

    fn added(affix: Affix, name: &str, id: &str, lines: &[&str]) -> ItemMod {
        ItemMod {
            id: Some(id.into()),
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
    fn an_untouched_item_is_the_copy() {
        for name in [
            "ee2_high_damage_rare_item.txt",
            "rare_es_chest_low_quality.txt",
            "ee2_fractured_item.txt",
            "rare_ruby_ring.txt",
            "craft_magic_iron_ring.txt",
            "ee2_magic_item.txt",
        ] {
            let found = fixture(name);
            let mut want = found.clone();
            want.copied = String::new();
            assert_eq!(as_checked(&found, &held(&found), |_| None), want, "{name}");
        }
    }

    #[test]
    fn an_added_mod_is_searched_with_its_tier() {
        let found = fixture("rare_es_chest_low_quality.txt");
        let mut c = held(&found);
        c.mods.push(added(
            Affix::Suffix,
            "of the Kaleidoscope",
            "AllResist3",
            &["+12% to all Elemental Resistances"],
        ));
        let out = as_checked(&found, &c, |id| (id == "AllResist3").then_some(4));
        let last = out.mods.last().unwrap();
        assert_eq!(last.kind, ModKind::Explicit);
        assert_eq!(last.affix, Some(item::Affix::Suffix));
        assert_eq!(last.tier, Some(4));
        assert_eq!(last.lines[0].text, "+12% to all Elemental Resistances");
        assert_eq!(last.lines[0].rolls[0].value, 12.0);
        // No local defence changed: the ES stays.
        assert_eq!(out.properties.energy_shield, Some(310));
    }

    #[test]
    fn a_removed_defence_mod_lowers_the_shown_defence() {
        // 310 ES at 5% quality, 18% (rune) + 62% increased. Quality
        // multiplies the rest (audit 2026-12-18, finding 2: it was added
        // to the increases, giving 206): a base of 310 / 1.80 / 1.05 =
        // 164.0, a whole number as a base must be. Without the 62%:
        // 164 * 1.18 * 1.05 = 203.
        let found = fixture("rare_es_chest_low_quality.txt");
        let mut c = held(&found);
        c.mods.retain(|m| m.name != "Seraphim's");
        let out = as_checked(&found, &c, |_| None);
        assert_eq!(out.properties.energy_shield, Some(203));
        assert!(
            out.mods
                .iter()
                .all(|m| m.name.as_deref() != Some("Seraphim's"))
        );
        // The rune stays.
        assert!(out.mods.iter().any(|m| m.kind == ModKind::Rune));
    }

    #[test]
    fn a_weapons_damage_and_speed_follow_its_mods() {
        // 414-1,043 at 29% quality, 36% (rune) + 173% + 78% increased and
        // 54-94 added. Quality multiplies: (29-115 + 54-94) x 3.87 x 1.29
        // gives 414-1,043 exactly, a whole-number base (adding quality to
        // the increases needed 45.5-156.7). Without the 173%: x 2.14 x
        // 1.29, 229-577.
        let found = fixture("ee2_high_damage_rare_item.txt");
        let mut c = held(&found);
        c.mods.retain(|m| m.name != "Merciless");
        c.mods.push(added(
            Affix::Prefix,
            "Heated",
            "LocalFire1",
            &["Adds 10 to 20 Fire Damage"],
        ));
        c.mods.retain(|m| m.name != "of Infamy");
        let out = as_checked(&found, &c, |_| None);
        let p = &out.properties;
        assert_eq!(p.physical_damage, Some(DamageRange { min: 229, max: 577 }));
        assert_eq!(
            p.elemental_damage,
            vec![ElementalDamage {
                element: Element::Fire,
                min: 10,
                max: 20
            }]
        );
        // 2.07 with 25% increased: 1.66 without.
        assert_eq!(p.attacks_per_second, Some(1.66));
        // The fractured mod went, so the item isn't fractured now.
        assert!(!out.flags.fractured);
    }

    #[test]
    fn a_rune_swapped_changes_its_line_and_the_damage() {
        // Two Greater Iron Runes (36%): a Perfect one over one is 38%.
        let found = fixture("ee2_high_damage_rare_item.txt");
        let mut c = held(&found);
        assert_eq!(c.socket_count(), 2);
        c.socket(0, "Perfect Iron Rune");
        let out = as_checked(&found, &c, |_| None);
        let runes: Vec<&str> = out
            .mods
            .iter()
            .filter(|m| m.kind == ModKind::Rune)
            .flat_map(|m| m.lines.iter().map(|l| l.text.as_str()))
            .collect();
        assert_eq!(runes, ["38% increased Physical Damage"]);
        let (was, now) = (
            found.properties.physical_damage.unwrap(),
            out.properties.physical_damage.unwrap(),
        );
        assert!(now.max > was.max, "{was:?} -> {now:?}");
        // Another socket, empty: counted.
        c.added_sockets = 1;
        let out = as_checked(&found, &c, |_| None);
        assert_eq!(out.properties.rune_sockets, Some(3));
        // Nothing socketed: no rune lines, and less damage.
        c.sockets.filled.clear();
        let bare = as_checked(&found, &c, |_| None);
        assert!(bare.mods.iter().all(|m| m.kind != ModKind::Rune));
        assert!(bare.properties.physical_damage.unwrap().max < was.max);
    }

    #[test]
    fn a_new_rarity_names_the_base() {
        let found = fixture("ee2_magic_item.txt");
        let mut c = held(&found);
        c.rarity = Rarity::Rare;
        let out = as_checked(&found, &c, |_| None);
        assert_eq!(out.rarity, item::Rarity::Rare);
        assert_eq!(Some(out.name.as_str()), out.base_type.as_deref());
    }

    #[test]
    fn an_orb_of_chance_unique_is_priced_by_its_name() {
        let found = fixture("rare_ruby_ring.txt");
        let mut c = held(&found);
        c.rarity = Rarity::Unique;
        c.unique = Some("Blistering Bond".into());
        c.mods.clear();
        let out = as_checked(&found, &c, |_| None);
        assert_eq!(out.rarity, item::Rarity::Unique);
        assert_eq!(out.name, "Blistering Bond");
        assert_eq!(out.base_type.as_deref(), Some("Ruby Ring"));
        // Only the implicit is left (a unique's own mods aren't simulated).
        assert!(out.mods.iter().all(|m| m.kind == ModKind::Implicit));
        assert!(matches!(
            crate::route::route(&out),
            crate::route::Route::Unique { .. }
        ));
    }

    #[test]
    fn global_lines_leave_a_rings_properties() {
        let found = fixture("rare_ruby_ring.txt");
        let mut c = held(&found);
        c.mods.push(added(
            Affix::Prefix,
            "Sturdy",
            "Armour1",
            &["+40 to Armour"],
        ));
        let out = as_checked(&found, &c, |_| None);
        assert_eq!(out.properties, found.properties);
    }
}
