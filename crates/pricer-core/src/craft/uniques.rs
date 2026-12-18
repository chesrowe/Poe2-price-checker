//! Uniques' modifiers, for an Orb of Chance's unique: Path of Building's
//! own list (`Data/Uniques/*.lua`, read from the person's PoB install;
//! nothing of it is in the repository). Each unique is a block of text:
//!
//! ```text
//! Andvarius
//! Gold Ring
//! Variant: Pre 0.5.0
//! Variant: Current
//! Implicits: 1
//! (6-15)% increased Rarity of Items found
//! {variant:2}(50-70)% increased Rarity of Items found
//! ```
//!
//! Its current version and variant are kept (the last one listed, or the
//! "Selected Variant"); the implicits are the base's (the copy has them),
//! so only the modifiers after them are. Each `(a-b)` rolls evenly in its
//! range.

use super::session::Dice;

/// A unique's modifiers, as Path of Building lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UniqueDef {
    pub name: String,
    pub base: String,
    pub lines: Vec<LineDef>,
}

/// One modifier line: its text around each range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineDef {
    /// The text before each range, then after the last (one more than
    /// `ranges`).
    pub parts: Vec<String>,
    pub ranges: Vec<Range>,
}

/// A range in hundredths when `decimals` > 0 (`(0.5-1)`: 50 to 100, two
/// decimals at most), else whole numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub min: i64,
    pub max: i64,
    pub decimals: u8,
}

/// A line as rolled on the item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rolled {
    pub def: LineDef,
    /// One per range, in its units.
    pub values: Vec<i64>,
}

impl Range {
    fn scale(self) -> i64 {
        10i64.pow(u32::from(self.decimals))
    }

    fn show(self, v: i64) -> String {
        if self.decimals == 0 {
            v.to_string()
        } else {
            let s = format!(
                "{:.*}",
                usize::from(self.decimals),
                v as f64 / self.scale() as f64
            );
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        }
    }
}

impl LineDef {
    /// `(6-15)% increased Rarity of Items found`.
    pub fn range_text(&self) -> String {
        self.join(|r, _| format!("({}-{})", r.show(r.min), r.show(r.max)))
    }

    fn join(&self, each: impl Fn(Range, usize) -> String) -> String {
        let mut out = String::new();
        for (i, part) in self.parts.iter().enumerate() {
            out.push_str(part);
            if let Some(&r) = self.ranges.get(i) {
                out.push_str(&each(r, i));
            }
        }
        out
    }

    /// Each range rolled evenly.
    pub fn roll(&self, dice: &mut Dice) -> Rolled {
        Rolled {
            def: self.clone(),
            values: self
                .ranges
                .iter()
                .map(|r| dice.roll(r.min, r.max))
                .collect(),
        }
    }
}

impl Rolled {
    /// `11% increased Rarity of Items found`.
    pub fn text(&self) -> String {
        self.def
            .join(|r, i| r.show(self.values.get(i).copied().unwrap_or(r.max)))
    }

    /// Each roll scaled by `percent` (a Vaal Orb's 78 to 122 on a unique),
    /// past its range if it comes to that.
    pub fn scale(&mut self, percent: i64) {
        for v in &mut self.values {
            *v = (*v as f64 * percent as f64 / 100.0).round() as i64;
        }
    }
}

/// Every unique in one of Path of Building's `Data/Uniques` files.
pub fn parse_pob(text: &str) -> Vec<UniqueDef> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find("[[") {
        let after = &rest[open + 2..];
        let Some(close) = after.find("]]") else { break };
        if let Some(u) = block(&after[..close]) {
            out.push(u);
        }
        rest = &after[close + 2..];
    }
    out
}

/// The header lines Path of Building puts between the base and the mods.
const HEADERS: &[&str] = &[
    "Variant",
    "League",
    "Source",
    "Implicits",
    "Version",
    "Sockets",
    "Limited to",
    "Selected Variant",
    "Selected Alt Variant",
    "Selected Alt Variant Two",
    "Selected Alt Variant Three",
    "Has Alt Variant",
    "Has Alt Variant Two",
    "Has Alt Variant Three",
    "Radius",
    "Requires Level",
    "LevelReq",
    "Crafted",
    "Allow Duplicate Variants",
    "Grants Skill",
    "Item Level",
    "Quality",
];

fn header(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once(':')?;
    HEADERS
        .contains(&key.trim())
        .then(|| (key.trim(), value.trim()))
}

fn block(text: &str) -> Option<UniqueDef> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let name = lines.next()?.to_owned();
    let base = lines.next()?.to_owned();
    let mut variants = 0;
    let mut versions = 0;
    let mut selected = None;
    let mut implicits = 0usize;
    let mut mods: Vec<&str> = Vec::new();
    for line in lines {
        if mods.is_empty()
            && let Some((key, value)) = header(line)
        {
            match key {
                "Variant" => variants += 1,
                "Version" => versions += 1,
                "Selected Variant" => selected = value.parse::<usize>().ok(),
                "Implicits" => implicits = value.parse().unwrap_or(0),
                _ => {}
            }
            continue;
        }
        mods.push(line);
    }
    let variant = selected.unwrap_or(variants);
    let mut kept = Vec::new();
    // The implicits come first (the base's, which the copy has): the first
    // `implicits` lines as written, every variant's, are left out. Skipped
    // after the other variants' lines were dropped (until the 2026-12-18
    // audit), an implicit per variant took the first explicit with it.
    for line in mods.into_iter().skip(implicits) {
        let (tags, text) = tags(line);
        let current = |key: &str, now: usize| {
            tags.iter()
                .filter_map(|(k, v)| (*k == key).then_some(*v))
                .all(|list| list.split(',').any(|n| n.trim().parse() == Ok(now)))
        };
        if current("variant", variant) && current("version", versions) {
            kept.push(text);
        }
    }
    let lines = kept.into_iter().map(line_def).collect();
    Some(UniqueDef { name, base, lines })
}

/// A line's `{key:value}` tags (`{variant:1,2}`, `{tags:life}`), and its text.
fn tags(line: &str) -> (Vec<(&str, &str)>, &str) {
    let mut out = Vec::new();
    let mut rest = line;
    while rest.starts_with('{') {
        let Some(close) = rest.find('}') else { break };
        let inner = &rest[1..close];
        out.push(inner.split_once(':').unwrap_or((inner, "")));
        rest = &rest[close + 1..];
    }
    (out, rest)
}

/// A line's ranges: each `(a-b)`, numbers possibly negative or decimal.
fn line_def(text: &str) -> LineDef {
    let mut parts = Vec::new();
    let mut ranges = Vec::new();
    let mut current = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('(') {
        let after = &rest[open + 1..];
        let parsed = after.find(')').and_then(|close| {
            let inner = &after[..close];
            // The dash between: not a minus sign at the start of either number.
            let dash = inner
                .char_indices()
                .skip(1)
                .find(|&(i, c)| c == '-' && !inner[..i].ends_with('-'))
                .map(|(i, _)| i)?;
            let (a, b) = (&inner[..dash], &inner[dash + 1..]);
            let decimals = |s: &str| s.split_once('.').map_or(0, |(_, d)| d.len());
            let d = decimals(a).max(decimals(b)).min(2) as u8;
            let scale = 10f64.powi(i32::from(d));
            let (a, b): (f64, f64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
            Some((
                Range {
                    min: (a.min(b) * scale).round() as i64,
                    max: (a.max(b) * scale).round() as i64,
                    decimals: d,
                },
                close,
            ))
        });
        match parsed {
            Some((range, close)) => {
                current.push_str(&rest[..open]);
                parts.push(std::mem::take(&mut current));
                ranges.push(range);
                rest = &after[close + 1..];
            }
            None => {
                current.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    current.push_str(rest);
    parts.push(current);
    LineDef { parts, ranges }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RING: &str = r#"-- Item data (c) Grinding Gear Games
return {
[[
Andvarius
Gold Ring
Implicits: 1
(6-15)% increased Rarity of Items found
(50-70)% increased Rarity of Items found
{tags:attribute}+10 to Dexterity
{tags:fire,cold,lightning}-20% to all Elemental Resistances
]],[[
Blackflame
Amethyst Ring
Variant: Pre 0.5.0
Variant: Current
Implicits: 1
{tags:chaos}+(7-13)% to Chaos Resistance
{tags:fire}Ignite you inflict deals Chaos Damage instead of Fire Damage
{variant:1}{tags:fire}50% increased Ignite Magnitude
{variant:2}{tags:fire}(80-100)% increased Ignite Magnitude
]],[[
Ice Ring
Sapphire Ring
Version: Pre 0.5.0
Version: Current
Ice Crystals have (-3-3)% reduced maximum Life
Leeches (0.5-1.25)% of damage as Life
{version:1}Old line
]],
}"#;

    /// Audit (2026-12-18): the implicits were skipped after the other
    /// variants' lines were dropped, so with an implicit per variant the
    /// first explicit went too.
    #[test]
    fn variant_implicits_dont_take_an_explicit_with_them() {
        let text = "return {\n[[\nTwo Faces\nGold Ring\nVariant: Old\nVariant: New\nImplicits: 2\n\
            {variant:1}(6-15)% increased Rarity of Items found\n\
            {variant:2}(10-20)% increased Rarity of Items found\n\
            +10 to Dexterity\n+10 to Strength\n]],\n}";
        let u = parse_pob(text);
        let texts: Vec<String> = u[0].lines.iter().map(LineDef::range_text).collect();
        assert_eq!(texts, ["+10 to Dexterity", "+10 to Strength"]);
    }

    #[test]
    fn the_current_variants_mods_after_the_implicits_are_read() {
        let u = parse_pob(RING);
        assert_eq!(u.len(), 3);
        assert_eq!(
            (u[0].name.as_str(), u[0].base.as_str()),
            ("Andvarius", "Gold Ring")
        );
        let texts = |d: &UniqueDef| d.lines.iter().map(LineDef::range_text).collect::<Vec<_>>();
        assert_eq!(
            texts(&u[0]),
            [
                "(50-70)% increased Rarity of Items found",
                "+10 to Dexterity",
                "-20% to all Elemental Resistances"
            ]
        );
        assert_eq!(
            texts(&u[1]),
            [
                "Ignite you inflict deals Chaos Damage instead of Fire Damage",
                "(80-100)% increased Ignite Magnitude"
            ]
        );
        assert_eq!(
            texts(&u[2]),
            [
                "Ice Crystals have (-3-3)% reduced maximum Life",
                "Leeches (0.5-1.25)% of damage as Life"
            ]
        );
    }

    #[test]
    fn rolls_stay_in_range_and_a_vaal_orb_scales_them() {
        let u = parse_pob(RING);
        let mut dice = Dice::new(3);
        for _ in 0..50 {
            let r = u[2].lines[1].roll(&mut dice);
            assert!((50..=125).contains(&r.values[0]));
        }
        let mut r = Rolled {
            def: u[0].lines[0].clone(),
            values: vec![60],
        };
        assert_eq!(r.text(), "60% increased Rarity of Items found");
        r.scale(122);
        assert_eq!(r.text(), "73% increased Rarity of Items found");
        let leech = Rolled {
            def: u[2].lines[1].clone(),
            values: vec![75],
        };
        assert_eq!(leech.text(), "Leeches 0.75% of damage as Life");
    }
}
