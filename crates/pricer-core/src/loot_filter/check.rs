//! The self-check our rules pass before they are written. Ported from MrW
//! Overlay's `filter/selfcheck.go` (MIT; see `mod.rs`).
//!
//! The game refuses a whole filter when one `Class` or `BaseType` value
//! matches nothing it knows (MrW saw it with `BaseType == "Catalyst"`). A
//! patch can rename or remove a class or base that a rule of ours names
//! (one of our built-in names, or one in the player's lists), and the
//! player would be left with no loot filter at all. So every value is
//! checked against what NeverSink's own file names, and unknown ones are
//! taken out.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use super::neversink::Known;

/// Below these counts what NeverSink's file told us looks broken (a file
/// that didn't read): checking against it would strip good rules, so that
/// kind isn't checked.
const MIN_CLASSES: usize = 10;
const MIN_BASES: usize = 500;

static RULE_START: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(Show|Hide|Minimal)\b").unwrap());
static NAME_COND: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\s+)(Class|BaseType)\b\s*(==|!=|!|=)?\s*(.*)$").unwrap());
static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""([^"]*)""#).unwrap());

/// What the check took out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// "BaseType Foo" / "Class Bar": values no item has, sorted.
    pub unknown: Vec<String>,
    /// Rules left out because a condition kept no value.
    pub dropped: usize,
}

/// `block` without the `Class` and `BaseType` values the game doesn't know.
///
/// An exact list (`==`) keeps a value only when it names a class or base; a
/// loose list keeps it when it is part of one (or of one of NeverSink's own
/// loose values). A rule whose condition keeps no value is left out
/// entirely: dropping the condition alone would widen the rule (a `Hide`
/// could hide everything). A negated list that keeps nothing is dropped as
/// a condition, which is what it meant ("none of nothing" holds for all).
pub fn self_check(block: &str, known: &Known) -> (String, Found) {
    let check_classes = known.classes.len() >= MIN_CLASSES;
    let check_bases = known.bases.len() >= MIN_BASES;
    if !check_classes && !check_bases {
        return (block.to_owned(), Found::default());
    }
    let is_known = |kind: &str, op: &str, value: &str| -> bool {
        let v = value.to_lowercase();
        match (kind, op) {
            ("Class", _) if !check_classes => true,
            ("BaseType", _) if !check_bases => true,
            ("Class", "==") => known.classes.contains(&v),
            ("BaseType", "==") => known.bases.contains_key(&v),
            ("Class", _) => known.classes.iter().any(|c| c.contains(&v)),
            _ => {
                known.bases.keys().any(|b| b.contains(&v))
                    || known.loose.iter().any(|b| b.contains(&v))
            }
        }
    };

    let mut unknown = BTreeSet::new();
    let mut found = Found::default();
    let lines: Vec<&str> = block.split('\n').collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        if !RULE_START.is_match(lines[i]) {
            out.push(lines[i].to_owned());
            i += 1;
            continue;
        }
        // A rule: its first line and the indented lines under it.
        let mut end = i + 1;
        while end < lines.len()
            && !lines[end].trim().is_empty()
            && lines[end].starts_with([' ', '\t'])
        {
            end += 1;
        }
        let mut rule = vec![lines[i].to_owned()];
        let mut keep = true;
        for line in &lines[i + 1..end] {
            let values: Vec<&str> = QUOTED
                .captures_iter(line)
                .filter_map(|c| c.get(1).map(|m| m.as_str()))
                .collect();
            let Some(m) = NAME_COND.captures(line).filter(|_| !values.is_empty()) else {
                rule.push((*line).to_owned());
                continue;
            };
            let (indent, kind) = (&m[1], &m[2]);
            let op = m.get(3).map_or("", |o| o.as_str());
            let kept: Vec<&str> = values
                .iter()
                .copied()
                .filter(|v| {
                    let ok = is_known(kind, op, v);
                    if !ok {
                        unknown.insert(format!("{kind} {v}"));
                    }
                    ok
                })
                .collect();
            if kept.len() == values.len() {
                rule.push((*line).to_owned());
            } else if !kept.is_empty() {
                let op = if op.is_empty() {
                    String::new()
                } else {
                    format!("{op} ")
                };
                let names: Vec<String> = kept.iter().map(|v| format!("\"{v}\"")).collect();
                rule.push(format!("{indent}{kind} {op}{}", names.join(" ")));
            } else if op != "!" && op != "!=" {
                keep = false;
            }
        }
        if keep {
            out.extend(rule);
        } else {
            found.dropped += 1;
        }
        i = end;
    }
    found.unknown = unknown.into_iter().collect();
    if found.unknown.is_empty() {
        return (block.to_owned(), found);
    }
    (out.join("\n"), found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Enough classes and bases that both kinds are checked.
    fn known() -> Known {
        let mut k = Known::default();
        for i in 0..MIN_CLASSES {
            k.classes.insert(format!("class {i}"));
        }
        k.classes.insert("stackable currency".into());
        for i in 0..MIN_BASES {
            k.bases.insert(format!("base {i}"), format!("Base {i}"));
        }
        k.bases.insert("divine orb".into(), "Divine Orb".into());
        k.loose.push("uncut skill gem".into());
        k
    }

    #[test]
    fn unknown_names_are_taken_out_and_empty_rules_dropped() {
        let block = "\
# a comment
Show
    BaseType == \"Divine Orb\" \"Catalyst\"
    SetFontSize 45

Hide
    Class == \"Gone Class\"

Hide
    Class != \"Gone Class\"
    BaseType \"Uncut Skill\"

Show
    Class \"Stackable\"
";
        let (out, found) = self_check(block, &known());
        assert_eq!(found.unknown, ["BaseType Catalyst", "Class Gone Class"]);
        assert_eq!(found.dropped, 1);
        assert!(
            out.contains("    BaseType == \"Divine Orb\"\n    SetFontSize 45"),
            "{out}"
        );
        // The Hide of only an unknown class went, whole.
        assert!(!out.contains("Class == \"Gone Class\""));
        // A negated list of nothing: the condition goes, the rule stays.
        assert!(out.contains("Hide\n    BaseType \"Uncut Skill\""), "{out}");
        assert!(out.contains("Class \"Stackable\""));
    }

    #[test]
    fn a_clean_block_is_returned_as_it_is_and_a_thin_base_list_checks_nothing() {
        let block = "Show\n    BaseType == \"Divine Orb\"\n";
        assert_eq!(
            self_check(block, &known()),
            (block.to_owned(), Found::default())
        );
        let odd = "Show\n    BaseType == \"Anything\"\n";
        assert_eq!(self_check(odd, &Known::default()).0, odd);
    }
}
