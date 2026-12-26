//! Path of Building builds: the gear a saved build wears, and how an item
//! being priced compares with it.
//!
//! PoB saves each build as XML (`Documents\Path of Building (PoE2)\Builds`,
//! written after a character import or an edit). Each `<Item>` holds the
//! item as PoB's text: `Rarity:`, the name and base, `Key: value` lines,
//! `Implicits: N`, then the mod lines, each with marks in braces
//! (`{enchant}{rune}`, `{desecrated}`, `{range:0.5}`, `{tags:...}`). An
//! `<ItemSet>` puts item ids in slots (`Gloves`, `Ring 1`); `<Items
//! activeItemSet>` says which set is worn. `<PlayerStat>` holds what PoB
//! computed for the character: life, resistances and their overcap, the
//! attributes and their requirements.
//!
//! The comparison runs both items' mods through the same matching as a
//! search ([`crate::matching`]) and adds them up per stat
//! ([`crate::pseudo::COMPARED`]).

use std::collections::BTreeMap;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use serde::{Deserialize, Serialize};

use crate::category;
use crate::item::{ModKind, ModLine, ParsedItem, ParsedMod};
use crate::matching::{MatchedStat, match_item, match_mods};
use crate::numbers::take_rolls;
use crate::pseudo::COMPARED;

/// A build as PoB saved it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Build {
    pub level: Option<u32>,
    pub class: Option<String>,
    pub ascendancy: Option<String>,
    /// PoB's computed stats (`Life`, `FireResistOverCap`, `ReqStr`...).
    pub stats: BTreeMap<String, f64>,
    pub items: BTreeMap<u32, PobItem>,
    pub sets: Vec<ItemSet>,
    /// The set worn (`<Items activeItemSet>`).
    pub active_set: u32,
    /// The character it was last imported from, as PoB names it: the
    /// SHA-1 of its name in hex (`<Import lastCharacterHash>`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub character_hash: Option<String>,
}

/// An item set: which item is in which slot.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ItemSet {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Slot name and item id (0: empty), in the file's order.
    pub slots: Vec<(String, u32)>,
}

/// An item as PoB saved it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PobItem {
    /// `RARE`, `UNIQUE`, `MAGIC`, `NORMAL`...
    pub rarity: String,
    pub name: String,
    pub base: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_level: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub armour: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evasion: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy_shield: Option<u32>,
    pub mods: Vec<ParsedMod>,
    pub corrupted: bool,
}

impl PobItem {
    /// `Grim Grasp, Cultist Gauntlets`; a name holding its base
    /// (`Sapphire Ring of the Penguin`) alone.
    pub fn title(&self) -> String {
        if self.name.is_empty() {
            self.base.clone()
        } else if self.name.contains(&self.base) {
            self.name.clone()
        } else {
            format!("{}, {}", self.name, self.base)
        }
    }

    /// Every mod line, as text.
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.mods
            .iter()
            .flat_map(|m| m.lines.iter().map(|l| l.text.as_str()))
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PobError {
    #[error("not a Path of Building build: {0}")]
    Xml(String),
    #[error("not a Path of Building build (no <PathOfBuilding2> with a <Build>)")]
    NotABuild,
}

/// The attributes of an element, unescaped.
fn attributes(e: &BytesStart<'_>) -> BTreeMap<String, String> {
    e.attributes()
        .flatten()
        .filter_map(|a| {
            let key = String::from_utf8_lossy(a.key.as_ref()).into_owned();
            let value = a
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()?;
            Some((key, value.into_owned()))
        })
        .collect()
}

/// Reads a build file's text.
pub fn read(xml: &str) -> Result<Build, PobError> {
    let mut reader = Reader::from_str(xml);
    let mut build = Build::default();
    let mut root = false;
    // PoB's own Settings.xml has the same root: a build has a <Build>.
    let mut has_build = false;
    // The item whose text is being read: its id and the text so far.
    let mut item: Option<(u32, Option<String>, String)> = None;
    let mut set: Option<ItemSet> = None;
    loop {
        let event = reader
            .read_event()
            .map_err(|e| PobError::Xml(e.to_string()))?;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(event, Event::Empty(_));
                let a = attributes(e);
                let num = |k: &str| a.get(k).and_then(|v| v.parse::<u32>().ok());
                match e.name().as_ref() {
                    b"PathOfBuilding2" | b"PathOfBuilding" => root = true,
                    b"Build" if root => {
                        has_build = true;
                        build.level = num("level");
                        build.class = a.get("className").cloned();
                        build.ascendancy =
                            a.get("ascendClassName").filter(|c| *c != "None").cloned();
                    }
                    b"PlayerStat" => {
                        if let (Some(stat), Some(value)) = (
                            a.get("stat"),
                            a.get("value").and_then(|v| v.parse::<f64>().ok()),
                        ) {
                            build.stats.insert(stat.clone(), value);
                        }
                    }
                    b"Items" => build.active_set = num("activeItemSet").unwrap_or(1),
                    b"Import" if root => {
                        build.character_hash = a
                            .get("lastCharacterHash")
                            .filter(|h| !h.is_empty())
                            .map(|h| h.to_ascii_lowercase());
                    }
                    b"Item" => {
                        let id = num("id").unwrap_or(0);
                        item = Some((id, a.get("variant").cloned(), String::new()));
                    }
                    b"ItemSet" => {
                        set = Some(ItemSet {
                            id: num("id").unwrap_or(0),
                            title: a.get("title").cloned(),
                            slots: Vec::new(),
                        });
                    }
                    b"Slot" => {
                        if let (Some(s), Some(name)) = (set.as_mut(), a.get("name")) {
                            s.slots.push((name.clone(), num("itemId").unwrap_or(0)));
                        }
                    }
                    _ => {}
                }
                // An empty <ItemSet/> or <Item/> has no end tag.
                if empty {
                    match e.name().as_ref() {
                        b"ItemSet" => build.sets.extend(set.take()),
                        b"Item" => item = None,
                        _ => {}
                    }
                }
            }
            Event::Text(t) => {
                if let Some((_, _, text)) = item.as_mut() {
                    text.push_str(&t.decode().unwrap_or_default());
                }
            }
            Event::GeneralRef(r) => {
                if let Some((_, _, text)) = item.as_mut() {
                    if let Ok(Some(c)) = r.resolve_char_ref() {
                        text.push(c);
                    } else {
                        let name = r.decode().unwrap_or_default();
                        text.push_str(match name.as_ref() {
                            "amp" => "&",
                            "lt" => "<",
                            "gt" => ">",
                            "apos" => "'",
                            "quot" => "\"",
                            _ => "",
                        });
                    }
                }
            }
            Event::End(e) => match e.name().as_ref() {
                b"Item" => {
                    if let Some((id, variant, text)) = item.take()
                        && let Some(parsed) = parse_item(&text, variant.as_deref())
                    {
                        build.items.insert(id, parsed);
                    }
                }
                b"ItemSet" => build.sets.extend(set.take()),
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    if !root || !has_build {
        return Err(PobError::NotABuild);
    }
    Ok(build)
}

/// `Key: value` lines PoB writes before the mods.
const HEADER_KEYS: &[&str] = &[
    "Unique ID",
    "Item Level",
    "Quality",
    "Sockets",
    "Rune",
    "LevelReq",
    "Armour",
    "Evasion",
    "Energy Shield",
    "Runic Ward",
    "Ward",
    "Spirit",
    "Base Type Id",
    "Charm Slots",
    "League",
    "Crafted",
    "Prefix",
    "Suffix",
    "Catalyst",
    "CatalystQuality",
    "Talisman Tier",
    "Radius",
    "Limited to",
    "Has Alt Variant",
    "Has Alt Variant Two",
    "Has Alt Variant Three",
    "Has Alt Variant Four",
    "Has Alt Variant Five",
    "Selected Variant",
    "Selected Alt Variant",
    "Selected Alt Variant Two",
    "Selected Alt Variant Three",
    "Selected Alt Variant Four",
    "Selected Alt Variant Five",
    "Selected Variant Group",
    "Selected Version",
    "Version",
    "Unreleased",
    "Requires",
    "Item Class",
    "Variant",
];

/// One of PoB's item texts. `variant`: the `<Item variant>` PoB wrote
/// (else its text's own `Selected Variant`).
///
/// A unique's lines marked `{variant:..}` are kept when they name any
/// variant PoB has picked for it: the variant, its alt variants, or each
/// variant group's pick (`pob_items::variant_choices`, PoB's own rules).
/// Only the one variant counted until the 2026-12-18 audit, so an item
/// with groups or alt variants lost the lines of its other picks.
pub fn parse_item(raw: &str, variant: Option<&str>) -> Option<PobItem> {
    let mut picked: Vec<String> = crate::pob_items::variant_choices(raw)
        .into_iter()
        .filter(|c| c.key != crate::pob_items::VariantKey::Version)
        // The `<Item>`'s own variant stands for the text's main pick.
        .filter(|c| variant.is_none() || c.key != crate::pob_items::VariantKey::Variant)
        .map(|c| c.picked.to_string())
        .collect();
    picked.extend(variant.map(str::to_owned));
    let picked = (!picked.is_empty()).then_some(picked);
    let mut lines = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .peekable();
    let rarity = lines.next()?.strip_prefix("Rarity: ")?.trim().to_owned();
    let mut item = PobItem {
        rarity,
        ..PobItem::default()
    };
    let first = lines.next()?.to_owned();
    // A rare or unique has its name, then its base; others one line.
    let two_names = matches!(item.rarity.as_str(), "RARE" | "UNIQUE" | "RELIC")
        && lines.peek().is_some_and(|l| header(l).is_none());
    if two_names {
        item.name = first;
        item.base = lines.next()?.to_owned();
    } else {
        item.base = base_within(&first).unwrap_or(&first).to_owned();
        item.name = first;
    }
    let mut implicits: Option<usize> = None;
    let mut seen_implicits = 0;
    for line in lines {
        if implicits.is_none() {
            if let Some(n) = line.strip_prefix("Implicits: ") {
                implicits = Some(n.trim().parse().unwrap_or(0));
                continue;
            }
            if let Some((key, value)) = header(line) {
                let num = || value.trim().parse::<u32>().ok();
                match key {
                    "Item Level" => item.item_level = num(),
                    "Quality" => item.quality = num(),
                    "Armour" => item.armour = num(),
                    "Evasion" => item.evasion = num(),
                    "Energy Shield" => item.energy_shield = num(),
                    _ => {}
                }
                continue;
            }
        }
        match line {
            // "Twice Corrupted" (a second Vaal Orb's mark) is corrupted
            // too; it was read as a mod line (audit 2026-12-18).
            "Corrupted" | "Twice Corrupted" => {
                item.corrupted = true;
                continue;
            }
            "Mirrored" | "Unidentified" | "Split" | "Sanctified" => continue,
            _ => {}
        }
        let implicit = implicits.is_some_and(|n| seen_implicits < n);
        if implicits.is_some() && implicit {
            seen_implicits += 1;
        }
        if let Some(m) = mod_line(line, implicit, picked.as_deref()) {
            item.mods.push(m);
        }
    }
    Some(item)
}

/// `Item Level: 80` -> ("Item Level", "80"), for the keys PoB writes.
fn header(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once(": ")?;
    HEADER_KEYS.contains(&key).then_some((key, value))
}

/// The base a magic or normal item's name holds (`Sapphire Ring of the
/// Penguin` -> `Sapphire Ring`): the longest known base in it. Only runs of
/// a few words are tried, in a name of game length (a build file can hold
/// any text: a long one would cost cubic time).
fn base_within(name: &str) -> Option<&str> {
    const MAX_NAME: usize = 200;
    const MAX_WORDS: usize = 6;
    if name.len() > MAX_NAME {
        return None;
    }
    let index = crate::items::index();
    let starts = std::iter::once(0).chain(name.match_indices(' ').map(|(i, _)| i + 1));
    starts
        .flat_map(|start| {
            let rest = &name[start..];
            rest.match_indices(' ')
                .map(|(i, _)| i)
                .chain([rest.len()])
                .take(MAX_WORDS)
                .map(move |end| &rest[..end])
        })
        .filter(|w| index.base(w).is_some())
        .max_by_key(|w| w.len())
}

/// A mod line with its marks: the kind they say, the range applied to any
/// `(a-b)` in it, and lines of another variant dropped.
fn mod_line(line: &str, implicit: bool, variants: Option<&[String]>) -> Option<ParsedMod> {
    let mut rest = line;
    let mut marks = Vec::new();
    while let Some(after) = rest.strip_prefix('{') {
        let (mark, tail) = after.split_once('}')?;
        marks.push(mark);
        rest = tail;
    }
    let has = |m: &str| marks.contains(&m);
    for mark in &marks {
        if let Some(list) = mark.strip_prefix("variant:")
            && let Some(picked) = variants
            && !list
                .split(',')
                .any(|x| picked.iter().any(|v| x.trim() == v))
        {
            return None;
        }
    }
    let range = marks
        .iter()
        .find_map(|m| m.strip_prefix("range:"))
        .and_then(|r| r.split(',').next()?.parse::<f64>().ok())
        // PoB's default for a roll it wasn't told.
        .unwrap_or(0.5);
    let kind = if has("rune") {
        ModKind::Rune
    } else if has("enchant") {
        ModKind::Enchant
    } else if has("desecrated") {
        ModKind::Desecrated
    } else if has("fractured") {
        ModKind::Fractured
    } else if has("crafted") {
        ModKind::Crafted
    } else if implicit || has("implicit") {
        ModKind::Implicit
    } else {
        ModKind::Explicit
    };
    let text = apply_ranges(rest, range);
    let (text, rolls) = take_rolls(&text);
    if text.is_empty() {
        return None;
    }
    let tags = marks
        .iter()
        .find_map(|m| m.strip_prefix("tags:"))
        .map(|t| t.split(',').map(str::to_owned).collect())
        .unwrap_or_default();
    Some(ParsedMod {
        kind,
        affix: None,
        name: None,
        tier: None,
        rank: None,
        tags,
        unique: false,
        from_corruption: false,
        lines: vec![ModLine {
            text,
            rolls,
            unscalable: false,
            augmented: false,
        }],
    })
}

/// `(15-25)% increased` at range 0.5 -> `20% increased`: where in its range
/// PoB says the roll is.
fn apply_ranges(text: &str, range: f64) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('(') {
        let Some(close) = rest[open..].find(')').map(|c| open + c) else {
            break;
        };
        let inner = &rest[open + 1..close];
        let parsed = split_range(inner).and_then(|(lo, hi)| {
            let lo_v = lo.parse::<f64>().ok()?;
            let hi_v = hi.parse::<f64>().ok()?;
            let decimals = lo.contains('.') || hi.contains('.');
            Some((lo_v, hi_v, decimals))
        });
        match parsed {
            Some((lo, hi, decimals)) => {
                // A sign just before the range is PoB's too: `-` negates the
                // value, and `+` stays only on a value above zero.
                let before = &rest[..open];
                let (before, sign) = match before.strip_suffix(['+', '-']) {
                    Some(b) => (b, &before[b.len()..]),
                    None => (before, ""),
                };
                out.push_str(before);
                let mut v = lo + (hi - lo) * range.clamp(0.0, 1.0);
                if sign == "-" {
                    v = -v;
                }
                let v = if decimals {
                    format!("{v:.1}")
                } else {
                    format!("{}", v.round())
                };
                if sign == "+"
                    && !v.starts_with('-')
                    && !v.trim_start_matches(['0', '.']).is_empty()
                {
                    out.push('+');
                }
                out.push_str(&v);
            }
            None => out.push_str(&rest[..=close]),
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out
}

/// `15-25` -> ("15", "25"); `-10--5` -> ("-10", "-5").
fn split_range(inner: &str) -> Option<(&str, &str)> {
    let start = usize::from(inner.starts_with('-'));
    let dash = inner[start..].find('-')? + start;
    Some((&inner[..dash], &inner[dash + 1..]))
}

impl Build {
    /// The worn set's items, by slot, in the file's order (swap weapons and
    /// empty slots left out).
    pub fn equipped(&self) -> Vec<(&str, &PobItem)> {
        let set = self
            .sets
            .iter()
            .find(|s| s.id == self.active_set)
            .or(self.sets.first());
        let Some(set) = set else {
            return Vec::new();
        };
        set.slots
            .iter()
            .filter(|(slot, id)| *id != 0 && !slot.contains("Swap"))
            .filter_map(|(slot, id)| Some((slot.as_str(), self.items.get(id)?)))
            .collect()
    }

    /// As [`Build::equipped`], the weapons of the sets not in use too: the
    /// upgrade watch looks after the slots of any set.
    pub fn worn_in_every_set(&self) -> Vec<(&str, &PobItem)> {
        let set = self
            .sets
            .iter()
            .find(|s| s.id == self.active_set)
            .or(self.sets.first());
        set.into_iter()
            .flat_map(|s| &s.slots)
            .filter_map(|(slot, id)| Some((slot.as_str(), self.items.get(id)?)))
            .collect()
    }

    pub fn stat(&self, name: &str) -> Option<f64> {
        self.stats.get(name).copied()
    }
}

/// The slots an item of this trade category goes in.
pub fn slots_for(trade_category: &str) -> &'static [&'static str] {
    match trade_category {
        "armour.helmet" => &["Helmet"],
        "armour.chest" => &["Body Armour"],
        "armour.gloves" => &["Gloves"],
        "armour.boots" => &["Boots"],
        "armour.shield" | "armour.buckler" | "armour.focus" | "armour.quiver" => &["Weapon 2"],
        "accessory.amulet" => &["Amulet"],
        "accessory.ring" => &["Ring 1", "Ring 2", "Ring 3"],
        "accessory.belt" => &["Belt"],
        "flask" => &["Flask 1", "Flask 2"],
        "flask.charm" => &["Charm 1", "Charm 2", "Charm 3"],
        c if c.starts_with("weapon.") => &["Weapon 1"],
        _ => &[],
    }
}

/// How one stat differs: the item priced against the one worn.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Delta {
    /// `life`, `fire res`, `armour`...
    pub stat: &'static str,
    pub yours: f64,
    pub this: f64,
    /// What it means for the character (`uncaps you by 8%`), from PoB's
    /// stats.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Delta {
    pub fn change(&self) -> f64 {
        self.this - self.yours
    }

    /// `+45 life`, `-12% fire res`.
    pub fn text(&self) -> String {
        let d = self.change();
        let sign = if d >= 0.0 { "+" } else { "-" };
        let n = d.abs();
        let n = if n.fract().abs() < 0.05 {
            format!("{n:.0}")
        } else {
            format!("{n:.1}")
        };
        let pct = if self.stat.ends_with(" res") || self.stat == "movement speed" {
            "%"
        } else {
            ""
        };
        format!("{sign}{n}{pct} {}", self.stat)
    }
}

/// The item priced against what's worn in one slot.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Yours {
    pub slot: String,
    pub item: PobItem,
    /// The stats that differ, in [`COMPARED`] order after the defences.
    pub deltas: Vec<Delta>,
}

/// What "vs your <slot>" says when none of the totals it adds up differ:
/// it adds up life, mana, resistances, attributes, spirit and movement
/// speed, never a weapon's damage (Path of Building's line says that).
pub const NO_TOTALS_CHANGE: &str = "no change to life, resistances or attributes";

/// The item priced against each worn item of its slot(s).
pub fn compare(priced: &ParsedItem, build: &Build) -> Vec<Yours> {
    let Some(category) = category::trade_category(priced) else {
        return Vec::new();
    };
    let slots = slots_for(category);
    if slots.is_empty() {
        return Vec::new();
    }
    let mine = match_item(priced).stats;
    let armour = category.starts_with("armour.");
    let mut yours: Vec<Yours> = build
        .equipped()
        .into_iter()
        .filter(|(slot, _)| slots.contains(slot))
        .map(|(slot, worn)| {
            let theirs = match_mods(&worn.mods).stats;
            let mut deltas = Vec::new();
            if armour {
                let p = &priced.properties;
                for (stat, this, yours) in [
                    ("armour", p.armour, worn.armour),
                    ("evasion", p.evasion, worn.evasion),
                    ("energy shield", p.energy_shield, worn.energy_shield),
                ] {
                    let (this, yours) = (this.unwrap_or(0) as f64, yours.unwrap_or(0) as f64);
                    if this != yours {
                        deltas.push(Delta {
                            stat,
                            yours,
                            this,
                            note: None,
                        });
                    }
                }
            }
            for (stat, parts) in COMPARED {
                let (this, yours) = (sum(&mine, parts), sum(&theirs, parts));
                if (this - yours).abs() < 0.05 {
                    continue;
                }
                let mut d = Delta {
                    stat,
                    yours,
                    this,
                    note: None,
                };
                d.note = note(&d, build);
                deltas.push(d);
            }
            Yours {
                slot: slot.to_owned(),
                item: worn.clone(),
                deltas,
            }
        })
        .collect();
    // In the slots' order (`Ring 1` before `Ring 2`), not the file's.
    yours.sort_by_key(|y| slots.iter().position(|s| *s == y.slot));
    yours
}

fn sum(stats: &[MatchedStat], parts: &[(&str, f64)]) -> f64 {
    stats
        .iter()
        .filter_map(|s| {
            let (_, times) = parts.iter().find(|(r, _)| *r == s.reference)?;
            Some(s.value? * times)
        })
        .sum()
}

/// The resistance cap a build has unless something raises it.
const RES_CAP: f64 = 75.0;

/// What a loss means for the character, from PoB's stats: a resistance
/// that drops below its cap, an attribute below what the gear needs.
fn note(d: &Delta, build: &Build) -> Option<String> {
    let change = d.change();
    if change >= 0.0 {
        return None;
    }
    let element = match d.stat {
        "fire res" => Some("Fire"),
        "cold res" => Some("Cold"),
        "lightning res" => Some("Lightning"),
        "chaos res" => Some("Chaos"),
        _ => None,
    };
    if let Some(element) = element {
        // PoB's over-cap stat is 0 at the cap and below it alike: below
        // (the resistance short of the usual 75% cap), there's no cap to
        // lose, so nothing to say.
        let over = build.stat(&format!("{element}ResistOverCap"))?;
        if over <= 0.0 && build.stat(&format!("{element}Resist"))? < RES_CAP {
            return None;
        }
        let left = over + change;
        return Some(if left >= 0.0 {
            "still capped".to_owned()
        } else {
            format!("uncaps you by {:.0}%", -left)
        });
    }
    let attribute = match d.stat {
        "Str" => "Str",
        "Dex" => "Dex",
        "Int" => "Int",
        _ => return None,
    };
    let have = build.stat(attribute)?;
    let need = build.stat(&format!("Req{attribute}"))?;
    (have + change < need).then(|| format!("below the {need:.0} your gear needs"))
}

/// What Path of Building's own calculation says about a build
/// (`poe2-pricer pob-calc`, run with the app's copy of PoB).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CalcBuild {
    /// The main skill PoB's build has selected.
    #[serde(default)]
    pub skill: Option<String>,
    /// The main skill is a minion's: its numbers are the minion's.
    #[serde(default)]
    pub minion: bool,
    /// The damage stat the build is told by (`FullDPS`, `CombinedDPS`...).
    #[serde(default)]
    pub dps_stat: Option<String>,
    #[serde(default)]
    pub dps: Option<f64>,
    #[serde(default)]
    pub life: Option<f64>,
    #[serde(default)]
    pub energy_shield: Option<f64>,
    #[serde(default)]
    pub ehp: Option<f64>,
    /// Every skill the build can be told by, as PoB's sidebar lists them.
    #[serde(default)]
    pub skills: Vec<CalcSkill>,
    /// Where the main skill the numbers are for sits in `skills`.
    #[serde(default)]
    pub main: Option<SkillAt>,
    /// The main skill's minion choices (PoB's sidebar lists under it), for
    /// a skill with minions.
    #[serde(default)]
    pub minions: Option<MinionChoices>,
}

/// Which minion a skill summons (for skills with a list) and which of the
/// minion's skills PoB works out, as its sidebar picks them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MinionChoices {
    #[serde(default)]
    pub minions: Vec<MinionChoice>,
    /// The minion picked (its id).
    #[serde(default)]
    pub minion: Option<String>,
    /// The minion's skills, by name.
    #[serde(default)]
    pub skills: Vec<String>,
    /// The minion's skill picked, from 1.
    #[serde(default)]
    pub skill: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MinionChoice {
    pub id: String,
    #[serde(default)]
    pub label: String,
}

/// A skill of the build: its name, and where it sits (its socket group,
/// and its place among the group's active skills, both from 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalcSkill {
    pub name: String,
    #[serde(flatten)]
    pub at: SkillAt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillAt {
    pub group: u32,
    pub active: u32,
}

impl CalcBuild {
    /// The skill named `name` (the first, if two share it), to tell the
    /// build by; `None` for an empty name or one the build no longer has
    /// (then PoB's own main skill).
    pub fn skill_named(&self, name: &str) -> Option<SkillAt> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        self.skills.iter().find(|s| s.name == name).map(|s| s.at)
    }

    /// The name of the skill the numbers are for, as the list names it
    /// (PoB's own name for it when it isn't in the list).
    pub fn main_name(&self) -> Option<&str> {
        self.main
            .and_then(|at| self.skills.iter().find(|s| s.at == at))
            .map(|s| s.name.as_str())
            .or(self.skill.as_deref())
            .filter(|s| !s.is_empty())
    }

    /// What its number is called: `DPS`, or `damage` for a skill PoB gives
    /// no DPS for (as [`CalcAnswer::dps_word`]); the optimizer's results
    /// say their gains in it.
    pub fn dps_label(&self) -> &'static str {
        match self.dps_stat.as_deref() {
            Some("CombinedAvg" | "AverageDamage") => "damage",
            _ => "DPS",
        }
    }
}

/// Path of Building's answer for one slot the item could go in: what
/// equipping it there gives, as PoB's own item tooltip says it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalcSlot {
    pub slot: String,
    /// The item worn there now.
    #[serde(default)]
    pub replacing: Option<String>,
    #[serde(default)]
    pub dps_stat: Option<String>,
    #[serde(default)]
    pub dps_before: Option<f64>,
    #[serde(default)]
    pub dps_after: Option<f64>,
    /// PoB's comparison lines (`+5,123.4 Total DPS (+4.2%)`), better or not.
    #[serde(default)]
    pub lines: Vec<CalcLine>,
}

/// Path of Building's whole answer for an item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalcAnswer {
    pub build: CalcBuild,
    pub slots: Vec<CalcSlot>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalcLine {
    pub text: String,
    pub good: bool,
}

/// One change to the build loaded in PoB, made as PoB's own tabs make it,
/// and kept (unsaved) until the build is saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// Allocate a passive and the passives on the way to it. `attribute`
    /// (`Strength`, `Dexterity`, `Intelligence`): what attribute passives
    /// on the way give, as PoB's attribute hotkeys pick it; for an
    /// attribute passive already allocated, it's switched to that.
    Alloc {
        node: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attribute: Option<String>,
        /// Allocated to one weapon set (1 or 2), as PoB's tree does with a
        /// weapon set picked: its mods count only while that set is in
        /// use. None: shared, as every passive was before the optimizer
        /// searched both weapon sets (Ches, 2026-12-19).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        weapon_set: Option<u8>,
    },
    /// Unallocate a passive and the passives that hang from it.
    Dealloc { node: u32 },
    /// The tree made to have exactly these passives (the class's starts
    /// kept); `chosen`: what attribute passives give, by node id.
    SetTree {
        nodes: Vec<u32>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        chosen: BTreeMap<String, String>,
        /// Each passive's weapon set (1 or 2) by node id, the rest shared;
        /// `None` keeps the sets of passives already allocated (and makes
        /// new ones shared). Optional, not an empty map, so a tree with no
        /// set passives can still say so (and undo any the build had).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        weapon_sets: Option<BTreeMap<String, u8>>,
    },
    /// The build's notes (PoB's Notes tab), its colour codes kept.
    Notes { text: String },
    /// A Configuration setting by PoB's name (`enemyIsBoss`...): a number,
    /// on/off, a choice's value or text; `None` for PoB's default.
    Config {
        var: String,
        #[serde(default)]
        value: Option<serde_json::Value>,
    },
    /// A gem's level, quality, or whether it's enabled (group and gem from 1).
    Gem {
        group: u32,
        gem: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quality: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enabled: Option<bool>,
    },
    /// A socket group turned on or off, counted in Full DPS or not,
    /// labelled, or put in the weapon sets given (each only when given).
    /// `weapon_sets`: the sets (1 to 3) the group is used in, as PoB's
    /// Skills tab's "Weapon set" choice: [2] for a Poison Trap socketed
    /// for the trap in weapon set 2 (a group in every set is worked out
    /// with the weapons in use, the daggers, and a trap skill can't use
    /// them).
    Group {
        group: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enabled: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        full_dps: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        weapon_sets: Option<Vec<u32>>,
    },
    /// A gem PoB knows by its name added to a group (from 1), at the level
    /// PoB gives a new gem; group 0 makes a new group for it. With
    /// `replace`, it takes that gem's place (from 1) instead.
    AddGem {
        group: u32,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replace: Option<u32>,
    },
    /// A gem taken out of its group (group and gem from 1).
    RemoveGem { group: u32, gem: u32 },
    /// A socket group removed (not an item's).
    RemoveGroup { group: u32 },
    /// An item (PoB's or the game's text) added and worn in a slot.
    Equip { slot: String, item: String },
    /// Nothing worn in a slot.
    Unequip { slot: String },
    /// An item the build has (by PoB's id) worn in a slot.
    Wear { slot: String, id: u32 },
    /// An item the build has (by PoB's id) rewritten from its text, as
    /// PoB's "Edit..." saves it: kept worn wherever it was.
    /// `slot` is where the optimizer found the item worn. The edit itself
    /// goes by the id alone; the slot is for showing the move later, when
    /// the id may be another item's (an import numbers the items anew).
    /// None on an edit made by hand, and on finds kept from before
    /// 2026-12-23 (the search always sent it, but it wasn't kept).
    EditItem {
        id: u32,
        item: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slot: Option<String>,
    },
    /// An item taken out of the build, and off wherever it was worn.
    RemoveItem { id: u32 },
    /// The main skill's minion (by id or name) or the minion's skill (from
    /// 1), as PoB's sidebar picks them.
    Minion {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        minion: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        skill: Option<u32>,
    },
    /// The character's level.
    Level { level: u32 },
    /// The Configuration tab's Custom Modifiers: every group, in order.
    CustomMods { groups: Vec<CustomModGroup> },
    /// A new item added to the build (a unique from PoB's database, a
    /// Normal item of a base, or an item's text), and worn in its slot (or
    /// `slot`) when `wear`.
    AddItem {
        #[serde(flatten)]
        item: NewItem,
        #[serde(default)]
        wear: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slot: Option<String>,
        /// A flask or charm worn counted as kept up (its slot ticked
        /// active, as in PoB).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        active: bool,
    },
}

/// A new item, as PoB's Items tab makes one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum NewItem {
    /// A unique from PoB's database, by its name there ("Andvarius, Gold Ring").
    Unique { name: String },
    /// A Normal item of a base, by PoB's label for it.
    Base { name: String },
    /// An item's text, as the game copies it or PoB writes it.
    Text { item: String },
}

/// A group of PoB's Custom Modifiers: lines of mod text PoB adds to the
/// character while it's on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomModGroup {
    pub title: String,
    pub enabled: bool,
    /// One mod per line, as PoB reads an item's.
    pub text: String,
}

/// PoB's Notes tab: the build's notes, and the edits held.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotesInfo {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub edits: Edits,
}

/// The edits held in PoB's copy of the build.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edits {
    /// Edits that can be undone, and undone ones that can be redone.
    pub undo: u32,
    pub redo: u32,
    /// Edits not yet saved to the build's file.
    pub unsaved: bool,
}

/// PoB's answer to an edit, undo or redo: the build's facts after it, and
/// PoB's lines for what it changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Edited {
    #[serde(flatten)]
    pub build: CalcBuild,
    #[serde(default)]
    pub lines: Vec<CalcLine>,
    #[serde(default)]
    pub edits: Edits,
}

impl CalcAnswer {
    /// `PoB, Weapon 1, for Thorns`: the slot, and the skill PoB's numbers
    /// are for (the build's main skill; a minion's when it is one).
    pub fn slot_label(&self, slot: &CalcSlot) -> String {
        match self.build.main_name() {
            Some(skill) if self.build.minion => {
                format!("PoB, {}, for {skill}'s minion", slot.slot)
            }
            Some(skill) => format!("PoB, {}, for {skill}", slot.slot),
            None => format!("PoB, {}", slot.slot),
        }
    }
}

impl CalcSlot {
    /// The damage change in percent, when PoB gave both numbers.
    pub fn dps_change_pct(&self) -> Option<f64> {
        let (before, after) = (self.dps_before?, self.dps_after?);
        (before > 0.0).then_some((after / before - 1.0) * 100.0)
    }

    /// PoB's lines worth a glance beside the DPS: life and effective HP.
    pub fn key_lines(&self) -> impl Iterator<Item = &CalcLine> {
        self.lines.iter().filter(|l| {
            l.text.contains("Total Life")
                || l.text.contains("Effective Hit Pool")
                || l.text.contains("Total Energy Shield")
        })
    }

    /// What the number is: `DPS`, or `damage` for a skill PoB gives no
    /// DPS for (its Combined Total Damage, or a hit's average damage).
    pub fn dps_word(&self) -> &'static str {
        match self.dps_stat.as_deref() {
            Some("CombinedAvg" | "AverageDamage") => "damage",
            _ => "DPS",
        }
    }

    /// `+4.2% DPS (143,455 -> 149,480)`, or `DPS unchanged`.
    pub fn dps_text(&self) -> Option<String> {
        let pct = self.dps_change_pct()?;
        let word = self.dps_word();
        if pct.abs() < 0.05 {
            return Some(format!("{word} unchanged"));
        }
        let sign = if pct > 0.0 { "+" } else { "-" };
        Some(format!(
            "{sign}{:.1}% {word} ({} -> {})",
            pct.abs(),
            dps_number(self.dps_before?),
            dps_number(self.dps_after?)
        ))
    }
}

/// A DPS as the panel shows it: `143,455`, but with decimals while it is
/// small (a new character's `0.55`, `12.3`), so a change still shows.
pub fn dps_number(v: f64) -> String {
    match v.abs() {
        a if a < 10.0 => format!("{v:.2}"),
        a if a < 100.0 => format!("{v:.1}"),
        _ => thousands(v),
    }
}

/// `143455.2` -> `143,455`.
pub fn thousands(v: f64) -> String {
    let n = v.round() as i64;
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

#[cfg(test)]
mod tests {

    /// Audit (2026-12-18): the worn-item reader kept only the lines of the
    /// one variant the `<Item>` names, so a unique with variant groups
    /// (one pick per group) or alt variants lost every line of its other
    /// picks, and "Twice Corrupted" was read as a mod line.
    #[test]
    fn variant_groups_alt_variants_and_twice_corrupted_are_read_as_pob_does() {
        let grouped = "Rarity: UNIQUE\nThe Knife\nDagger\nVariant: Fire\nVariant: Cold\n\
            Variant: Fast\nVariant: Slow\nSelected Variant Group: 1=2\n\
            Selected Variant Group: 2=3\nImplicits: 0\n\
            {group:1}{variant:1}Adds 1 to 2 Fire Damage\n\
            {group:1}{variant:2}Adds 1 to 2 Cold Damage\n\
            {group:2}{variant:3}10% increased Attack Speed\n\
            {group:2}{variant:4}10% reduced Attack Speed\n\
            +10 to Strength\nTwice Corrupted\n";
        let item = parse_item(grouped, None).unwrap();
        let texts: Vec<&str> = item.mods.iter().map(|m| m.lines[0].text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Adds 1 to 2 Cold Damage",
                "10% increased Attack Speed",
                "+10 to Strength"
            ]
        );
        assert!(item.corrupted);
        let alt = "Rarity: UNIQUE\nThe Ring\nRuby Ring\nVariant: A\nVariant: B\nVariant: C\n\
            Selected Variant: 1\nHas Alt Variant: true\nSelected Alt Variant: 3\nImplicits: 0\n\
            {variant:1}+5 to Strength\n{variant:2}+5 to Dexterity\n{variant:3}+5 to Intelligence\n";
        let item = parse_item(alt, Some("1")).unwrap();
        let texts: Vec<&str> = item.mods.iter().map(|m| m.lines[0].text.as_str()).collect();
        assert_eq!(texts, ["+5 to Strength", "+5 to Intelligence"]);
    }

    #[test]
    fn a_change_is_the_json_pobs_driver_reads() {
        let alloc = serde_json::to_value(Change::Alloc {
            node: 5,
            attribute: None,
            weapon_set: None,
        })
        .unwrap();
        assert_eq!(alloc, serde_json::json!({ "kind": "alloc", "node": 5 }));
        let back: Change =
            serde_json::from_str(r#"{"kind":"config","var":"enemyIsBoss"}"#).unwrap();
        assert_eq!(
            back,
            Change::Config {
                var: "enemyIsBoss".into(),
                value: None
            }
        );
        let gem = serde_json::to_value(Change::Gem {
            group: 1,
            gem: 2,
            level: Some(20),
            quality: None,
            enabled: None,
        })
        .unwrap();
        assert_eq!(
            gem,
            serde_json::json!({ "kind": "gem", "group": 1, "gem": 2, "level": 20 })
        );
        assert!(serde_json::from_str::<Change>(r#"{"kind":"delete_everything"}"#).is_err());
    }

    use super::*;

    const BUILD: &str = include_str!("../../../fixtures/pob/build.xml");

    #[test]
    fn a_build_reads_its_gear_and_stats() {
        let b = read(BUILD).unwrap();
        assert_eq!(b.level, Some(90));
        assert_eq!(b.class.as_deref(), Some("Mercenary"));
        assert_eq!(b.ascendancy.as_deref(), Some("Witchhunter"));
        assert_eq!(b.stat("Life"), Some(2450.0));
        assert_eq!(b.active_set, 1);
        let worn: Vec<(&str, String)> = b
            .equipped()
            .into_iter()
            .map(|(s, i)| (s, i.title()))
            .collect();
        assert_eq!(
            worn,
            vec![
                ("Gloves", "Grim Grasp, Cultist Gauntlets".to_owned()),
                ("Weapon 1", "Storm Core, Elegant Crossbow".to_owned()),
                ("Ring 1", "Doom Loop, Breach Ring".to_owned()),
                ("Ring 2", "Sapphire Ring of the Penguin".to_owned()),
            ]
        );
        // The other set isn't worn.
        assert_eq!(b.sets.len(), 2);
        assert!(b.items.contains_key(&30));
        // Never imported: no character named.
        assert_eq!(b.character_hash, None);
    }

    #[test]
    fn a_build_names_the_character_it_was_imported_from() {
        let imported = BUILD.replace(
            r#"<Import exportParty="false"/>"#,
            r#"<Import lastRealm="PoE2" lastCharacterHash="A9993E364706816ABA3E25717850C26C9CD0D89D" exportParty="false"/>"#,
        );
        assert_eq!(
            read(&imported).unwrap().character_hash.as_deref(),
            Some("a9993e364706816aba3e25717850c26c9cd0d89d")
        );
    }

    #[test]
    fn an_item_reads_its_marks_and_rolls() {
        let b = read(BUILD).unwrap();
        let gloves = &b.items[&11];
        assert_eq!(gloves.rarity, "RARE");
        assert_eq!(
            (gloves.armour, gloves.evasion, gloves.item_level),
            (Some(160), Some(146), Some(80))
        );
        assert!(gloves.corrupted);
        let kinds: Vec<(ModKind, &str)> = gloves
            .mods
            .iter()
            .map(|m| (m.kind, m.lines[0].text.as_str()))
            .collect();
        assert_eq!(
            kinds,
            vec![
                (
                    ModKind::Rune,
                    "30% increased Magnitude of Damaging Ailments you inflict"
                ),
                (ModKind::Explicit, "100% increased Armour and Evasion"),
                (ModKind::Explicit, "+60 to maximum Life"),
                (ModKind::Explicit, "+38% to Cold Resistance"),
                (ModKind::Explicit, "+30% to Fire Resistance"),
                (ModKind::Desecrated, "Adds 5 to 9 Fire damage to Attacks"),
            ]
        );
        // The rune line is read without its marks.
        let bow = &b.items[&13];
        assert_eq!(bow.mods[0].kind, ModKind::Rune);
        // A {range:1} template roll is at its top; one without a range at 0.5.
        assert_eq!(bow.mods[1].lines[0].text, "25% increased Physical Damage");
        assert_eq!(bow.mods[1].kind, ModKind::Enchant);
        assert_eq!(bow.mods[2].kind, ModKind::Implicit);
        assert_eq!(bow.mods[3].lines[0].text, "160% increased Physical Damage");
        // A magic item's base is found in its name.
        assert_eq!(b.items[&5].base, "Sapphire Ring");
        // Lines of another variant are dropped.
        assert!(
            !b.items[&30]
                .lines()
                .any(|l| l.contains("Lightning Resistance"))
        );
        assert!(b.items[&30].lines().any(|l| l.contains("Cold Resistance")));
    }

    #[test]
    fn ranges_apply_where_pob_says_the_roll_is() {
        assert_eq!(apply_ranges("(15-25)% increased", 0.5), "20% increased");
        assert_eq!(
            apply_ranges("Adds (1-3) to (10-20) Fire", 1.0),
            "Adds 3 to 20 Fire"
        );
        assert_eq!(apply_ranges("(0.5-1.5)% Leech", 0.0), "0.5% Leech");
        assert_eq!(apply_ranges("(-10--5)% to Chaos", 0.0), "-10% to Chaos");
        assert_eq!(apply_ranges("no range (here)", 0.5), "no range (here)");
    }

    /// A `+` before a range whose value comes out negative goes, as PoB's
    /// `applyRange` drops it (`sign == "+" and value > 0`); a `-` before one
    /// negates it. Fifth audit, finding 22.
    #[test]
    fn a_sign_before_a_range_is_applied_as_pob_does() {
        assert_eq!(
            apply_ranges("+(-25-25)% to Fire Resistance", 0.2),
            "-15% to Fire Resistance"
        );
        assert_eq!(
            apply_ranges("+(-25-25)% to Fire Resistance", 0.8),
            "+15% to Fire Resistance"
        );
        assert_eq!(apply_ranges("+(0-10) to Strength", 0.0), "0 to Strength");
        assert_eq!(apply_ranges("-(10-20) to Strength", 0.0), "-10 to Strength");
        assert_eq!(apply_ranges("+(10-20) to Strength", 0.0), "+10 to Strength");
    }

    #[test]
    fn pob_s_answers_read_and_say_the_dps_change() {
        let slots: Vec<CalcSlot> = serde_json::from_str(
            r#"[{"slot":"Ring 1","replacing":"Doom Loop","dps_stat":"CombinedDPS",
                 "dps_before":143455.2,"dps_after":149480.0,
                 "lines":[{"text":"+6,024.8 Combined DPS (+4.2%)","good":true}]},
                {"slot":"Ring 2","dps_before":1000,"dps_after":1000.2}]"#,
        )
        .unwrap();
        assert_eq!(
            slots[0].dps_text().as_deref(),
            Some("+4.2% DPS (143,455 -> 149,480)")
        );
        assert_eq!(slots[1].dps_text().as_deref(), Some("DPS unchanged"));
        assert!(slots[1].lines.is_empty() && slots[1].replacing.is_none());
        let none = CalcSlot {
            dps_before: None,
            ..slots[1].clone()
        };
        assert_eq!(none.dps_text(), None);
        assert_eq!(thousands(-1234567.6), "-1,234,568");
        // A skill with no DPS (Viper Strike): its total damage, hits and
        // poison together.
        let total = CalcSlot {
            dps_stat: Some("CombinedAvg".to_owned()),
            dps_before: Some(20.0),
            dps_after: Some(26.76),
            ..slots[1].clone()
        };
        assert_eq!(
            total.dps_text().as_deref(),
            Some("+33.8% damage (20.0 -> 26.8)")
        );
        let same = CalcSlot {
            dps_stat: Some("AverageDamage".to_owned()),
            ..slots[1].clone()
        };
        assert_eq!(same.dps_text().as_deref(), Some("damage unchanged"));
        // Each line names the skill PoB's numbers are for.
        let build: CalcBuild =
            serde_json::from_str(r#"{"skill":"Thorns","dps_stat":"CombinedDPS","dps":0.675}"#)
                .unwrap();
        let mut answer = CalcAnswer {
            build,
            slots: slots.clone(),
        };
        assert_eq!(answer.slot_label(&slots[0]), "PoB, Ring 1, for Thorns");
        answer.build.minion = true;
        answer.build.skill = Some("Raise Zombie".to_owned());
        assert_eq!(
            answer.slot_label(&slots[1]),
            "PoB, Ring 2, for Raise Zombie's minion"
        );
        answer.build.skill = None;
        assert_eq!(answer.slot_label(&slots[0]), "PoB, Ring 1");
        assert_eq!(thousands(999.0), "999");
        assert_eq!(dps_number(0.5525), "0.55");
        assert_eq!(dps_number(12.34), "12.3");
        assert_eq!(dps_number(262654.6), "262,655");
    }

    #[test]
    fn a_skill_is_picked_by_name_and_the_lines_name_the_one_used() {
        // As the helper answers: each group's active skills, and the main one.
        let build: CalcBuild = serde_json::from_str(
            r#"{"skill":"FragmentationRoundsAmmoPlayer","dps":1.0,
                "skills":[{"name":"Fragmentation Rounds","group":1,"active":1},
                          {"name":"High Velocity Rounds","group":2,"active":1},
                          {"name":"High Velocity Rounds","group":3,"active":1}],
                "main":{"group":2,"active":1}}"#,
        )
        .unwrap();
        assert_eq!(build.main_name(), Some("High Velocity Rounds"));
        assert_eq!(
            build.skill_named(" Fragmentation Rounds "),
            Some(SkillAt {
                group: 1,
                active: 1
            })
        );
        // Two of one name: the first.
        assert_eq!(
            build.skill_named("High Velocity Rounds"),
            Some(SkillAt {
                group: 2,
                active: 1
            })
        );
        // None asked, or one the build no longer has: PoB's own main skill.
        assert_eq!(build.skill_named(""), None);
        assert_eq!(build.skill_named("Ice Shot"), None);
        let answer = CalcAnswer {
            build,
            slots: Vec::new(),
        };
        let slot = CalcSlot {
            slot: "Ring 1".to_owned(),
            replacing: None,
            dps_stat: None,
            dps_before: None,
            dps_after: None,
            lines: Vec::new(),
        };
        assert_eq!(
            answer.slot_label(&slot),
            "PoB, Ring 1, for High Velocity Rounds"
        );
        // A main skill not in the list: PoB's own name for it.
        let mut odd = answer.build.clone();
        odd.main = None;
        assert_eq!(odd.main_name(), Some("FragmentationRoundsAmmoPlayer"));
    }

    #[test]
    fn a_base_is_found_in_a_name_quickly_even_a_long_one() {
        assert_eq!(
            base_within("Sapphire Ring of the Penguin"),
            Some("Sapphire Ring")
        );
        assert_eq!(base_within("Glinting Sapphire Ring"), Some("Sapphire Ring"));
        assert_eq!(base_within("Nothing Known"), None);
        // A name no game item has: given up on, at once.
        let long = "a ".repeat(4000) + "Sapphire Ring";
        let started = std::time::Instant::now();
        assert_eq!(base_within(&long), None);
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
    }

    #[test]
    fn not_a_build_is_an_error() {
        assert_eq!(read("<Other/>"), Err(PobError::NotABuild));
        // PoB's Settings.xml: the same root, no build.
        assert_eq!(
            read("<PathOfBuilding2><Mode mode=\"LIST\"/><Accounts/></PathOfBuilding2>"),
            Err(PobError::NotABuild)
        );
        assert!(read("<PathOfBuilding2><Build level=\"1\"").is_err());
        assert!(read("<PathOfBuilding2><Build level=\"1\"/></PathOfBuilding2>").is_ok());
    }

    #[test]
    fn slots_follow_the_trade_category() {
        assert_eq!(slots_for("armour.gloves"), &["Gloves"]);
        assert_eq!(slots_for("accessory.ring"), &["Ring 1", "Ring 2", "Ring 3"]);
        assert_eq!(slots_for("weapon.crossbow"), &["Weapon 1"]);
        assert_eq!(slots_for("armour.focus"), &["Weapon 2"]);
        assert!(slots_for("jewel").is_empty());
    }

    fn priced(name: &str) -> ParsedItem {
        let text = std::fs::read_to_string(format!(
            "{}/../../fixtures/items/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        crate::parse(&text).unwrap()
    }

    #[test]
    fn gloves_compare_with_the_gloves_worn() {
        let b = read(BUILD).unwrap();
        let text = "\
Item Class: Gloves
Rarity: Rare
Kraken Hold
Cultist Gauntlets
--------
Armour: 200
Evasion Rating: 146
--------
Item Level: 81
--------
{ Prefix Modifier \"Hale\" (Tier: 3) — Life }
+90(80-99) to maximum Life
{ Suffix Modifier \"of the Seal\" (Tier: 5) — Elemental, Cold, Resistance }
+20(16-20)% to Cold Resistance
{ Suffix Modifier \"of the Squall\" (Tier: 7) — Elemental, Lightning, Resistance }
+12(11-15)% to Lightning Resistance
{ Suffix Modifier \"of the Brute\" (Tier: 6) — Attribute }
+15(13-16) to Strength
";
        let item = crate::parse(text).unwrap();
        let yours = compare(&item, &b);
        assert_eq!(yours.len(), 1);
        assert_eq!(yours[0].slot, "Gloves");
        let texts: Vec<(String, Option<String>)> = yours[0]
            .deltas
            .iter()
            .map(|d| (d.text(), d.note.clone()))
            .collect();
        assert_eq!(
            texts,
            vec![
                ("+40 armour".to_owned(), None),
                ("+30 life".to_owned(), None),
                (
                    "-30% fire res".to_owned(),
                    Some("uncaps you by 10%".to_owned())
                ),
                ("-18% cold res".to_owned(), Some("still capped".to_owned())),
                ("+12% lightning res".to_owned(), None),
                ("+15 Str".to_owned(), None),
            ]
        );
    }

    #[test]
    fn a_resistance_below_its_cap_is_never_uncapped() {
        let mut b = read(BUILD).unwrap();
        let less = |stat| Delta {
            stat,
            yours: 20.0,
            this: 5.0,
            note: None,
        };
        // The fixture's chaos res is -3%: no cap to lose.
        assert_eq!(note(&less("chaos res"), &b), None);
        // Exactly at the cap: any loss uncaps.
        b.stats.insert("FireResistOverCap".into(), 0.0);
        assert_eq!(
            note(&less("fire res"), &b).as_deref(),
            Some("uncaps you by 15%")
        );
        // Below it: nothing.
        b.stats.insert("FireResist".into(), 60.0);
        assert_eq!(note(&less("fire res"), &b), None);
    }

    #[test]
    fn a_ring_compares_with_every_ring_worn() {
        let b = read(BUILD).unwrap();
        let yours = compare(&priced("unidentified_unique_ring.txt"), &b);
        let slots: Vec<&str> = yours.iter().map(|y| y.slot.as_str()).collect();
        assert_eq!(slots, vec!["Ring 1", "Ring 2"]);
        // Nothing to compare for an item no slot takes.
        assert!(compare(&priced("currency_exalted_stack.txt"), &b).is_empty());
    }
}
