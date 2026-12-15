//! Turning the game's advanced copy (Ctrl+Alt+C) into a [`ParsedItem`].
//!
//! The text is split into sections at `--------` lines. The first names the
//! item; each of the others is a modifier section (a `{ ... }` header, or lines
//! all marked `(rune)`, `(enchant)`...), a property section (at least one line
//! the parser knows) or prose, kept as it is. Nothing unknown fails the parse:
//! a line the parser expected to understand and didn't goes to
//! `unparsed_lines`. Follows Exiled Exchange 2's `Parser.ts` where the spec is
//! silent.

use std::sync::LazyLock;

use regex::Regex;

use crate::item::*;
use crate::items;
use crate::numbers::take_rolls;

/// Why some text could not be read as an item at all.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("not an item: the text does not start with `Item Class:` or `Rarity:`")]
    NotAnItem,
    #[error("the item has no `Rarity:` line")]
    NoRarity,
    #[error("the item has no name")]
    NoName,
}

const SECTION_BREAK: &str = "--------";
const CANNOT_USE: &str = "You cannot use this item. Its stats will be ignored";
const UNSCALABLE: &str = " — Unscalable Value";

/// Line endings that mark a mod's kind, as `parseModType` reads them.
const KIND_MARKS: &[(&str, ModKind)] = &[
    (" (implicit)", ModKind::Implicit),
    (" (enchant)", ModKind::Enchant),
    (" (rune)", ModKind::Rune),
    (" (added rune)", ModKind::Rune),
    (" (fractured)", ModKind::Fractured),
    (" (crafted)", ModKind::Crafted),
    (" (desecrated)", ModKind::Desecrated),
];

/// `Name: value` keys the parser has no field for but knows belong to an item's
/// properties: they make a section a property section.
const KNOWN_OTHER_KEYS: &[&str] = &[
    "Revives Available",
    "Pack Size",
    "Magic Monsters",
    "Rare Monsters",
    "Waystone Drop Chance",
    "Item Rarity",
    "Monster Rarity",
    "Monster Effectiveness",
    "Reservation",
    "Cost",
    "Cast Time",
    "Cooldown Time",
    "Limit",
    "Runic Ward",
    "Deflection Rating",
    "Number of Trials",
];

/// Parses an item's clipboard text. Pure: no I/O.
pub fn parse(text: &str) -> Result<ParsedItem, ParseError> {
    // Gem icons in copied text; a file saved with a BOM (Notepad can).
    let text = text.trim_start_matches('\u{feff}').replace('\u{200b}', "");
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .skip_while(|l| l.trim().is_empty())
        .collect();
    match lines.first() {
        Some(first) if first.starts_with("Item Class: ") || first.starts_with("Rarity: ") => {}
        _ => return Err(ParseError::NotAnItem),
    }
    let mut sections = split_sections(&lines);

    let mut item = ParsedItem {
        class: None,
        rarity: Rarity::Other(String::new()),
        name: String::new(),
        base_type: None,
        item_level: None,
        stack_size: None,
        quality: None,
        flags: Flags::default(),
        unidentified_tier: None,
        properties: Properties::default(),
        requirements: Requirements::default(),
        mods: Vec::new(),
        granted_skills: Vec::new(),
        note: None,
        text_sections: Vec::new(),
        unparsed_lines: Vec::new(),
        copied: text.trim().to_owned(),
    };

    // "You cannot use this item" splits the name plate in two.
    if let Some(at) = sections[0].iter().position(|l| *l == CANNOT_USE) {
        sections[0].remove(at);
        item.flags.cannot_use = true;
        if sections.len() > 1 {
            let rest = sections.remove(1);
            sections[0].extend(rest);
        }
    }

    let mut rarity = None;
    let mut names = Vec::new();
    for line in &sections[0] {
        if let Some(class) = line.strip_prefix("Item Class: ") {
            item.class = Some(class.to_owned());
        } else if let Some(r) = line.strip_prefix("Rarity: ") {
            rarity = Some(Rarity::from_text(r));
        } else {
            names.push(*line);
        }
    }
    item.rarity = rarity.ok_or(ParseError::NoRarity)?;

    for (i, section) in sections.iter().enumerate().skip(1) {
        if is_mod_section(section) {
            parse_mods(section, &mut item);
        } else {
            let first_after_name = i == 1;
            parse_properties(section, first_after_name, &mut item);
        }
    }

    resolve_names(&names, &mut item)?;
    Ok(item)
}

/// Splits lines into sections at `--------`, trimming blank lines at each
/// section's ends and dropping sections left empty. Never empty: the first
/// line is the name plate's.
fn split_sections<'a>(lines: &[&'a str]) -> Vec<Vec<&'a str>> {
    lines
        .split(|l| *l == SECTION_BREAK)
        .map(|section| {
            let start = section
                .iter()
                .position(|l| !l.trim().is_empty())
                .unwrap_or(section.len());
            let end = section
                .iter()
                .rposition(|l| !l.trim().is_empty())
                .map_or(start, |e| e + 1);
            section[start..end].to_vec()
        })
        .filter(|section| !section.is_empty())
        .collect()
}

// ---------------------------------------------------------------- names

fn resolve_names(names: &[&str], item: &mut ParsedItem) -> Result<(), ParseError> {
    let index = items::index();
    match names {
        [] => return Err(ParseError::NoName),
        [name, base, rest @ ..] => {
            item.name = (*name).to_owned();
            item.base_type = Some((*base).to_owned());
            item.unparsed_lines
                .extend(rest.iter().map(|l| (*l).to_owned()));
        }
        [line] => {
            item.name = (*line).to_owned();
            item.base_type = Some(match item.rarity {
                // A magic name wraps its base in affixes; a normal one may say
                // "Superior"; an unidentified rare or unique shows only its base.
                Rarity::Magic | Rarity::Normal | Rarity::Rare | Rarity::Unique => index
                    .base(line)
                    .or_else(|| index.longest_base_in(line))
                    .map_or_else(|| (*line).to_owned(), |b| b.name.clone()),
                _ => (*line).to_owned(),
            });
        }
    }
    if item.properties.waystone_tier.is_none()
        && let Some(base) = &item.base_type
    {
        item.properties.waystone_tier = tier_in_name(base);
    }
    Ok(())
}

/// The tier in a waystone's base type, `Waystone (Tier 14)`.
fn tier_in_name(base: &str) -> Option<u32> {
    base.strip_prefix("Waystone (Tier ")?
        .strip_suffix(')')?
        .parse()
        .ok()
}

// ---------------------------------------------------------------- modifiers

fn is_mod_header(line: &str) -> bool {
    line.starts_with('{') && line.ends_with('}')
}

/// Reminder text: a whole line in parentheses.
fn is_reminder(line: &str) -> bool {
    let line = line.trim();
    line.starts_with('(') && line.ends_with(')')
}

fn is_mod_section(section: &[&str]) -> bool {
    let mut content = section
        .iter()
        .filter(|l| !l.trim().is_empty() && !is_reminder(l));
    match content.next() {
        Some(first) if is_mod_header(first) => true,
        // Any line marked `(rune)`, `(enchant)`...: the unmarked ones are then
        // reported rather than hidden away as prose.
        Some(first) => std::iter::once(first)
            .chain(content)
            .any(|l| strip_marks(l).kind.is_some()),
        None => false,
    }
}

/// A mod line with its markers taken off its end.
struct Marked<'a> {
    text: &'a str,
    kind: Option<ModKind>,
    unscalable: bool,
    augmented: bool,
}

fn strip_marks(line: &str) -> Marked<'_> {
    let mut marked = Marked {
        text: line,
        kind: None,
        unscalable: false,
        augmented: false,
    };
    loop {
        if let Some(rest) = marked.text.strip_suffix(UNSCALABLE) {
            marked.text = rest;
            marked.unscalable = true;
        } else if let Some(rest) = marked.text.strip_suffix(" (augmented)") {
            marked.text = rest;
            marked.augmented = true;
        } else if let Some((rest, kind)) = KIND_MARKS
            .iter()
            .find_map(|(mark, kind)| marked.text.strip_suffix(mark).map(|r| (r, *kind)))
        {
            marked.text = rest;
            marked.kind.get_or_insert(kind);
        } else {
            return marked;
        }
    }
}

fn parse_mods(section: &[&str], item: &mut ParsedItem) {
    // Whether the mod being filled came from a header, or is a run of marked lines.
    let mut current: Option<(ParsedMod, bool)> = None;
    // Reminder text may run over several lines: `(Bleeding deals ...` to `...)`.
    let mut in_reminder = false;
    for line in section {
        let trimmed = line.trim();
        if in_reminder {
            in_reminder = !trimmed.ends_with(')');
            continue;
        }
        if trimmed.starts_with('(') && !trimmed.ends_with(')') {
            in_reminder = true;
            continue;
        }
        if trimmed.is_empty() || is_reminder(line) {
            continue;
        }
        if is_mod_header(line) {
            item.mods.extend(current.take().map(|(m, _)| m));
            let (header, known) = parse_mod_header(line);
            if !known {
                item.unparsed_lines.push((*line).to_owned());
            }
            current = Some((header, true));
            continue;
        }
        let marked = strip_marks(line);
        let (text, rolls) = take_rolls(marked.text);
        let mod_line = ModLine {
            text,
            rolls,
            unscalable: marked.unscalable,
            augmented: marked.augmented,
        };
        match (&mut current, marked.kind) {
            // Under a header, a line's mark can only say more: an explicit
            // mod with a `(fractured)` line is a fractured mod.
            (Some((m, true)), mark) => {
                if let Some(kind) = mark
                    && m.kind == ModKind::Explicit
                {
                    m.kind = kind;
                }
                m.lines.push(mod_line);
            }
            (Some((m, false)), Some(kind)) if m.kind == kind => m.lines.push(mod_line),
            (_, Some(kind)) => {
                item.mods.extend(current.take().map(|(m, _)| m));
                current = Some((new_mod(kind, vec![mod_line]), false));
            }
            (_, None) => item.unparsed_lines.push((*line).to_owned()),
        }
    }
    item.mods.extend(current.map(|(m, _)| m));
}

fn new_mod(kind: ModKind, lines: Vec<ModLine>) -> ParsedMod {
    ParsedMod {
        kind,
        affix: None,
        name: None,
        tier: None,
        rank: None,
        tags: Vec::new(),
        unique: false,
        from_corruption: false,
        lines,
    }
}

static MOD_INFO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^(?<kind>[^"]+?)(?:\s+"(?<name>[^"]*)")?(?:\s*\(Tier: (?<tier>\d+)\))?(?:\s*\(Rank: (?<rank>\d+)\))?$"#).unwrap()
});
static ROLL_INCREASE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^.*% Increased$").unwrap());

/// Reads `{ Prefix Modifier "Name" (Tier: N) — tags }`. The flag says whether
/// the kind of modifier was one the parser knows.
fn parse_mod_header(line: &str) -> (ParsedMod, bool) {
    let inner = line[1..line.len() - 1].trim();
    let mut parts = inner.split('—').map(str::trim);
    let info = parts.next().unwrap_or_default();
    let tags = parts
        .find(|p| !ROLL_INCREASE.is_match(p))
        .map(|p| p.split(", ").map(str::to_owned).collect())
        .unwrap_or_default();

    let mut m = new_mod(ModKind::Explicit, Vec::new());
    m.tags = tags;
    let Some(caps) = MOD_INFO.captures(info) else {
        return (m, false);
    };
    m.name = caps
        .name("name")
        .map(|n| n.as_str().to_owned())
        .filter(|n| !n.is_empty());
    m.tier = caps.name("tier").and_then(|t| t.as_str().parse().ok());
    m.rank = caps.name("rank").and_then(|r| r.as_str().parse().ok());

    let mut words = caps["kind"].trim();
    let fractured = strip_word(&mut words, "Fractured ");
    let desecrated = strip_word(&mut words, "Desecrated ");
    let crafted = !desecrated && strip_word(&mut words, "Crafted ");
    let known = match words {
        "Prefix Modifier" => {
            m.affix = Some(Affix::Prefix);
            true
        }
        "Suffix Modifier" => {
            m.affix = Some(Affix::Suffix);
            true
        }
        "Implicit Modifier" => {
            m.kind = ModKind::Implicit;
            true
        }
        "Unique Modifier" | "Vaal Unique Modifier" => {
            m.unique = true;
            true
        }
        "Corruption Enhancement" => {
            m.kind = ModKind::Enchant;
            m.from_corruption = true;
            true
        }
        "Enhancement" => {
            m.kind = ModKind::Enchant;
            true
        }
        _ => false,
    };
    // Fractured outranks desecrated and crafted, as in EE2.
    if fractured {
        m.kind = ModKind::Fractured;
    } else if desecrated {
        m.kind = ModKind::Desecrated;
    } else if crafted {
        m.kind = ModKind::Crafted;
    }
    (m, known)
}

fn strip_word(words: &mut &str, prefix: &str) -> bool {
    match words.strip_prefix(prefix) {
        Some(rest) => {
            *words = rest;
            true
        }
        None => false,
    }
}

// ---------------------------------------------------------------- properties

/// What one line of a non-mod section says.
enum Line {
    /// A line the parser knows, applied to the item.
    Known(Prop),
    /// A flask's or charm's effect line.
    Effect(String),
    /// Some other `Name: value`.
    Other(Property),
    Unknown,
}

enum Prop {
    ItemLevel(u32),
    StackSize(StackSize),
    Quality(Quality),
    WaystoneTier(u32),
    Sockets(String),
    Armour(u32),
    Evasion(u32),
    EnergyShield(u32),
    BlockChance(f64),
    Spirit(u32),
    CharmSlots(u32),
    PhysicalDamage(DamageRange),
    ElementalDamage(Vec<ElementalDamage>),
    ChaosDamage(DamageRange),
    CriticalHitChance(f64),
    AttacksPerSecond(f64),
    ReloadTime(f64),
    Requires(Requirements),
    GemLevel(u32),
    AreaLevel(u32),
    GrantsSkill(String),
    Note(String),
    Flag(fn(&mut Flags)),
    Unidentified(Option<u32>),
    KnownOther(Property),
}

fn parse_properties(section: &[&str], first_after_name: bool, item: &mut ParsedItem) {
    let mut lines = section;
    // A gem's first section opens with its tags: `Buff, Persistent, Trigger`.
    let gem_tags = (item.rarity == Rarity::Gem && first_after_name)
        .then(|| lines.first().filter(|l| !l.contains(": ")))
        .flatten()
        .map(|l| l.split(", ").map(str::to_owned).collect::<Vec<_>>());

    if gem_tags.is_some() {
        lines = &lines[1..];
    }
    let read: Vec<Line> = lines.iter().map(|l| read_line(l)).collect();
    let is_properties = gem_tags.is_some()
        || read
            .iter()
            .any(|l| matches!(l, Line::Known(_) | Line::Effect(_)));
    if !is_properties {
        item.text_sections.push(section.join("\n"));
        return;
    }
    if let Some(tags) = gem_tags {
        item.properties.gem_tags = tags;
    }
    let has_effects = read.iter().any(|l| matches!(l, Line::Effect(_)));
    for (line, read) in lines.iter().zip(read) {
        match read {
            Line::Known(prop) => apply(prop, item),
            Line::Effect(text) => item.properties.effects.push(text),
            Line::Other(p) => item.properties.other.push(p),
            // Free text beside a flask's or charm's effects is one of them.
            Line::Unknown if has_effects => item.properties.effects.push(clean(line)),
            Line::Unknown => item.unparsed_lines.push((*line).to_owned()),
        }
    }
}

fn apply(prop: Prop, item: &mut ParsedItem) {
    let p = &mut item.properties;
    match prop {
        Prop::ItemLevel(n) => item.item_level = Some(n),
        Prop::StackSize(s) => item.stack_size = Some(s),
        Prop::Quality(q) => item.quality = Some(q),
        Prop::WaystoneTier(n) => p.waystone_tier = Some(n),
        Prop::Sockets(s) => {
            let runes = s.split_whitespace().filter(|t| *t == "S").count() as u32;
            p.rune_sockets = (runes > 0).then_some(runes);
            p.sockets = Some(s);
        }
        Prop::Armour(n) => p.armour = Some(n),
        Prop::Evasion(n) => p.evasion = Some(n),
        Prop::EnergyShield(n) => p.energy_shield = Some(n),
        Prop::BlockChance(n) => p.block_chance = Some(n),
        Prop::Spirit(n) => p.spirit = Some(n),
        Prop::CharmSlots(n) => p.charm_slots = Some(n),
        Prop::PhysicalDamage(d) => p.physical_damage = Some(d),
        Prop::ElementalDamage(d) => p.elemental_damage.extend(d),
        Prop::ChaosDamage(d) => p.chaos_damage = Some(d),
        Prop::CriticalHitChance(n) => p.critical_hit_chance = Some(n),
        Prop::AttacksPerSecond(n) => p.attacks_per_second = Some(n),
        Prop::ReloadTime(n) => p.reload_time = Some(n),
        Prop::Requires(r) => {
            let req = &mut item.requirements;
            req.level = r.level.or(req.level);
            req.str = r.str.or(req.str);
            req.dex = r.dex.or(req.dex);
            req.int = r.int.or(req.int);
            req.other.extend(r.other);
        }
        Prop::GemLevel(n) => p.gem_level = Some(n),
        Prop::AreaLevel(n) => p.area_level = Some(n),
        Prop::GrantsSkill(s) => item.granted_skills.push(s),
        Prop::Note(s) => item.note = Some(s),
        Prop::Flag(set) => set(&mut item.flags),
        Prop::Unidentified(tier) => {
            item.flags.unidentified = true;
            item.unidentified_tier = tier;
        }
        Prop::KnownOther(prop) => p.other.push(prop),
    }
}

static EFFECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:Lasts [\d.]+ Seconds?|Consumes \d+ of \d+ Charges on use|Currently has \d+ Charges?|Recovers \d+ (?:Life|Mana)(?: and \d+ (?:Life|Mana))? over [\d.]+ Seconds?)$",
    )
    .unwrap()
});
static KEY_VALUE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?<key>[A-Z][^:]{0,40}): (?<value>.+)$").unwrap());
static QUALITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Quality(?: \((?<what>[^)]+)\))?$").unwrap());
static UNIDENTIFIED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Unidentified(?: \(Tier (?<tier>\d+)\))?$").unwrap());

/// A property line without its `(augmented)` and `(unmet)` markers.
fn clean(line: &str) -> String {
    line.replace(" (augmented)", "").replace(" (unmet)", "")
}

fn read_line(line: &str) -> Line {
    let flag = |set: fn(&mut Flags)| Line::Known(Prop::Flag(set));
    match line {
        "Corrupted" => return flag(|f| f.corrupted = true),
        "Twice Corrupted" => {
            return flag(|f| {
                f.corrupted = true;
                f.twice_corrupted = true;
            });
        }
        "Mirrored" => return flag(|f| f.mirrored = true),
        "Sanctified" => return flag(|f| f.sanctified = true),
        "Fractured Item" => return flag(|f| f.fractured = true),
        "Unmodifiable" => return flag(|f| f.unmodifiable = true),
        _ => {}
    }
    if let Some(caps) = UNIDENTIFIED.captures(line) {
        return Line::Known(Prop::Unidentified(
            caps.name("tier").and_then(|t| t.as_str().parse().ok()),
        ));
    }
    let cleaned = clean(line);
    if EFFECT.is_match(&cleaned) {
        return Line::Effect(cleaned);
    }
    let Some(caps) = KEY_VALUE.captures(&cleaned) else {
        return Line::Unknown;
    };
    let (key, value) = (&caps["key"], caps["value"].trim());
    let prop = match key {
        "Item Level" => int(value).map(Prop::ItemLevel),
        "Stack Size" => stack_size(value).map(Prop::StackSize),
        "Waystone Tier" | "Map Tier" => int(value).map(Prop::WaystoneTier),
        "Sockets" => Some(Prop::Sockets(value.to_owned())),
        "Armour" => int(value).map(Prop::Armour),
        "Evasion Rating" => int(value).map(Prop::Evasion),
        "Energy Shield" => int(value).map(Prop::EnergyShield),
        "Block chance" | "Block Chance" => decimal(value).map(Prop::BlockChance),
        "Spirit" => int(value).map(Prop::Spirit),
        "Charm Slots" => int(value).map(Prop::CharmSlots),
        "Physical Damage" => damage(value).map(Prop::PhysicalDamage),
        "Chaos Damage" => damage(value).map(Prop::ChaosDamage),
        "Elemental Damage" => elemental(value, None).map(Prop::ElementalDamage),
        "Fire Damage" => elemental(value, Some(Element::Fire)).map(Prop::ElementalDamage),
        "Cold Damage" => elemental(value, Some(Element::Cold)).map(Prop::ElementalDamage),
        "Lightning Damage" => elemental(value, Some(Element::Lightning)).map(Prop::ElementalDamage),
        "Critical Hit Chance" => decimal(value).map(Prop::CriticalHitChance),
        "Attacks per Second" => decimal(value).map(Prop::AttacksPerSecond),
        "Reload Time" => decimal(value).map(Prop::ReloadTime),
        "Requires" => Some(Prop::Requires(requirements(value))),
        "Level" => int(value).map(Prop::GemLevel),
        "Area Level" => int(value).map(Prop::AreaLevel),
        "Grants Skill" => Some(Prop::GrantsSkill(value.to_owned())),
        "Note" => Some(Prop::Note(value.to_owned())),
        _ if KNOWN_OTHER_KEYS.contains(&key) => Some(Prop::KnownOther(Property {
            name: key.to_owned(),
            value: value.to_owned(),
        })),
        _ => QUALITY.captures(key).and_then(|q| {
            let value = int(value)?;
            Some(Prop::Quality(Quality {
                value,
                applies_to: q.name("what").map(|w| w.as_str().to_owned()),
            }))
        }),
    };
    match prop {
        Some(prop) => Line::Known(prop),
        None => Line::Other(Property {
            name: key.to_owned(),
            value: value.to_owned(),
        }),
    }
}

/// A whole number, allowing `+`, `%` and thousands separators: `+20%`, `1,234`.
fn int(text: &str) -> Option<u32> {
    text.trim()
        .trim_start_matches('+')
        .trim_end_matches('%')
        .replace(',', "")
        .parse()
        .ok()
}

/// A decimal, allowing `+`, `%` and a trailing `s`: `5.00%`, `10.00s`.
fn decimal(text: &str) -> Option<f64> {
    text.trim()
        .trim_start_matches('+')
        .trim_end_matches(['%', 's'])
        .replace(',', "")
        .parse()
        .ok()
}

fn stack_size(text: &str) -> Option<StackSize> {
    let (value, max) = text.split_once('/')?;
    Some(StackSize {
        value: int(value)?,
        max: int(max)?,
    })
}

fn damage(text: &str) -> Option<DamageRange> {
    let (min, max) = text.split_once('-')?;
    Some(DamageRange {
        min: int(min)?,
        max: int(max)?,
    })
}

/// `27-36 (fire), 9-13 (cold)`, or `10-273 (lightning)` under a named element.
fn elemental(text: &str, element: Option<Element>) -> Option<Vec<ElementalDamage>> {
    text.split(", ")
        .map(|part| {
            let (range, named) = match part.split_once(" (") {
                Some((range, rest)) => (range, rest.strip_suffix(')')),
                None => (part, None),
            };
            let element = match named {
                Some("fire") => Element::Fire,
                Some("cold") => Element::Cold,
                Some("lightning") => Element::Lightning,
                _ => element?,
            };
            let d = damage(range)?;
            Some(ElementalDamage {
                element,
                min: d.min,
                max: d.max,
            })
        })
        .collect()
}

/// `Level 51, 103 Dex`, `113 Intelligence`, or a gem's `Spear, Bow, Crossbow`.
fn requirements(text: &str) -> Requirements {
    let mut req = Requirements::default();
    for part in text.split(", ").map(str::trim) {
        if let Some(level) = part.strip_prefix("Level ").and_then(int) {
            req.level = Some(level);
            continue;
        }
        let attribute = part
            .split_once(' ')
            .and_then(|(n, attr)| Some((int(n)?, attr)));
        match attribute {
            Some((n, "Str" | "Strength")) => req.str = Some(n),
            Some((n, "Dex" | "Dexterity")) => req.dex = Some(n),
            Some((n, "Int" | "Intelligence")) => req.int = Some(n),
            _ => req.other.push(part.to_owned()),
        }
    }
    req
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: &str) -> ParsedItem {
        parse(text).unwrap()
    }

    #[test]
    fn text_that_is_not_an_item_is_refused() {
        assert_eq!(parse(""), Err(ParseError::NotAnItem));
        assert_eq!(parse("hello\nworld"), Err(ParseError::NotAnItem));
        assert_eq!(
            parse("Item Class: Bows\n--------\nItem Level: 3"),
            Err(ParseError::NoRarity)
        );
        assert_eq!(
            parse("Item Class: Bows\nRarity: Rare"),
            Err(ParseError::NoName)
        );
    }

    #[test]
    fn crlf_zero_width_spaces_and_leading_blank_lines() {
        let i = item(
            "\r\nItem Class: Stackable Currency\r\nRarity: Currency\r\nExalted\u{200b} Orb\r\n--------\r\nStack Size: 1,234/5,000\r\n",
        );
        assert_eq!(i.name, "Exalted Orb");
        assert_eq!(
            i.stack_size,
            Some(StackSize {
                value: 1234,
                max: 5000
            })
        );
        assert!(i.unparsed_lines.is_empty());
    }

    #[test]
    fn a_magic_name_resolves_to_its_base() {
        let i =
            item("Item Class: Two Hand Maces\nRarity: Magic\nCrackling Temple Maul of the Brute");
        assert_eq!(i.base_type.as_deref(), Some("Temple Maul"));
        assert_eq!(i.name, "Crackling Temple Maul of the Brute");
    }

    #[test]
    fn requirements_in_every_form() {
        assert_eq!(
            requirements("Level 75, 67 Str, 67 Int"),
            Requirements {
                level: Some(75),
                str: Some(67),
                int: Some(67),
                ..Default::default()
            }
        );
        assert_eq!(
            requirements("113 Intelligence"),
            Requirements {
                int: Some(113),
                ..Default::default()
            }
        );
        assert_eq!(requirements("Spear, Bow").other, ["Spear", "Bow"]);
        let i = item("Rarity: Rare\nX\nRider Bow\n--------\nRequires: Level 51, 103 (unmet) Dex");
        assert_eq!(i.requirements.dex, Some(103));
    }

    #[test]
    fn mod_headers() {
        let (m, known) = parse_mod_header(
            r#"{ Fractured Desecrated Suffix Modifier "of Ice" (Tier: 2) — Elemental, Cold }"#,
        );
        assert!(known);
        assert_eq!(
            (m.kind, m.affix, m.name.as_deref(), m.tier),
            (
                ModKind::Fractured,
                Some(Affix::Suffix),
                Some("of Ice"),
                Some(2)
            )
        );
        assert_eq!(m.tags, ["Elemental", "Cold"]);
        let (m, _) = parse_mod_header("{ Corruption Enhancement — Resistance }");
        assert_eq!((m.kind, m.from_corruption), (ModKind::Enchant, true));
        let (m, _) = parse_mod_header(r#"{ Crafted Prefix Modifier "Cruel" — 20% Increased }"#);
        assert_eq!((m.kind, m.tags.len()), (ModKind::Crafted, 0));
        let (_, known) = parse_mod_header("{ Mystery Modifier }");
        assert!(!known);
    }

    #[test]
    fn an_unknown_header_is_reported_but_its_lines_are_kept() {
        let i = item("Rarity: Rare\nX\nRider Bow\n--------\n{ Mystery Modifier }\n+5 to Strength");
        assert_eq!(i.unparsed_lines, ["{ Mystery Modifier }"]);
        assert_eq!(i.mods[0].lines[0].text, "+5 to Strength");
    }

    #[test]
    fn marked_lines_without_headers_group_by_kind() {
        let i = item(
            "Rarity: Rare\nX\nRider Bow\n--------\n18% increased Physical Damage (rune)\nGain 30 Mana per enemy killed (rune)\n10% increased Speed (enchant)",
        );
        let kinds: Vec<_> = i.mods.iter().map(|m| (m.kind, m.lines.len())).collect();
        assert_eq!(kinds, [(ModKind::Rune, 2), (ModKind::Enchant, 1)]);
    }

    #[test]
    fn reminder_text_is_skipped_and_unmarked_lines_are_reported() {
        let i = item(
            "Rarity: Rare\nX\nRider Bow\n--------\n{ Implicit Modifier }\n(This is a reminder)\n+5 to Strength",
        );
        assert_eq!(i.mods[0].lines.len(), 1);
        let i = item(
            "Rarity: Rare\nX\nRider Bow\n--------\n10% increased Speed (enchant)\nan unmarked line",
        );
        assert_eq!(i.text_sections.len(), 0);
        assert_eq!(i.unparsed_lines, ["an unmarked line"]);
    }

    #[test]
    fn reminder_text_over_several_lines_is_skipped() {
        let i = item(
            "Rarity: Rare\nX\nRider Bow\n--------\n{ Implicit Modifier }\n+5 to Strength\n(Strength grants\nsomething)\n+6 to Dexterity",
        );
        let texts: Vec<_> = i.mods[0].lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["+5 to Strength", "+6 to Dexterity"]);
        assert!(i.unparsed_lines.is_empty());
    }

    #[test]
    fn a_prose_section_is_text_and_an_odd_line_among_properties_is_unparsed() {
        let i = item(
            "Rarity: Normal\nRider Bow\n--------\nItem Level: 4\nA strange line\n--------\nJust some words.",
        );
        assert_eq!(i.text_sections, ["Just some words."]);
        assert_eq!(i.unparsed_lines, ["A strange line"]);
    }
}
