//! Exceptional bases: normal, magic or rare equipment that dropped with more
//! sockets than its class normally rolls, or more than 20% quality. Some of
//! them sell for a lot (crafting bases), most for nothing, and which is
//! which changes with the league, so the filter needs their prices.
//!
//! Ches asked (2026-12-19) for "a list of the most valuable bases ... in a
//! way where it's not constantly checking", and chose both sources:
//!
//! 1. **MrW Overlay's published scan.** MrW's scan servers price every
//!    exceptional base on the trade site and publish the results every six
//!    hours as `exceptional-<shard>.json.gz` files on one GitHub release
//!    (`kadircelebi/poe2-filtre-data`, tag `data`). Reading them costs the
//!    player's trade quota nothing. Their format is MrW's `trade.Share`
//!    ([`ShareFile`]); the newest scan of each key wins across files, as
//!    MrW's own app merges them (`internal/shared/shared.go`).
//! 2. **Our own slow scan, as the backup** while MrW's is missing or stale:
//!    once a week, one search and one fetch a minute (the pace the backtest
//!    found safe from GGG's unpublished limits), only for the bases
//!    NeverSink ranks as exceptional ([`candidates`]). Its search and its
//!    price are MrW's (`internal/trade/scanner.go`): instant buyout,
//!    uncorrupted, listed in the last three days, cheapest first, the
//!    trimmed mean of the cheapest normal listings ([`trimmed_mean`]).
//!
//! This module is the data and the arithmetic (no I/O); `pricer_net`
//! downloads, the app scans, `rules` writes the filter's rules.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::trade::FetchResult;

/// The lowest quality only an exceptional base drops with.
pub const QUALITY_MIN: u32 = 21;

/// The format version of MrW's share files this reads (`trade.ShareVersion`).
pub const SHARE_VERSION: u32 = 1;

/// A price older than this no longer hides an item: it is shown as if
/// unpriced. MrW's 36 hours fit its servers (a cheap key searched daily,
/// published every 6 hours); our own scan sweeps weekly, so its prices are
/// trusted for hiding for a little over a week.
pub const MAX_AGE_TO_HIDE_SHARED: Duration = Duration::from_secs(36 * 3600);
pub const MAX_AGE_TO_HIDE_OWN: Duration = Duration::from_secs(8 * 24 * 3600);

/// Evidence needed before a cheap exceptional base is hidden (MrW's): showing
/// junk costs a glance, hiding a valuable one costs the item.
pub const MIN_LISTINGS_TO_HIDE: u32 = 10;
pub const MIN_SAMPLES_TO_HIDE: u32 = 3;

/// Game classes that normally roll at most 2 sockets: 3 or more is
/// exceptional. (The names the loot filter's `Class` takes, MrW's table.)
pub const THREE_SOCKET_CLASSES: &[&str] = &[
    "Body Armours",
    "Bows",
    "Crossbows",
    "Quarterstaves",
    "Staves",
    "Talismans",
    "Traps",
    "Two Hand Maces",
    "Two Hand Swords",
];
/// Classes that normally roll 1 socket: 2 or more is exceptional.
pub const TWO_SOCKET_CLASSES: &[&str] = &[
    "Boots",
    "Bucklers",
    "Crest Shields",
    "Daggers",
    "Foci",
    "Gloves",
    "Helmets",
    "One Hand Maces",
    "One Hand Swords",
    "Sceptres",
    "Spears",
    "Targes",
    "Tower Shields",
    "Wands",
];

/// What makes a base exceptional.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// More sockets than the class normally rolls (`Sockets >= min`).
    Sockets,
    /// Quality over the normal 20% cap (`Quality >= min`).
    Quality,
}

/// One exceptional base's price: MrW's `prices.ExceptionalPrice`, field for
/// field, so their files read as they are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub base: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub class: String,
    pub kind: Kind,
    /// `Sockets >= min` or `Quality >= min`.
    pub min: u32,
    /// The item level range the price was searched for (0: open). MrW's
    /// servers price 79-81 and 82+ apart: the affix tiers a crafter can
    /// roll depend on it.
    #[serde(default)]
    pub min_ilvl: u32,
    #[serde(default)]
    pub max_ilvl: u32,
    /// The trimmed mean of the cheapest listings, in exalted.
    #[serde(default)]
    pub value_ex: f64,
    /// Listings matching on trade.
    #[serde(default)]
    pub listings: u32,
    /// Listings the value was taken from.
    #[serde(default)]
    pub samples: u32,
    /// RFC 3339.
    #[serde(default)]
    pub scanned_at: String,
}

impl Price {
    /// MrW's key for this price (`<base>|<kind><min>[|ilvl..]`), unique
    /// within a scan.
    pub fn key(&self) -> String {
        let mut key = format!(
            "{}|{}{}",
            self.base,
            match self.kind {
                Kind::Sockets => "s",
                Kind::Quality => "q",
            },
            self.min
        );
        match (self.min_ilvl, self.max_ilvl) {
            (0, 0) => {}
            (lo, 0) => key.push_str(&format!("|ilvl{lo}+")),
            (lo, hi) => key.push_str(&format!("|ilvl{lo}-{hi}")),
        }
        key
    }

    pub fn scanned(&self) -> Option<SystemTime> {
        crate::price::parse_time(&self.scanned_at)
    }

    /// Whether this price is good enough evidence to hide the item: enough
    /// listings and samples, and not older than `max_age` at `now`.
    pub fn may_hide(&self, now: SystemTime, max_age: Duration) -> bool {
        self.listings >= MIN_LISTINGS_TO_HIDE
            && self.samples >= MIN_SAMPLES_TO_HIDE
            && self
                .scanned()
                .and_then(|at| now.duration_since(at).ok())
                .is_some_and(|age| age <= max_age)
    }
}

/// One of MrW's share files (their scanner's export, `trade.Share`). Only
/// the prices are read; the scanner's own bookkeeping beside each
/// (`last_attempt`, `interval_min`...) is ignored.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ShareFile {
    pub version: u32,
    #[serde(default)]
    pub league: String,
    #[serde(default)]
    pub keys: BTreeMap<String, Price>,
}

/// Reads one share file's JSON (already un-gzipped). A newer format is
/// refused rather than half understood (MrW does the same).
pub fn read_share(json: &[u8]) -> Result<ShareFile, String> {
    let file: ShareFile =
        serde_json::from_slice(json).map_err(|e| format!("not a scan file: {e}"))?;
    if file.version != SHARE_VERSION {
        return Err(format!(
            "scan format {}, this app reads {SHARE_VERSION}",
            file.version
        ));
    }
    Ok(file)
}

/// The prices of `league` across the files, the newest scan of each key
/// winning (a server that rescanned a key overrides another's older scan).
pub fn merge(files: &[ShareFile], league: &str) -> Vec<Price> {
    let mut by_key: BTreeMap<String, Price> = BTreeMap::new();
    for file in files {
        if !file.league.trim().eq_ignore_ascii_case(league.trim()) {
            continue;
        }
        for price in file.keys.values() {
            let key = price.key();
            let newer = by_key
                .get(&key)
                .is_none_or(|old| price.scanned() > old.scanned());
            if newer {
                by_key.insert(key, price.clone());
            }
        }
    }
    by_key.into_values().collect()
}

/// The newest scan among the prices: how fresh a source is.
pub fn newest(prices: &[Price]) -> Option<SystemTime> {
    prices.iter().filter_map(Price::scanned).max()
}

/// The socket count that makes a base of this game class exceptional
/// (`None`: the class has no exceptional socket count).
pub fn socket_min(class: &str) -> Option<u32> {
    if THREE_SOCKET_CLASSES.contains(&class) {
        Some(3)
    } else if TWO_SOCKET_CLASSES.contains(&class) {
        Some(2)
    } else {
        None
    }
}

/// EE2's craftable category (`items::ItemInfo::category`, an older list
/// with one `Shield` for the three shield classes) -> the socket count
/// that is exceptional for it.
pub fn socket_min_of_category(category: &str) -> Option<u32> {
    match category {
        "Body Armour" | "Bow" | "Crossbow" | "Warstaff" | "Staff" | "Talisman" | "TrapTool"
        | "Two Hand Mace" | "Two Hand Sword" => Some(3),
        "Boots" | "Buckler" | "Shield" | "Dagger" | "Focus" | "Gloves" | "Helmet"
        | "One Hand Mace" | "One Hand Sword" | "Sceptre" | "Spear" | "Targe" | "Wand" => Some(2),
        _ => None,
    }
}

/// What our own scan searches: one base, one kind.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Target {
    pub base: String,
    pub kind: Kind,
    pub min: u32,
}

impl Target {
    pub fn key(&self) -> String {
        Price {
            base: self.base.clone(),
            class: String::new(),
            kind: self.kind,
            min: self.min,
            min_ilvl: 0,
            max_ilvl: 0,
            value_ex: 0.0,
            listings: 0,
            samples: 0,
            scanned_at: String::new(),
        }
        .key()
    }
}

/// The bases our own scan prices: the ones NeverSink's filter ranks in its
/// "exceptional" exotic tiers, not the chancing ones (those are bases worth
/// an Orb of Chance, priced by their uniques). MrW reads the same list
/// (`neversink.ExceptionalBaseLists`) to put them first in its scan; we scan
/// only them, to keep a sweep to a couple of hours. Each gets a quality
/// key, and a sockets key when its class has an exceptional socket count
/// (`category_of` gives EE2's category of a base, `None` if unknown).
pub fn candidates(neversink: &str, category_of: impl Fn(&str) -> Option<String>) -> Vec<Target> {
    let mut bases = BTreeSet::new();
    let mut inside = false;
    for line in neversink.lines() {
        let line = line.trim_start().trim_start_matches('#').trim_start();
        if line.starts_with("Show") || line.starts_with("Hide") || line.starts_with("Minimal") {
            inside =
                line.contains("$type->exotic->exceptional") && !line.contains("$tier->chancing");
            continue;
        }
        if inside && let Some(rest) = line.strip_prefix("BaseType") {
            bases.extend(quoted(rest));
        }
    }
    let mut out = Vec::new();
    for base in bases {
        out.push(Target {
            base: base.clone(),
            kind: Kind::Quality,
            min: QUALITY_MIN,
        });
        if let Some(min) = category_of(&base)
            .as_deref()
            .and_then(socket_min_of_category)
        {
            out.push(Target {
                base,
                kind: Kind::Sockets,
                min,
            });
        }
    }
    out
}

/// The quoted names on a filter line.
fn quoted(text: &str) -> Vec<String> {
    text.split('"')
        .skip(1)
        .step_by(2)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

/// Our scan's search for one target, as the trade site takes it: normal
/// items of that base, instant buyout, uncorrupted, listed in the last
/// three days (long-forgotten listings don't set the price), with the
/// sockets or quality, cheapest first. MrW's query (`scanner.scan`).
pub fn search_request(target: &Target) -> serde_json::Value {
    let mut type_filters = serde_json::json!({ "rarity": { "option": "normal" } });
    let mut filters = serde_json::json!({
        "misc_filters": { "filters": { "corrupted": { "option": "false" } } },
        "trade_filters": { "filters": { "indexed": { "option": "3days" } } },
    });
    match target.kind {
        Kind::Quality => {
            type_filters["quality"] = serde_json::json!({ "min": target.min });
        }
        Kind::Sockets => {
            filters["equipment_filters"] = serde_json::json!({
                "filters": { "rune_sockets": { "min": target.min } }
            });
        }
    }
    filters["type_filters"] = serde_json::json!({ "filters": type_filters });
    serde_json::json!({
        "query": {
            "status": { "option": "securable" },
            "type": target.base,
            "stats": [{ "type": "and", "filters": [] }],
            "filters": filters,
        },
        "sort": { "price": "asc" },
    })
}

/// The price from one search's fetched listings: the normal ones that
/// really have the sockets or quality, each converted to exalted by
/// `to_ex(amount, currency)` (`price::Rates`, the one conversion place),
/// then [`trimmed_mean`]. `(value_ex, samples)`.
pub fn price_listings(
    target: &Target,
    listings: &[FetchResult],
    to_ex: impl Fn(f64, &str) -> Option<f64>,
) -> (f64, u32) {
    let values: Vec<f64> = listings
        .iter()
        .filter(|l| l.item.rarity.as_deref() == Some("Normal"))
        .filter(|l| match target.kind {
            Kind::Sockets => l.item.sockets.len() as u32 >= target.min,
            Kind::Quality => quality(l).is_some_and(|q| q >= target.min),
        })
        .filter_map(|l| {
            let p = l.listing.price.as_ref()?;
            to_ex(p.amount, &p.currency).filter(|v| *v > 0.0)
        })
        .collect();
    let (mean, n) = trimmed_mean(&values);
    (mean, n as u32)
}

/// A listing's quality, from its `Quality` property (`+23%`).
fn quality(l: &FetchResult) -> Option<u32> {
    let p = l.item.properties.iter().find(|p| p.name == "Quality")?;
    let text = p.values.first()?.0.as_str();
    text.trim_start_matches('+')
        .trim_end_matches('%')
        .trim()
        .parse()
        .ok()
}

/// MrW's `TrimmedMean`: the mean of the cheapest listings after dropping
/// the lowest one or two (often mispriced or subtly different items) and
/// any above three times the median of the rest (one troll price would
/// otherwise set it). `(mean, how many were used)`.
pub fn trimmed_mean(values: &[f64]) -> (f64, usize) {
    if values.is_empty() {
        return (0.0, 0);
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    if v.len() >= 8 {
        v.drain(..2);
    } else if v.len() >= 5 {
        v.drain(..1);
    }
    let n = v.len();
    let median = if n.is_multiple_of(2) {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    } else {
        v[n / 2]
    };
    while v.len() > 1 && v[v.len() - 1] > 3.0 * median {
        v.pop();
    }
    (v.iter().sum::<f64>() / v.len() as f64, v.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHARE: &str = r#"{"version":1,"league":"Conquerors of Wraeclast","exported_at":"2026-12-19T12:00:00Z",
      "classes":{"Sekhema Sandals":"Boots"},
      "keys":{
        "Sekhema Sandals|s2|ilvl82+":{"base":"Sekhema Sandals","class":"Boots","kind":"sockets","min":2,"min_ilvl":82,
          "value_ex":120.5,"listings":14,"samples":6,"scanned_at":"2026-12-19T10:00:00Z","last_attempt":"2026-12-19T10:00:00Z","query_version":2},
        "Vile Robe|q21":{"base":"Vile Robe","kind":"quality","min":21,"value_ex":1.5,"listings":40,"samples":8,"scanned_at":"2026-12-19T09:00:00Z"}
      }}"#;

    #[test]
    fn mrws_share_file_reads_and_keys_match_theirs() {
        let f = read_share(SHARE.as_bytes()).unwrap();
        assert_eq!(f.keys.len(), 2);
        for (key, price) in &f.keys {
            assert_eq!(&price.key(), key);
        }
        let newer = br#"{"version":2,"league":"x","keys":{}}"#;
        assert!(read_share(newer).unwrap_err().contains("format 2"));
    }

    #[test]
    fn the_newest_scan_of_a_key_wins_and_other_leagues_are_left_out() {
        let a = read_share(SHARE.as_bytes()).unwrap();
        let mut b = a.clone();
        for p in b.keys.values_mut() {
            p.value_ex = 999.0;
            p.scanned_at = "2026-12-18T00:00:00Z".into();
        }
        let mut c = a.clone();
        c.league = "Standard".into();
        for p in c.keys.values_mut() {
            p.scanned_at = "2026-12-20T00:00:00Z".into();
        }
        let merged = merge(&[b, a, c], "conquerors of wraeclast");
        assert_eq!(merged.len(), 2);
        assert!(merged.iter().all(|p| p.value_ex < 999.0), "older scan lost");
        assert_eq!(
            newest(&merged),
            crate::price::parse_time("2026-12-19T10:00:00Z")
        );
    }

    #[test]
    fn only_good_recent_evidence_hides() {
        let f = read_share(SHARE.as_bytes()).unwrap();
        let robe = &f.keys["Vile Robe|q21"];
        let at = robe.scanned().unwrap();
        assert!(robe.may_hide(at + Duration::from_secs(3600), MAX_AGE_TO_HIDE_SHARED));
        assert!(!robe.may_hide(at + Duration::from_secs(40 * 3600), MAX_AGE_TO_HIDE_SHARED));
        let mut thin = robe.clone();
        thin.samples = 2;
        assert!(!thin.may_hide(at, MAX_AGE_TO_HIDE_SHARED));
    }

    #[test]
    fn trimmed_mean_drops_the_cheapest_and_the_trolls() {
        assert_eq!(trimmed_mean(&[]), (0.0, 0));
        assert_eq!(trimmed_mean(&[4.0, 2.0]), (3.0, 2));
        // 5+: the lowest dropped.
        assert_eq!(trimmed_mean(&[1.0, 10.0, 10.0, 10.0, 10.0]), (10.0, 4));
        // 8+: two dropped, and a troll price over 3x the median.
        let (mean, n) = trimmed_mean(&[0.1, 0.2, 5.0, 5.0, 5.0, 5.0, 5.0, 5000.0]);
        assert_eq!((mean, n), (5.0, 5));
    }

    #[test]
    fn candidates_come_from_neversinks_exceptional_tiers_not_chancing() {
        let filter = "\
Show # %D9 $type->exotic->exceptional $tier->overqual1q1 !x
\tQuality >= 27
\tBaseType == \"Sekhema Sandals\" \"Vile Robe\" \"Strange Thing\"
Show # %D9 $type->exotic->exceptional $tier->chancingoverqual !y
\tBaseType == \"Heavy Belt\"
Show # $type->other
\tBaseType == \"Gold\"
";
        let cats = |b: &str| match b {
            "Sekhema Sandals" => Some("Boots".to_owned()),
            "Vile Robe" => Some("Body Armour".to_owned()),
            _ => None,
        };
        let got: Vec<String> = candidates(filter, cats).iter().map(Target::key).collect();
        assert_eq!(
            got,
            [
                "Sekhema Sandals|q21",
                "Sekhema Sandals|s2",
                "Strange Thing|q21",
                "Vile Robe|q21",
                "Vile Robe|s3"
            ]
        );
    }

    #[test]
    fn the_recorded_neversink_filter_gives_candidates() {
        let text =
            include_str!("../../../../fixtures/neversink/NeverSink's filter 2 - 3-STRICT.filter");
        let items = crate::items::index();
        let got = candidates(text, |b| items.category_of_base(b).map(str::to_owned));
        assert!(got.len() > 60, "{}", got.len());
        assert!(got.iter().any(|t| t.kind == Kind::Sockets));
    }

    #[test]
    fn the_search_is_mrws() {
        let q = search_request(&Target {
            base: "Vile Robe".into(),
            kind: Kind::Sockets,
            min: 3,
        });
        assert_eq!(q["query"]["type"], "Vile Robe");
        assert_eq!(q["query"]["status"]["option"], "securable");
        assert_eq!(
            q["query"]["filters"]["equipment_filters"]["filters"]["rune_sockets"]["min"],
            3
        );
        assert_eq!(
            q["query"]["filters"]["type_filters"]["filters"]["rarity"]["option"],
            "normal"
        );
        assert_eq!(q["sort"]["price"], "asc");
        let q = search_request(&Target {
            base: "Vile Robe".into(),
            kind: Kind::Quality,
            min: 21,
        });
        assert_eq!(
            q["query"]["filters"]["type_filters"]["filters"]["quality"]["min"],
            21
        );
    }
}
