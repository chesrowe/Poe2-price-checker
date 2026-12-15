//! The game's stat descriptions (`Metadata/StatDescriptions/*.csd`): how a
//! mod's stats become the lines its tooltip shows. Only the English text is
//! read. A description names one or more stats and lists variants, each
//! with a condition per stat, the text, and the handlers that change a
//! value before it is shown:
//!
//! ```text
//! description
//!     1 attack_speed_+%
//!     2
//!         1|# "{0}% increased [Attack] Speed"
//!         #|-1 "{0}% reduced [Attack] Speed" negate 1
//!     lang "German"
//! ```
//!
//! `[Attack]` shows as `Attack`, `[Physical|Physical]` as its second part.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// One description: the stats it shows together, and its variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Description {
    pub stats: Vec<String>,
    pub variants: Vec<Variant>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Variant {
    /// A condition per stat, in the description's order.
    pub conds: Vec<Cond>,
    /// The text, markup and all.
    pub text: String,
    /// Handlers and the stat (from 1) each applies to.
    pub handlers: Vec<(String, usize)>,
}

/// A variant's condition on one stat's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cond {
    /// `#`.
    Any,
    /// `a|b`, `a|#`, `#|b` or `a`.
    Range(Option<i64>, Option<i64>),
    /// `!a`.
    Not(i64),
}

impl Cond {
    fn parse(token: &str) -> Option<Cond> {
        if token == "#" {
            return Some(Cond::Any);
        }
        if let Some(n) = token.strip_prefix('!') {
            return n.parse().ok().map(Cond::Not);
        }
        let bound = |s: &str| -> Option<Option<i64>> {
            if s == "#" {
                Some(None)
            } else {
                s.parse().ok().map(Some)
            }
        };
        match token.split_once('|') {
            Some((a, b)) => Some(Cond::Range(bound(a)?, bound(b)?)),
            None => token.parse().ok().map(|n| Cond::Range(Some(n), Some(n))),
        }
    }

    pub fn holds(self, v: i64) -> bool {
        match self {
            Cond::Any => true,
            Cond::Range(lo, hi) => lo.is_none_or(|lo| v >= lo) && hi.is_none_or(|hi| v <= hi),
            Cond::Not(n) => v != n,
        }
    }
}

/// Reads every English description of a `.csd` file's text. Descriptions
/// whose stats `keep` refuses are skipped (the full file has 11,000).
pub fn parse(text: &str, keep: impl Fn(&str) -> bool) -> Vec<Description> {
    let mut out = Vec::new();
    let mut lines = text.lines().map(|l| l.trim_end_matches('\r')).peekable();
    while let Some(line) = lines.next() {
        if !line.starts_with("description") {
            continue;
        }
        let Some(header) = lines.next() else { break };
        let mut words = header.split_whitespace();
        let count: usize = words.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        let stats: Vec<String> = words.map(str::to_owned).collect();
        if stats.len() != count || count == 0 {
            continue;
        }
        let Some(n) = lines.next().and_then(|l| l.trim().parse::<usize>().ok()) else {
            continue;
        };
        let mut variants = Vec::with_capacity(n);
        for _ in 0..n {
            let Some(line) = lines.next() else { break };
            if let Some(v) = parse_variant(line.trim(), count) {
                variants.push(v);
            }
        }
        if stats.iter().any(|s| keep(s)) {
            out.push(Description { stats, variants });
        }
    }
    out
}

fn parse_variant(line: &str, count: usize) -> Option<Variant> {
    let open = line.find('"')?;
    let close = line.rfind('"')?;
    if close <= open {
        return None;
    }
    let conds = line[..open]
        .split_whitespace()
        .map(Cond::parse)
        .collect::<Option<Vec<_>>>()?;
    if conds.len() != count {
        return None;
    }
    let text = line[open + 1..close].to_owned();
    let mut handlers = Vec::new();
    let mut rest = line[close + 1..].split_whitespace().peekable();
    while let Some(word) = rest.next() {
        // A handler names the stat it changes; markers (canonical_line) don't.
        if let Some(stat) = rest.peek().and_then(|n| n.parse::<usize>().ok()) {
            rest.next();
            handlers.push((word.to_owned(), stat));
        }
    }
    Some(Variant {
        conds,
        text,
        handlers,
    })
}

/// A stat's value on a mod: one number, or a range a roll falls in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Value {
    pub min: i64,
    pub max: i64,
}

impl Value {
    pub fn fixed(v: i64) -> Value {
        Value { min: v, max: v }
    }
}

/// Why a stat can't be shown exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unshown {
    /// No description names the stat.
    NoDescription(String),
    /// A handler this code doesn't know.
    Handler(String),
}

/// All the descriptions, found by stat.
#[derive(Debug, Clone, Default)]
pub struct Descriptions {
    list: Vec<Description>,
    by_stat: HashMap<String, usize>,
}

impl Descriptions {
    pub fn new(list: Vec<Description>) -> Descriptions {
        let mut by_stat = HashMap::new();
        for (i, d) in list.iter().enumerate() {
            for s in &d.stats {
                by_stat.entry(s.clone()).or_insert(i);
            }
        }
        Descriptions { list, by_stat }
    }

    pub fn list(&self) -> &[Description] {
        &self.list
    }

    /// The lines a set of stats shows (a mod's), in the order their
    /// descriptions come, and what couldn't be shown. A stat that no
    /// description names is reported, not guessed.
    pub fn lines(&self, stats: &[(&str, Value)]) -> (Vec<String>, Vec<Unshown>) {
        let mut used: Vec<usize> = Vec::new();
        let mut problems = Vec::new();
        for (id, _) in stats {
            match self.by_stat.get(*id) {
                Some(&i) if !used.contains(&i) => used.push(i),
                Some(_) => {}
                None => problems.push(Unshown::NoDescription((*id).to_owned())),
            }
        }
        used.sort_unstable();
        let mut lines = Vec::new();
        for i in used {
            let d = &self.list[i];
            let values: Vec<Value> = d
                .stats
                .iter()
                .map(|s| {
                    stats
                        .iter()
                        .find(|(id, _)| id == s)
                        .map_or(Value::fixed(0), |(_, v)| *v)
                })
                .collect();
            match render(d, &values) {
                Ok(Some(text)) => lines.extend(text.split("\\n").map(str::to_owned)),
                Ok(None) => {}
                Err(p) => problems.push(p),
            }
        }
        (lines, problems)
    }
}

/// The text of the first variant whose conditions the values meet (a
/// range must meet them at both ends), or `None` when none does (the stat
/// shows nothing, as a 0 does).
pub fn render(d: &Description, values: &[Value]) -> Result<Option<String>, Unshown> {
    let Some(variant) = d.variants.iter().find(|v| {
        v.conds
            .iter()
            .zip(values)
            .all(|(c, v)| c.holds(v.min) && c.holds(v.max))
    }) else {
        return Ok(None);
    };
    let mut shown: Vec<(f64, f64, Format)> = values
        .iter()
        .map(|v| (v.min as f64, v.max as f64, Format::default()))
        .collect();
    for (handler, stat) in &variant.handlers {
        let Some(slot) = stat.checked_sub(1).and_then(|i| shown.get_mut(i)) else {
            continue;
        };
        let (f, format) = handler_fn(handler).ok_or_else(|| Unshown::Handler(handler.clone()))?;
        let (a, b) = (f(slot.0), f(slot.1));
        // A sign or scale-free handler (negate) keeps how the number was
        // to be written.
        let format = format.unwrap_or(slot.2);
        *slot = (a.min(b), a.max(b), format);
    }
    Ok(Some(fill(&variant.text, &shown)))
}

/// How a number is written: up to `decimals` places; `fixed` keeps them
/// all (`2dp`), otherwise trailing zeros go (`2dp_if_required`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Format {
    decimals: usize,
    fixed: bool,
}

type Handler = fn(f64) -> f64;

/// A handler's arithmetic and how its result is written (`None`: as before).
fn handler_fn(name: &str) -> Option<(Handler, Option<Format>)> {
    let (base, format) = if let Some(b) = name.strip_suffix("_2dp_if_required") {
        (b, (2, false))
    } else if let Some(b) = name.strip_suffix("_1dp_if_required") {
        (b, (1, false))
    } else if let Some(b) = name.strip_suffix("_2dp") {
        (b, (2, true))
    } else if let Some(b) = name.strip_suffix("_1dp") {
        (b, (1, true))
    } else if let Some(b) = name.strip_suffix("_0dp") {
        (b, (0, true))
    } else {
        (name, (usize::MAX, false))
    };
    let (f, default_decimals): (Handler, usize) = match base {
        "negate" => (|v| -v, 0),
        "double" => (|v| v * 2.0, 0),
        "negate_and_double" => (|v| -v * 2.0, 0),
        "times_twenty" => (|v| v * 20.0, 0),
        "add_one" => (|v| v + 1.0, 0),
        "subtract_one" => (|v| v - 1.0, 0),
        "per_minute_to_per_second" => (|v| v / 60.0, 1),
        "milliseconds_to_seconds" => (|v| v / 1000.0, 2),
        "deciseconds_to_seconds" => (|v| v / 10.0, 1),
        "divide_by_one_hundred" => (|v| v / 100.0, 2),
        "divide_by_ten" => (|v| v / 10.0, 1),
        "divide_by_two" => (|v| v / 2.0, 1),
        "divide_by_three" => (|v| v / 3.0, 1),
        "divide_by_four" => (|v| v / 4.0, 1),
        "divide_by_five" => (|v| v / 5.0, 1),
        _ => return None,
    };
    if format.0 == usize::MAX && default_decimals == 0 {
        return Some((f, None));
    }
    let decimals = if format.0 == usize::MAX {
        default_decimals
    } else {
        format.0
    };
    Some((
        f,
        Some(Format {
            decimals,
            fixed: format.1,
        }),
    ))
}

fn number(v: f64, format: Format, plus: bool) -> String {
    let mut s = format!("{:.*}", format.decimals, v);
    if !format.fixed && s.contains('.') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_owned();
    }
    if s == "-0" {
        s = "0".to_owned();
    }
    if plus && !s.starts_with('-') {
        s.insert(0, '+');
    }
    s
}

/// Puts the values into the text (`{0}`, `{1:+d}`, `{}`) and drops the
/// markup: `[Tag|Shown]` shows `Shown`, `[Tag]` shows `Tag`.
fn fill(text: &str, values: &[(f64, f64, Format)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut next = 0;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '{'
            && let Some(end) = rest.find('}')
        {
            let inner = &rest[1..end];
            let (index, spec) = inner.split_once(':').unwrap_or((inner, ""));
            let index = if index.is_empty() {
                let i = next;
                next += 1;
                i
            } else {
                index.parse().unwrap_or(0)
            };
            let plus = spec.starts_with('+');
            if let Some(&(lo, hi, format)) = values.get(index) {
                if lo == hi {
                    out.push_str(&number(lo, format, plus));
                } else {
                    let sign = if plus && lo >= 0.0 { "+" } else { "" };
                    out.push_str(&format!(
                        "{sign}({}-{})",
                        number(lo, format, false),
                        number(hi, format, false)
                    ));
                }
            }
            rest = &rest[end + 1..];
            continue;
        }
        if c == '['
            && let Some(end) = rest.find(']')
        {
            let inner = &rest[1..end];
            out.push_str(inner.rsplit_once('|').map_or(inner, |(_, shown)| shown));
            rest = &rest[end + 1..];
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "description\r
\t1 attack_speed_+%\r
\t2\r
\t\t1|# \"{0}% increased [Attack] Speed\"\r
\t\t#|-1 \"{0}% reduced [Attack] Speed\" negate 1\r
\tlang \"German\"\r
\t1\r
\t\t# \"{0}% erhöhte Angriffsgeschwindigkeit\"\r
\r
description\r
\t2 local_minimum_added_physical_damage local_maximum_added_physical_damage\r
\t1\r
\t\t# # \"Adds {0} to {1} [Physical|Physical] Damage\"\r
\r
description\r
\t1 base_fire_damage_resistance_%\r
\t1\r
\t\t# \"{0:+d}% to [Resistances|Fire Resistance]\"\r
\r
description\r
\t1 life_regeneration_rate_per_minute_%\r
\t2\r
\t\t1|# \"Regenerate {0}% of maximum Life per second\" per_minute_to_per_second_2dp_if_required 1\r
\t\t#|-1 \"Lose {0}% of maximum Life per second\" per_minute_to_per_second_2dp_if_required 1 negate 1\r
\r
description\r
\t2 local_physical_damage_+% local_weapon_no_physical_damage\r
\t2\r
\t\t# 1|# \"No [Physical] Damage\"\r
\t\t1|# 0 \"{0}% increased [Physical] Damage\" canonical_line\r
";

    fn descriptions() -> Descriptions {
        Descriptions::new(parse(SAMPLE, |_| true))
    }

    #[test]
    fn only_english_is_read_and_markup_goes() {
        let d = descriptions();
        assert_eq!(d.list().len(), 5);
        assert_eq!(d.list()[0].variants.len(), 2);
        let (lines, problems) = d.lines(&[("attack_speed_+%", Value::fixed(12))]);
        assert_eq!(lines, ["12% increased Attack Speed"]);
        assert!(problems.is_empty());
        let (lines, _) = d.lines(&[("attack_speed_+%", Value::fixed(-8))]);
        assert_eq!(lines, ["8% reduced Attack Speed"]);
    }

    #[test]
    fn two_stats_share_a_line_and_ranges_show() {
        let d = descriptions();
        let (lines, _) = d.lines(&[
            (
                "local_minimum_added_physical_damage",
                Value { min: 4, max: 6 },
            ),
            (
                "local_maximum_added_physical_damage",
                Value { min: 9, max: 11 },
            ),
        ]);
        assert_eq!(lines, ["Adds (4-6) to (9-11) Physical Damage"]);
        let (lines, _) = d.lines(&[("base_fire_damage_resistance_%", Value { min: 21, max: 25 })]);
        assert_eq!(lines, ["+(21-25)% to Fire Resistance"]);
        let (lines, _) = d.lines(&[("base_fire_damage_resistance_%", Value::fixed(25))]);
        assert_eq!(lines, ["+25% to Fire Resistance"]);
    }

    #[test]
    fn handlers_change_the_value_and_markers_are_not_handlers() {
        let d = descriptions();
        let (lines, _) = d.lines(&[("life_regeneration_rate_per_minute_%", Value::fixed(75))]);
        assert_eq!(lines, ["Regenerate 1.25% of maximum Life per second"]);
        let (lines, _) = d.lines(&[("life_regeneration_rate_per_minute_%", Value::fixed(120))]);
        assert_eq!(lines, ["Regenerate 2% of maximum Life per second"]);
        let (lines, _) = d.lines(&[("life_regeneration_rate_per_minute_%", Value::fixed(-30))]);
        assert_eq!(lines, ["Lose 0.5% of maximum Life per second"]);
        assert!(d.list()[4].variants[1].handlers.is_empty());
        // A stat the mod lacks counts as 0.
        let (lines, _) = d.lines(&[("local_physical_damage_+%", Value { min: 40, max: 49 })]);
        assert_eq!(lines, ["(40-49)% increased Physical Damage"]);
    }

    #[test]
    fn what_cant_be_shown_is_reported() {
        let d = descriptions();
        let (lines, problems) = d.lines(&[("made_up_stat", Value::fixed(1))]);
        assert!(lines.is_empty());
        assert_eq!(
            problems,
            [Unshown::NoDescription("made_up_stat".to_owned())]
        );
        let odd = Description {
            stats: vec!["x".into()],
            variants: vec![Variant {
                conds: vec![Cond::Any],
                text: "{0}".into(),
                handlers: vec![("mystery_handler".into(), 1)],
            }],
        };
        assert_eq!(
            render(&odd, &[Value::fixed(1)]),
            Err(Unshown::Handler("mystery_handler".into()))
        );
    }
}
