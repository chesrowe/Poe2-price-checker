//! A free-form trade search: the request an agent asks for by hand
//! (`poe2-pricer trade-search`), not one built from an item's text.
//!
//! Why it exists: an agent (or Ches, through one) often wants a quick
//! "what does a corrupted 3-socket <unique> go for?" without an item to
//! copy. [`crate::query`] builds searches only from a parsed item, and the
//! Trader's weighted searches are PoB's. This builds the trade site's
//! search JSON from a few named filters, on top of an optional raw query
//! for anything the flags don't cover, so no filter the site has is out of
//! reach and the common ones need no JSON.
//!
//! Pure: the stat and item lists it resolves names against are passed in
//! (the network side keeps them on disk, as the other lists).

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::config::ListingStatus;
use crate::query::status_option;
use crate::trade::TradeStatList;

/// One stat filter as asked: a trade id or words of the stat's text, with
/// optional bounds.
#[derive(Debug, Clone, PartialEq)]
pub struct StatAsk {
    /// `explicit.stat_123`, or words from the stat's text (resolved by
    /// [`resolve_stat`]).
    pub stat: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl StatAsk {
    /// Reads `STAT`, `STAT=MIN`, `STAT=MIN..MAX`, `STAT=..MAX` or
    /// `STAT=MIN..`. The bounds follow the last `=`, and only when what
    /// follows reads as bounds: a stat's text never ends in a number range,
    /// so `=` inside the words stays part of them.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if let Some((stat, bounds)) = text.rsplit_once('=')
            && let Some((min, max)) = parse_bounds(bounds)
        {
            let stat = stat.trim();
            if stat.is_empty() {
                return Err(format!("no stat before the bounds in {text:?}"));
            }
            return Ok(Self {
                stat: stat.to_owned(),
                min,
                max,
            });
        }
        if text.is_empty() {
            return Err("an empty stat".into());
        }
        Ok(Self {
            stat: text.to_owned(),
            min: None,
            max: None,
        })
    }
}

/// `5`, `5..`, `..9`, `5..9` -> (min, max). A single number is a minimum:
/// "at least 5" is what a quick search almost always means.
fn parse_bounds(text: &str) -> Option<(Option<f64>, Option<f64>)> {
    let text = text.trim();
    let num = |s: &str| -> Option<Option<f64>> {
        let s = s.trim();
        if s.is_empty() {
            Some(None)
        } else {
            s.parse::<f64>().ok().filter(|v| v.is_finite()).map(Some)
        }
    };
    let (min, max) = match text.split_once("..") {
        Some((a, b)) => (num(a)?, num(b)?),
        None => (num(text)?, None),
    };
    // `=` with nothing after it, or `..` alone, isn't bounds.
    (min.is_some() || max.is_some()).then_some((min, max))
}

/// What to search for. Every field is optional; a raw `base` query is
/// taken as it is and the named fields are laid over it.
#[derive(Debug, Clone, Default)]
pub struct Ask {
    /// The trade site's JSON as the caller wrote it: either a whole request
    /// (`{"query": ..., "sort": ...}`) or just its `query` object.
    pub base: Option<Value>,
    /// A unique's name (`query.name`).
    pub name: Option<String>,
    /// A base type (`query.type`).
    pub base_type: Option<String>,
    /// `weapon.dagger`, `armour.chest`... (`type_filters.category`).
    pub category: Option<String>,
    /// `unique`, `rare`, `magic`, `normal`, `nonunique`.
    pub rarity: Option<String>,
    pub corrupted: Option<bool>,
    /// Rune sockets (`equipment_filters.rune_sockets`).
    pub sockets_min: Option<u32>,
    pub sockets_max: Option<u32>,
    pub ilvl_min: Option<u32>,
    pub quality_min: Option<u32>,
    pub stats: Vec<(String, Option<f64>, Option<f64>)>,
    /// `None` keeps the base's status, else `available` (the site's own
    /// default on its page): an agent's quick look wants every listing a
    /// buyer could get, not only instant buyout's.
    pub status: Option<ListingStatus>,
    /// One listing a seller (`trade_filters.collapse`).
    pub collapse: bool,
    /// Only listings priced in this currency (`exalted`, `divine`...).
    pub price_in: Option<String>,
    /// At most this price, in `price_in` (or the site's "chaos equivalent"
    /// when no currency is named).
    pub price_max: Option<f64>,
}

/// The search request the site takes, as JSON, from an [`Ask`] whose stats
/// are already ids ([`resolve_stat`]). An error says what in the base
/// isn't the shape the site takes.
pub fn request(ask: &Ask) -> Result<Value, String> {
    // A whole request has `query`; a bare query object is wrapped.
    let mut request = match &ask.base {
        Some(Value::Object(o)) if o.contains_key("query") => Value::Object(o.clone()),
        Some(Value::Object(o)) => json!({ "query": o }),
        Some(other) => return Err(format!("the query must be a JSON object, not {other}")),
        None => json!({ "query": {} }),
    };
    if request.get("sort").is_none() {
        // Cheapest first: what "what does one cost" is about.
        request["sort"] = json!({ "price": "asc" });
    }
    let query = request
        .get_mut("query")
        .and_then(Value::as_object_mut)
        .ok_or("`query` must be a JSON object")?;

    if let Some(status) = ask.status {
        query.insert("status".into(), json!({ "option": status_option(status) }));
    } else if !query.contains_key("status") {
        query.insert("status".into(), json!({ "option": "available" }));
    }
    if let Some(name) = &ask.name {
        query.insert("name".into(), json!(name));
    }
    if let Some(base_type) = &ask.base_type {
        query.insert("type".into(), json!(base_type));
    }
    if let Some(category) = &ask.category {
        set(
            query,
            "type_filters",
            "category",
            json!({ "option": category }),
        )?;
    }
    if let Some(rarity) = &ask.rarity {
        set(query, "type_filters", "rarity", json!({ "option": rarity }))?;
    }
    if ask.ilvl_min.is_some() {
        set(
            query,
            "type_filters",
            "ilvl",
            json!({ "min": ask.ilvl_min }),
        )?;
    }
    if ask.quality_min.is_some() {
        set(
            query,
            "type_filters",
            "quality",
            json!({ "min": ask.quality_min }),
        )?;
    }
    if ask.sockets_min.is_some() || ask.sockets_max.is_some() {
        set(
            query,
            "equipment_filters",
            "rune_sockets",
            range(
                ask.sockets_min.map(f64::from),
                ask.sockets_max.map(f64::from),
            ),
        )?;
    }
    if let Some(corrupted) = ask.corrupted {
        set(
            query,
            "misc_filters",
            "corrupted",
            json!({ "option": if corrupted { "true" } else { "false" } }),
        )?;
    }
    if ask.collapse {
        set(
            query,
            "trade_filters",
            "collapse",
            json!({ "option": "true" }),
        )?;
    }
    if ask.price_in.is_some() || ask.price_max.is_some() {
        let mut price = Map::new();
        if let Some(currency) = &ask.price_in {
            price.insert("option".into(), json!(currency));
        }
        if let Some(max) = ask.price_max {
            price.insert("max".into(), json!(max));
        }
        set(query, "trade_filters", "price", Value::Object(price))?;
    }
    if !ask.stats.is_empty() {
        let groups = query
            .entry("stats")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or("`query.stats` must be a list")?;
        // The flags' stats go into the first "and" group, made if missing,
        // so they narrow the search together with any the base has there.
        let at = match groups
            .iter()
            .position(|g| g.get("type").and_then(Value::as_str) == Some("and"))
        {
            Some(at) => at,
            None => {
                groups.insert(0, json!({ "type": "and", "filters": [] }));
                0
            }
        };
        let filters = groups[at]
            .as_object_mut()
            .ok_or("a stat group must be a JSON object")?
            .entry("filters")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or("a stat group's `filters` must be a list")?;
        for (id, min, max) in &ask.stats {
            let mut filter = json!({ "id": id });
            if min.is_some() || max.is_some() {
                filter["value"] = range(*min, *max);
            }
            filters.push(filter);
        }
    }
    if !query.contains_key("stats") {
        // The site answers a search without `stats` with an error.
        query.insert("stats".into(), json!([{ "type": "and", "filters": [] }]));
    }
    Ok(request)
}

/// `{"min": .., "max": ..}`, leaving out an open end.
fn range(min: Option<f64>, max: Option<f64>) -> Value {
    let mut r = Map::new();
    if let Some(min) = min {
        r.insert("min".into(), json!(min));
    }
    if let Some(max) = max {
        r.insert("max".into(), json!(max));
    }
    Value::Object(r)
}

/// Puts `query.filters.<group>.filters.<key> = value`, making the levels
/// between as needed (a raw base may already hold some of them).
fn set(query: &mut Map<String, Value>, group: &str, key: &str, value: Value) -> Result<(), String> {
    let filters = query
        .entry("filters")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("`query.filters` must be a JSON object")?;
    let group_obj = filters
        .entry(group)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("`query.filters.{group}` must be a JSON object"))?;
    let inner = group_obj
        .entry("filters")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("`query.filters.{group}.filters` must be a JSON object"))?;
    inner.insert(key.into(), value);
    Ok(())
}

/// A stat as the site names it: the id itself when the list has it (or
/// when no list is at hand and it looks like one), else the one stat whose
/// text holds every word asked for. Several stats with the same text
/// (explicit, implicit, rune...) prefer the explicit one, the mod a seller
/// rolled; ask by id for another. An error lists what matched, so the
/// caller can pick.
pub fn resolve_stat(asked: &str, list: Option<&TradeStatList>) -> Result<String, String> {
    let asked = asked.trim();
    let looks_like_id = asked.contains('.') && !asked.contains(' ');
    match list {
        Some(list) if list.has(asked) => return Ok(asked.to_owned()),
        None if looks_like_id => return Ok(asked.to_owned()),
        None => {
            return Err(format!(
                "{asked:?} isn't a stat id, and the trade site's stat list isn't at hand to look it up"
            ));
        }
        Some(_) => {}
    }
    let list = list.expect("handled above");
    let words: Vec<String> = asked
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let matched: Vec<(String, String)> = list
        .entries()
        .into_iter()
        .filter(|(_, text)| {
            let text = text.to_lowercase();
            words.iter().all(|w| text.contains(w.as_str()))
        })
        .collect();
    if matched.is_empty() {
        return Err(format!("no trade stat's text holds {asked:?}"));
    }
    // One text (whatever its kinds) is unambiguous; an exact text wins over
    // texts that merely contain the words.
    let exact: Vec<&(String, String)> = matched
        .iter()
        .filter(|(_, t)| t.eq_ignore_ascii_case(asked))
        .collect();
    let mut texts: Vec<&str> = matched.iter().map(|(_, t)| t.as_str()).collect();
    texts.dedup();
    let pool: Vec<&(String, String)> = if !exact.is_empty() {
        exact
    } else if texts.len() == 1 {
        matched.iter().collect()
    } else {
        let shown: Vec<String> = matched
            .iter()
            .take(12)
            .map(|(id, t)| format!("  {id}  {t}"))
            .collect();
        let more = matched.len().saturating_sub(12);
        return Err(format!(
            "{asked:?} matches {} stats; name one by id:\n{}{}",
            matched.len(),
            shown.join("\n"),
            if more > 0 {
                format!("\n  ... {more} more")
            } else {
                String::new()
            }
        ));
    };
    let pick = pool
        .iter()
        .find(|(id, _)| id.starts_with("explicit."))
        .unwrap_or(&pool[0]);
    Ok(pick.0.clone())
}

/// The trade site's item list (`GET /api/trade2/data/items`): every base
/// type, and every unique with its base. Used to fill in a unique's base,
/// which the site needs beside its name.
#[derive(Debug, Clone, Default)]
pub struct TradeItemList {
    /// (name, base type) of every unique.
    uniques: Vec<(String, String)>,
    /// Every base type, once each.
    bases: Vec<String>,
}

#[derive(Deserialize)]
struct ItemsResponse {
    #[serde(default)]
    result: Vec<ItemsCategory>,
}

#[derive(Deserialize)]
struct ItemsCategory {
    #[serde(default)]
    entries: Vec<ItemsEntry>,
}

#[derive(Deserialize)]
struct ItemsEntry {
    #[serde(default)]
    name: Option<String>,
    #[serde(rename = "type", default)]
    base_type: String,
}

impl TradeItemList {
    /// Reads the endpoint's JSON. Unknown fields are ignored.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let response: ItemsResponse = serde_json::from_str(json)?;
        let entries: Vec<ItemsEntry> = response
            .result
            .into_iter()
            .flat_map(|c| c.entries)
            .collect();
        let mut bases: Vec<String> = entries
            .iter()
            .map(|e| e.base_type.clone())
            .filter(|b| !b.is_empty())
            .collect();
        bases.sort();
        bases.dedup();
        let uniques = entries
            .into_iter()
            .filter_map(|e| Some((e.name.filter(|n| !n.is_empty())?, e.base_type)))
            .collect();
        Ok(Self { uniques, bases })
    }

    /// A base type's exact spelling, by name in any case and with or
    /// without spaces ("mailbreaker" is the site's "Mail Breaker"; a
    /// spoken name often runs words together). An error lists close
    /// bases, as [`Self::unique`]'s does.
    pub fn base(&self, asked: &str) -> Result<String, String> {
        let squash = |s: &str| -> String {
            s.chars()
                .filter(|c| !c.is_whitespace())
                .flat_map(char::to_lowercase)
                .collect()
        };
        let want = squash(asked);
        if let Some(found) = self.bases.iter().find(|b| squash(b) == want) {
            return Ok(found.clone());
        }
        let close = close_to(asked, self.bases.iter().map(String::as_str));
        Err(if close.is_empty() {
            format!("the trade site knows no base type {asked:?}")
        } else {
            format!(
                "the trade site knows no base type {asked:?}; close: {}",
                close.join(", ")
            )
        })
    }

    /// The unique's exact name and its base, by name (any case). An error
    /// lists close names when there's no such unique (a misheard or
    /// misspelt name is the usual cause), or the bases when a name has
    /// several (the caller names one with `--type`).
    pub fn unique(&self, name: &str) -> Result<(String, String), String> {
        let found: Vec<&(String, String)> = self
            .uniques
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case(name.trim()))
            .collect();
        match found.as_slice() {
            [one] => Ok((*one).clone()),
            [] => {
                let close = self.close_names(name);
                Err(if close.is_empty() {
                    format!("the trade site knows no unique named {name:?}")
                } else {
                    format!(
                        "the trade site knows no unique named {name:?}; close: {}",
                        close.join(", ")
                    )
                })
            }
            several => {
                let mut bases: Vec<&str> = several.iter().map(|(_, b)| b.as_str()).collect();
                bases.dedup();
                if let [base] = bases.as_slice() {
                    return Ok((several[0].0.clone(), (*base).to_owned()));
                }
                Err(format!(
                    "{name:?} comes on several bases ({}); name one with --type",
                    bases.join(", ")
                ))
            }
        }
    }

    /// Up to five uniques with names close to `name` ([`close_to`]).
    fn close_names(&self, name: &str) -> Vec<String> {
        close_to(name, self.uniques.iter().map(|(n, _)| n.as_str()))
    }
}

/// Up to five of `names` that share a word of four letters or more with
/// `asked`, or are within a few letters of it, closest first.
fn close_to<'a>(asked: &str, names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let asked = asked.trim().to_lowercase();
    let words: Vec<&str> = asked
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 4)
        .collect();
    let mut scored: Vec<(usize, &str)> = names
        .filter_map(|n| {
            let lower = n.to_lowercase();
            let distance = edit_distance(&asked, &lower);
            let shares = words.iter().any(|w| lower.contains(w));
            (shares || distance <= 3).then_some((distance, n))
        })
        .collect();
    scored.sort();
    scored.dedup_by(|a, b| a.1 == b.1);
    scored
        .into_iter()
        .take(5)
        .map(|(_, n)| n.to_owned())
        .collect()
}

/// Levenshtein distance over chars: small, and only run over a few
/// hundred names, so the plain table is fine.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let here = row[j + 1];
            row[j + 1] = (row[j + 1] + 1)
                .min(row[j] + 1)
                .min(prev + usize::from(ca != cb));
            prev = here;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stat_reads_its_bounds() {
        let s = StatAsk::parse("explicit.stat_1=5..9").unwrap();
        assert_eq!(
            (s.stat.as_str(), s.min, s.max),
            ("explicit.stat_1", Some(5.0), Some(9.0))
        );
        let s = StatAsk::parse("attack speed=10").unwrap();
        assert_eq!((s.min, s.max), (Some(10.0), None));
        let s = StatAsk::parse("x=..3").unwrap();
        assert_eq!((s.min, s.max), (None, Some(3.0)));
        // No bounds: the whole text is the stat.
        let s = StatAsk::parse("increased Attack Speed").unwrap();
        assert_eq!((s.stat.as_str(), s.min), ("increased Attack Speed", None));
        // `=` followed by words isn't bounds.
        let s = StatAsk::parse("a=b").unwrap();
        assert_eq!(s.stat, "a=b");
        assert!(StatAsk::parse("=5").is_err());
    }

    #[test]
    fn the_flags_build_the_search() {
        let ask = Ask {
            name: Some("Mailbreaker".into()),
            base_type: Some("Crone Knife".into()),
            corrupted: Some(true),
            sockets_min: Some(3),
            stats: vec![("explicit.stat_1".into(), Some(10.0), None)],
            ..Ask::default()
        };
        let r = request(&ask).unwrap();
        assert_eq!(r["query"]["status"]["option"], "available");
        assert_eq!(r["query"]["name"], "Mailbreaker");
        assert_eq!(r["query"]["type"], "Crone Knife");
        assert_eq!(
            r["query"]["filters"]["misc_filters"]["filters"]["corrupted"]["option"],
            "true"
        );
        assert_eq!(
            r["query"]["filters"]["equipment_filters"]["filters"]["rune_sockets"],
            json!({ "min": 3.0 })
        );
        assert_eq!(
            r["query"]["stats"],
            json!([{ "type": "and", "filters": [{ "id": "explicit.stat_1", "value": { "min": 10.0 } }] }])
        );
        assert_eq!(r["sort"], json!({ "price": "asc" }));
    }

    #[test]
    fn a_raw_query_keeps_what_the_flags_dont_name() {
        let base = json!({
            "status": { "option": "online" },
            "stats": [{ "type": "count", "value": { "min": 1 }, "filters": [] }],
            "filters": { "misc_filters": { "filters": { "mirrored": { "option": "false" } } } }
        });
        let ask = Ask {
            base: Some(base),
            corrupted: Some(false),
            stats: vec![("explicit.stat_2".into(), None, None)],
            ..Ask::default()
        };
        let r = request(&ask).unwrap();
        // Its own status stays when none is asked for.
        assert_eq!(r["query"]["status"]["option"], "online");
        let misc = &r["query"]["filters"]["misc_filters"]["filters"];
        assert_eq!(misc["mirrored"]["option"], "false");
        assert_eq!(misc["corrupted"]["option"], "false");
        // A new "and" group goes first; the count group is kept.
        assert_eq!(r["query"]["stats"][0]["type"], "and");
        assert_eq!(r["query"]["stats"][1]["type"], "count");
        // A whole request's own sort is kept.
        let whole = json!({ "query": {}, "sort": { "price": "desc" } });
        let r = request(&Ask {
            base: Some(whole),
            ..Ask::default()
        })
        .unwrap();
        assert_eq!(r["sort"]["price"], "desc");
        assert_eq!(
            r["query"]["stats"],
            json!([{ "type": "and", "filters": [] }])
        );
    }

    #[test]
    fn a_base_of_the_wrong_shape_is_refused() {
        assert!(
            request(&Ask {
                base: Some(json!([1])),
                ..Ask::default()
            })
            .is_err()
        );
        let bad = json!({ "filters": { "misc_filters": 3 } });
        let ask = Ask {
            base: Some(bad),
            corrupted: Some(true),
            ..Ask::default()
        };
        assert!(request(&ask).is_err());
    }

    fn stats() -> TradeStatList {
        TradeStatList::from_json(
            r##"{"result":[{"entries":[
                {"id":"explicit.stat_681332047","text":"#% increased Attack Speed"},
                {"id":"rune.stat_681332047","text":"#% increased Attack Speed"},
                {"id":"explicit.stat_210067635","text":"#% increased Attack Speed (Local)"},
                {"id":"explicit.stat_3299347043","text":"+# to maximum Life"}
            ]}]}"##,
        )
        .unwrap()
    }

    #[test]
    fn a_stat_is_found_by_its_words() {
        let list = stats();
        assert_eq!(
            resolve_stat("maximum life", Some(&list)).unwrap(),
            "explicit.stat_3299347043"
        );
        // An exact text beats the (Local) one, and explicit beats rune.
        assert_eq!(
            resolve_stat("#% increased attack speed", Some(&list)).unwrap(),
            "explicit.stat_681332047"
        );
        // Words in two texts: ambiguous, and the error lists them.
        let e = resolve_stat("attack speed", Some(&list)).unwrap_err();
        assert!(e.contains("explicit.stat_210067635"), "{e}");
        // An id passes as it is.
        assert_eq!(
            resolve_stat("rune.stat_681332047", Some(&list)).unwrap(),
            "rune.stat_681332047"
        );
        assert!(resolve_stat("no such words", Some(&list)).is_err());
        // Without the list, an id still passes; words can't be looked up.
        assert_eq!(
            resolve_stat("explicit.stat_9", None).unwrap(),
            "explicit.stat_9"
        );
        assert!(resolve_stat("maximum life", None).is_err());
    }

    fn items() -> TradeItemList {
        TradeItemList::from_json(
            r#"{"result":[{"id":"weapon","entries":[
                {"type":"Crone Knife"},
                {"name":"Seske's Spoon","type":"Crone Knife","flags":{"unique":true}},
                {"name":"Winter's Bite","type":"Glass Shank","flags":{"unique":true}},
                {"name":"Twice","type":"Glass Shank","flags":{"unique":true}},
                {"name":"Twice","type":"Crone Knife","flags":{"unique":true}}
            ]}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn a_unique_brings_its_base() {
        let list = items();
        assert_eq!(
            list.unique("winter's bite").unwrap(),
            ("Winter's Bite".to_owned(), "Glass Shank".to_owned())
        );
        // A near miss names the close ones.
        let e = list.unique("Winters Bit").unwrap_err();
        assert!(e.contains("Winter's Bite"), "{e}");
        // Two bases: name one.
        let e = list.unique("Twice").unwrap_err();
        assert!(e.contains("--type"), "{e}");
    }

    #[test]
    fn a_base_is_found_with_or_without_its_spaces() {
        let list = items();
        assert_eq!(list.base("crone knife").unwrap(), "Crone Knife");
        // Spoken names run words together.
        assert_eq!(list.base("CroneKnife").unwrap(), "Crone Knife");
        let e = list.base("Crone Knive").unwrap_err();
        assert!(e.contains("Crone Knife"), "{e}");
    }
}
