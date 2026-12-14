//! Recent checks: what was priced, at what, and when, kept between runs
//! (the app saves it as `history.json`). A check of the same item text again
//! replaces its old entry, so the list holds each item once, newest first.

use serde::{Deserialize, Serialize};

use crate::estimate::Estimate;
use crate::item::ParsedItem;
use crate::price::Money;

/// How many checks are kept.
pub const KEEP: usize = 50;

/// What a check found, as the history keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Found {
    /// poe.ninja's price for one (and the stack, when more than one).
    Ninja {
        each: Money,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stack: Option<Money>,
    },
    /// The trade site's listings: the estimate, else the lowest listing.
    Trade {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fast: Option<Money>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fair: Option<Money>,
        #[serde(default)]
        at_least: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lowest: Option<Money>,
        /// How many listings the search matched.
        total: u64,
    },
}

impl Found {
    /// The trade site's findings, from a search's summary.
    pub fn trade(estimate: Option<&Estimate>, lowest: Option<&Money>, total: u64) -> Self {
        Found::Trade {
            fast: estimate.map(|e| e.fast.clone()),
            fair: estimate.map(|e| e.fair.clone()),
            at_least: estimate.is_some_and(|e| e.at_least),
            lowest: lowest.cloned(),
            total,
        }
    }

    /// One line for the list: "12 ex (fair 15 ex)".
    pub fn text(&self) -> String {
        match self {
            Found::Ninja { each, stack: None } => each.to_string(),
            Found::Ninja {
                each,
                stack: Some(stack),
            } => format!("{each} each, {stack} the stack"),
            Found::Trade {
                fast: Some(fast),
                fair: Some(fair),
                at_least,
                ..
            } => {
                let at_least = if *at_least { "at least " } else { "" };
                if fast == fair {
                    format!("{at_least}{fair}")
                } else {
                    format!("{at_least}{fast} (fair {fair})")
                }
            }
            Found::Trade {
                lowest: Some(lowest),
                ..
            } => format!("lowest {lowest}"),
            Found::Trade { total: 0, .. } => "no listings".to_owned(),
            Found::Trade { .. } => "no price".to_owned(),
        }
    }
}

/// One check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// When, in seconds since 1970.
    pub at: u64,
    /// The panel's title: "Doom Bite, Withered Wand".
    pub title: String,
    pub found: Found,
    /// The item as the game copied it, to check it again.
    pub text: String,
}

impl Entry {
    pub fn new(item: &ParsedItem, found: Found, at: u64) -> Self {
        Self {
            at,
            title: title(item),
            found,
            text: item.copied.clone(),
        }
    }
}

/// An item's name as the panel shows it.
pub fn title(item: &ParsedItem) -> String {
    match &item.base_type {
        Some(base) if *base != item.name => format!("{}, {base}", item.name),
        _ => item.name.clone(),
    }
}

/// The recent checks, newest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub entries: Vec<Entry>,
}

impl History {
    /// Reads a saved history entry by entry: one that can't be read (a value
    /// saved as `null`, a field from another version) is left out alone, not
    /// with every other check. A file that isn't JSON at all is no history.
    pub fn from_json(json: &str) -> Self {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
            return Self::default();
        };
        let entries = match value.get("entries") {
            Some(serde_json::Value::Array(list)) => list
                .iter()
                .filter_map(|e| serde_json::from_value(e.clone()).ok())
                .collect(),
            _ => Vec::new(),
        };
        Self { entries }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a History always serializes")
    }

    /// Puts a check first, in place of an earlier check of the same item.
    pub fn record(&mut self, entry: Entry) {
        self.entries.retain(|e| e.text != entry.text);
        self.entries.insert(0, entry);
        self.entries.truncate(KEEP);
    }
}

/// "just now", "4 min ago", "2 h ago", "3 days ago".
pub fn ago(secs: u64) -> String {
    match secs {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        86_400..172_800 => "1 day ago".to_owned(),
        _ => format!("{} days ago", secs / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ex(amount: f64) -> Money {
        Money {
            amount,
            currency: "exalted".to_owned(),
        }
    }

    fn entry(text: &str, at: u64) -> Entry {
        Entry {
            at,
            title: text.to_owned(),
            found: Found::Ninja {
                each: ex(1.0),
                stack: None,
            },
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_second_check_of_an_item_replaces_the_first() {
        let mut h = History::default();
        h.record(entry("a", 1));
        h.record(entry("b", 2));
        h.record(entry("a", 3));
        let order: Vec<(&str, u64)> = h.entries.iter().map(|e| (e.text.as_str(), e.at)).collect();
        assert_eq!(order, [("a", 3), ("b", 2)]);
    }

    #[test]
    fn it_keeps_the_newest_few() {
        let mut h = History::default();
        for i in 0..(KEEP as u64 + 5) {
            h.record(entry(&i.to_string(), i));
        }
        assert_eq!(h.entries.len(), KEEP);
        assert_eq!(h.entries[0].at, KEEP as u64 + 4);
    }

    #[test]
    fn it_survives_a_round_trip_and_a_bad_file() {
        let mut h = History::default();
        h.record(entry("a", 1));
        h.record(Entry {
            found: Found::Trade {
                fast: Some(ex(10.0)),
                fair: Some(ex(12.0)),
                at_least: false,
                lowest: Some(ex(3.0)),
                total: 40,
            },
            ..entry("b", 2)
        });
        assert_eq!(History::from_json(&h.to_json()), h);
        assert_eq!(History::from_json("not json"), History::default());
    }

    #[test]
    fn one_unreadable_entry_loses_only_itself() {
        let mut h = History::default();
        h.record(entry("a", 1));
        // An infinite price is saved as null, which doesn't read back.
        h.record(Entry {
            found: Found::Ninja {
                each: ex(f64::INFINITY),
                stack: None,
            },
            ..entry("b", 2)
        });
        h.record(entry("c", 3));
        let json = h.to_json();
        assert!(json.contains("null"), "{json}");
        let back = History::from_json(&json);
        let texts: Vec<&str> = back.entries.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, ["c", "a"], "only the bad entry is gone");
    }

    #[test]
    fn found_reads_as_one_line() {
        let trade = |fast, fair, at_least| Found::Trade {
            fast,
            fair,
            at_least,
            lowest: Some(ex(2.0)),
            total: 9,
        };
        assert_eq!(
            trade(Some(ex(10.0)), Some(ex(12.0)), false).text(),
            "10 ex (fair 12 ex)"
        );
        assert_eq!(
            trade(Some(ex(12.0)), Some(ex(12.0)), true).text(),
            "at least 12 ex"
        );
        assert_eq!(trade(None, None, false).text(), "lowest 2 ex");
        assert_eq!(ago(30), "just now");
        assert_eq!(ago(7200), "2 h ago");
    }

    #[test]
    fn an_entry_keeps_the_items_text_and_title() {
        let path = format!(
            "{}/../../fixtures/items/ee2_wand_rare_item.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        let wand = crate::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        let e = Entry::new(&wand, Found::trade(None, None, 0), 5);
        assert_eq!(e.title, "Doom Bite, Withered Wand");
        assert!(e.text.starts_with("Item Class: Wands"));
        assert_eq!(e.found.text(), "no listings");
    }
}
