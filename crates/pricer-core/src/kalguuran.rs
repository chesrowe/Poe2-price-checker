//! What the Kalguuran gems are worth: the league's skills and supports that
//! runeshapes make ("Rain of Blades", "Runic Infusion"), for the Runeshape
//! Rewards tab in "Market at a glance" (`crate::runeshape` adds the other
//! rewards).
//!
//! Why it exists: the game's Runeshape Combinations page lists them by name
//! only, with no item to copy, so Ches wanted the prices side by side
//! (2026-12-22). poe.ninja has no category for them: it lists two (Olroth's,
//! among the lineage supports; looked up 2026-12-22). The rest are priced
//! from the trade site, one search and one fetch each, spread out in the
//! background ([`PAUSE`]) and kept ([`Scan`]), so the tab opens with prices
//! ready instead of spending thirty searches at once.
//!
//! A price is of the cheapest listings at any gem level: the page doesn't
//! say which level a runeshape gives, and the cheapest is the safe guess.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::items;
use crate::market::{Board, Row};
use crate::ninja::ExchangeOverview;
use crate::price::{Rates, exchange_price};
use crate::trade::FetchResult;

/// The tab's kind. Not a poe.ninja category: `Pricer::market` answers it
/// from the kept [`Scan`].
pub const KIND: &str = "KalguuranGems";
/// The poe.ninja category that has the few it lists.
pub const NINJA_KIND: &str = "LineageSupportGems";
/// The kept scan's file, in the cache folder.
pub const FILE: &str = "kalguuran_gems.json";

/// The pause between a gem's search and its fetch, and before the next gem:
/// one of each a minute. The pace the backtest's collector and the loot
/// filter's scan settled on after faster ones drew 600 s penalties from
/// limits GGG doesn't publish (2026-12-19); it leaves nearly all of the
/// quota to price checks.
pub const PAUSE: Duration = Duration::from_secs(30);
/// A price is looked up again once this old, while the tab is in use
/// ([`IN_USE_FOR`]). A new league's or patch's gems crash within hours:
/// Scouring Flame's stood for 17 hours while its listings went from 67 to a
/// thousand (2026-12-24, the day after patch 1.0.1).
pub const REFRESH_IN_USE: Duration = Duration::from_secs(3 * 3600);
/// How long after the tab was last on screen it counts as in use: enough to
/// go over every gem once at a gem a minute, after a short look at it.
pub const IN_USE_FOR: Duration = Duration::from_secs(3600);
/// A price is looked up again once this old, the tab not in use.
pub const REFRESH: Duration = Duration::from_secs(24 * 3600);
/// Prices are kept fresh for this long after the tab was last open. Someone
/// who never opens it costs the trade site nothing.
pub const WANTED_FOR: Duration = Duration::from_secs(7 * 24 * 3600);
/// Fewer listings than this and the price is shown as unsure: these gems
/// are listed by the hundred, so few left means the cheap ones sell at once
/// and what is left asks too much (Scouring Flame had 67 when it was priced
/// far too high; the next fewest of the thirty that day was 147).
const FEW: u64 = 100;
/// How prices are worked out, raised when [`price`] changes: prices kept
/// from another way are dropped, and so looked up again.
const METHOD: u32 = 1;

/// One gem's price, as the trade site had it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GemPrice {
    /// In exalted orbs; `None` when none was on sale (or none at a price
    /// the rates can read).
    pub exalted: Option<f64>,
    /// How many were on sale.
    pub listings: u64,
    /// When it was looked up, Unix seconds.
    pub at: u64,
    /// The next cheapest asked over three times as much: it may be a slip.
    #[serde(default)]
    pub alone: bool,
}

/// The prices looked up so far, kept between runs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Scan {
    /// The trade league the prices are of.
    pub league: String,
    /// The `league` setting they were looked up with (empty: the current
    /// challenge league). A changed setting makes every gem due, without
    /// asking the site which league it means.
    #[serde(default)]
    pub setting: String,
    pub prices: BTreeMap<String, GemPrice>,
    /// The [`METHOD`] the prices were worked out by.
    #[serde(default)]
    pub method: u32,
    /// When the tab was last open, Unix seconds.
    #[serde(default)]
    pub opened: Option<u64>,
}

impl Scan {
    /// Reads the kept file; one that doesn't read is an empty scan (the
    /// prices are only looked up again), and so do prices worked out another
    /// way.
    pub fn from_json(json: &str) -> Self {
        let mut scan: Self = serde_json::from_str(json).unwrap_or_default();
        if scan.method != METHOD {
            scan.prices.clear();
        }
        scan
    }

    /// Whether the prices should be kept fresh: the tab was open lately.
    pub fn wanted(&self, now: u64) -> bool {
        self.opened
            .is_some_and(|at| now.saturating_sub(at) < WANTED_FOR.as_secs())
    }

    /// The gem to price next, with the `league` setting as `setting`: one
    /// never priced, else the dearest of those priced `refresh`
    /// ([`REFRESH`], [`REFRESH_IN_USE`]) or longer ago: the top of the list
    /// is what's acted on, and what a crash leaves most wrong. (The others
    /// still get their turn: a gem just priced isn't due.) Those `skip`
    /// names are left for now (the last try failed, or poe.ninja lists
    /// them).
    pub fn next(
        &self,
        setting: &str,
        refresh: Duration,
        now: u64,
        skip: impl Fn(&str) -> bool,
    ) -> Option<String> {
        let kept = |name: &str| {
            (self.setting == setting)
                .then(|| self.prices.get(name))
                .flatten()
        };
        names()
            .into_iter()
            .filter(|n| !skip(n))
            .map(|n| (kept(&n), n))
            .filter(|(p, _)| p.is_none_or(|p| now.saturating_sub(p.at) >= refresh.as_secs()))
            .min_by(|(a, _), (b, _)| {
                let worth = |p: &GemPrice| p.exalted.unwrap_or(0.0);
                // Never priced first, then the dearest, then the oldest.
                a.is_some().cmp(&b.is_some()).then_with(|| {
                    a.zip(*b).map_or(std::cmp::Ordering::Equal, |(a, b)| {
                        worth(b).total_cmp(&worth(a)).then(a.at.cmp(&b.at))
                    })
                })
            })
            .map(|(_, n)| n)
    }

    /// Keeps a price just looked up in `league`. Another league's prices go.
    pub fn record(&mut self, setting: &str, league: &str, name: &str, price: GemPrice) {
        if self.league != league {
            self.prices.clear();
            league.clone_into(&mut self.league);
        }
        setting.clone_into(&mut self.setting);
        self.method = METHOD;
        self.prices.insert(name.to_owned(), price);
    }
}

/// Every Kalguuran gem's name, once each, in order.
pub fn names() -> Vec<String> {
    items::index()
        .kalguuran_gems()
        .map(|g| g.name.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Whether it is a support (the rest are skills, the meta gem with them, as
/// the game's page words them).
pub fn is_support(name: &str) -> bool {
    items::index()
        .kalguuran_gems()
        .any(|g| g.name == name && g.category.as_deref() == Some("Support Skill Gem"))
}

/// A gem's row id, the same wherever its price came from, so a favourite
/// holds if poe.ninja starts (or stops) listing it.
fn row_id(name: &str) -> String {
    name.to_lowercase().replace('\'', "").replace(' ', "-")
}

/// Whether the tab's row `id` is one of these gems (the tab's other rows
/// need no look-up on the trade site).
pub fn is_gem_id(id: &str) -> bool {
    items::index()
        .kalguuran_gems()
        .any(|g| row_id(&g.name) == id)
}

/// The search for one gem, `name` spelled as the site does: instant buyout,
/// uncorrupted, one listing a seller (so nobody's row of copies sets the
/// price alone), cheapest first.
pub fn search_request(name: &str) -> serde_json::Value {
    serde_json::json!({
        "query": {
            "status": { "option": "securable" },
            "type": name,
            "stats": [{ "type": "and", "filters": [] }],
            "filters": {
                "misc_filters": { "filters": { "corrupted": { "option": "false" } } },
                "trade_filters": { "filters": { "collapse": { "option": "true" } } },
            },
        },
        "sort": { "price": "asc" },
    })
}

/// The price from a search's cheapest listings: the cheapest of them.
///
/// Every copy of a gem is the same and these are instant buyouts, so nobody
/// pays more while the cheapest stands. (Ches's rule for the estimate too:
/// if it's buyable cheaper, yours isn't worth more.) It was the loot
/// filter's trimmed mean until 2026-12-24, which throws the two cheapest
/// away as slips: with the cheap copies selling as fast as they were
/// listed, Scouring Flame came out at 100 chaos while it sold for a few.
/// A cheapest far below the next may still be a slip, so it is marked
/// ([`GemPrice::alone`]), not left out.
pub fn price(listings: &[FetchResult], total: u64, rates: &Rates, at: u64) -> GemPrice {
    let one = rates.to_primary(1.0, "exalted").filter(|v| *v > 0.0);
    let mut values: Vec<f64> = listings
        .iter()
        .filter_map(|l| {
            let p = l.listing.price.as_ref()?;
            Some(rates.to_primary(p.amount, &p.currency)? / one?).filter(|v| *v > 0.0)
        })
        .collect();
    // Not trusted to come sorted: the site ranks currencies by its own rates.
    values.sort_by(f64::total_cmp);
    GemPrice {
        exalted: values.first().copied(),
        listings: total,
        at,
        alone: values.get(1).is_some_and(|next| *next > 3.0 * values[0]),
    }
}

/// What the tab says besides its rows.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Status {
    /// Not looked up yet.
    pub unpriced: Vec<String>,
    /// Looked up, and none was on sale.
    pub none_listed: Vec<String>,
}

/// The gems' rows, dearest first: poe.ninja's price where it lists the gem,
/// else the scan's if it is of `league`.
pub fn board(
    scan: &Scan,
    league: &str,
    ninja: Option<&ExchangeOverview>,
    rates: &Rates,
    display: &str,
) -> (Board, Status) {
    let mut rows: Vec<(f64, Row)> = Vec::new();
    let mut status = Status::default();
    let lines = ninja.map_or_else(Vec::new, |o| {
        crate::market::board(o, Some(rates), display).rows
    });
    for name in names() {
        let on_ninja = ninja.and_then(|o| {
            let p = exchange_price(o, &name)?;
            let line = lines.iter().find(|r| r.name == p.name)?;
            Some((rates.to_primary(p.value, &o.core.primary)?, line.clone()))
        });
        let id = row_id(&name);
        if let Some((value, line)) = on_ninja {
            rows.push((value, Row { id, ..line }));
            continue;
        }
        let kept = (scan.league == league)
            .then(|| scan.prices.get(&name))
            .flatten();
        let Some(kept) = kept else {
            status.unpriced.push(name);
            continue;
        };
        let value = kept
            .exalted
            .and_then(|e| rates.to_primary(e, "exalted"))
            .and_then(|v| Some((v, rates.show(v, display)?)));
        let Some((value, price)) = value else {
            status.none_listed.push(name);
            continue;
        };
        rows.push((
            value,
            Row {
                id,
                name,
                price,
                divines: rates.from_primary(value, "divine").map(|m| m.amount),
                value: rates.from_primary(value, display),
                change: None,
                sparkline: None,
                volume: None,
                thin: kept.listings < FEW || kept.alone,
                base: None,
                looked_up: Some(kept.at),
            },
        ));
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let rows = rows.into_iter().map(|(_, r)| r).collect();
    (Board { rows }, status)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overview(json: &str) -> ExchangeOverview {
        serde_json::from_str(json).unwrap()
    }

    fn rates() -> Rates {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/http/ninja/exchange_currency.json"
        );
        Rates::from_overview(&overview(&std::fs::read_to_string(path).unwrap())).unwrap()
    }

    fn priced(exalted: Option<f64>, listings: u64, at: u64) -> GemPrice {
        GemPrice {
            exalted,
            listings,
            at,
            alone: false,
        }
    }

    const DAY: u64 = 24 * 3600;

    #[test]
    fn the_game_s_page_is_covered() {
        let names = names();
        // The page in Ches's screenshot (2026-12-22).
        for (name, support) in [
            ("Rain of Blades", false),
            ("Runic Infusion", true),
            ("Runic Extraction", true),
            ("Fist Of Kalguur", true),
            ("Wardbound Minions", false),
            ("Voltaic Barrier", false),
            ("Hollow Shell", false),
            ("Explosive Transmutation", false),
            ("Animus Splinters", false),
        ] {
            assert!(names.iter().any(|n| n == name), "{name}");
            assert_eq!(is_support(name), support, "{name}");
        }
        assert!(!names.iter().any(|n| n == "Fireball"));
    }

    #[test]
    fn a_gem_s_row_is_told_from_the_tab_s_others() {
        assert!(is_gem_id("olroths-hubris") && is_gem_id("fist-of-kalguur"));
        assert!(!is_gem_id("olroths-saga") && !is_gem_id("divine-x10"));
    }

    #[test]
    fn the_unpriced_come_first_then_the_dearest_and_oldest_once_a_day() {
        let mut scan = Scan::default();
        let all = names();
        let now = 10 * DAY;
        assert_eq!(scan.next("", REFRESH, now, |_| false).as_ref(), all.first());
        for (i, n) in all.iter().enumerate() {
            scan.record("", "L", n, priced(Some(1.0), 9, now - i as u64));
        }
        assert_eq!(scan.next("", REFRESH, now, |_| false), None, "all fresh");
        let oldest = all.last().unwrap();
        assert_eq!(
            scan.next("", REFRESH, now + DAY, |_| false).as_ref(),
            Some(oldest),
            "the oldest"
        );
        assert_ne!(
            scan.next("", REFRESH, now + DAY, |n| n == oldest).as_ref(),
            Some(oldest),
            "skipped"
        );
        // Another league picked in Settings: all due, and the first price
        // of it drops the old league's.
        assert!(scan.next("Standard", REFRESH, now, |_| false).is_some());
        scan.record("Standard", "Standard", &all[0], priced(None, 0, now));
        assert_eq!(scan.prices.len(), 1);
    }

    fn listing(amount: f64, currency: &str) -> FetchResult {
        serde_json::from_str(&format!(
            r#"{{"id":"x","listing":{{"account":{{"name":"A"}},
                "price":{{"type":"~price","amount":{amount},"currency":"{currency}"}}}},
                "item":{{}}}}"#
        ))
        .unwrap()
    }

    /// Scouring Flame, 2026-12-23: kept at a mean of 99.75 chaos (worked
    /// back from the kept price and that hour's rates: eight listings of 98
    /// to 100) while Ches sold three for a few chaos. The two cheapest of
    /// the ten were thrown away as slips; their prices here are a guess.
    #[test]
    fn the_cheapest_listing_is_the_price_not_the_dear_ones_behind_it() {
        let rates = rates();
        let mut found = vec![listing(4.0, "chaos"), listing(5.0, "chaos")];
        found.push(listing(98.0, "chaos"));
        found.extend((0..7).map(|_| listing(100.0, "chaos")));
        let kept = price(&found, 67, &rates, 1);
        let chaos = rates.to_primary(kept.exalted.unwrap(), "exalted").unwrap()
            / rates.to_primary(1.0, "chaos").unwrap();
        assert!((chaos - 4.0).abs() < 1e-9, "{chaos} chaos");
        assert!(!kept.alone, "the next asks 5");
        // One alone far below the rest is still the price, but marked.
        found.remove(1);
        assert!(price(&found, 670, &rates, 1).alone);
        assert_eq!(price(&[], 0, &rates, 1).exalted, None);
    }

    /// The wrong prices already kept on Ches's PC go with the update.
    #[test]
    fn prices_worked_out_the_old_way_are_dropped() {
        let old = r#"{"league":"L","setting":"","prices":{"Scouring Flame":
            {"exalted":1213.4,"listings":67,"at":1798070122}},"opened":1798131849}"#;
        let mut scan = Scan::from_json(old);
        assert!(scan.prices.is_empty());
        assert_eq!(scan.opened, Some(1_798_131_849), "still in use");
        scan.record("", "L", "Skyfall", priced(Some(1.0), 900, 1));
        let kept = serde_json::to_string(&scan).unwrap();
        assert_eq!(Scan::from_json(&kept), scan);
    }

    /// Scouring Flame as Ches found it (2026-12-24): the wrong price from
    /// the evening of the patch, still shown 17 hours later.
    #[test]
    fn a_dear_price_hours_old_is_looked_up_first_once_the_tab_is_used() {
        let mut scan = Scan::default();
        let priced_at = 10 * DAY;
        for n in names() {
            scan.record("", "L", &n, priced(Some(1.0), 900, priced_at - 60));
        }
        let flame = priced(Some(1213.4), 67, priced_at);
        scan.record("", "L", "Scouring Flame", flame);
        let now = priced_at + 17 * 3600;
        assert_eq!(scan.next("", REFRESH, now, |_| false), None, "left a day");
        assert_eq!(
            scan.next("", REFRESH_IN_USE, now, |_| false).as_deref(),
            Some("Scouring Flame")
        );
        // Looked up: the others' turn, though they are cheaper.
        scan.record("", "L", "Scouring Flame", priced(Some(50.0), 1080, now));
        let next = scan.next("", REFRESH_IN_USE, now, |_| false);
        assert!(next.is_some_and(|n| n != "Scouring Flame"));
    }

    #[test]
    fn prices_are_kept_fresh_only_while_the_tab_is_used() {
        let mut scan = Scan::default();
        assert!(!scan.wanted(DAY), "never opened");
        scan.opened = Some(DAY);
        assert!(scan.wanted(2 * DAY));
        assert!(!scan.wanted(9 * DAY));
    }

    #[test]
    fn the_board_is_dearest_first_and_says_what_is_missing() {
        let mut scan = Scan::default();
        scan.record("", "L", "Skyfall", priced(Some(5.0), 400, 1));
        scan.record("", "L", "Runic Infusion", priced(Some(30.0), 2, 1));
        scan.record("", "L", "Leylines", priced(None, 0, 1));
        let ninja = overview(
            r#"{"core":{"primary":"divine","secondary":"chaos","rates":{},"items":[]},
                "items":[{"id":"olroths-hubris","name":"Olroth's Hubris"}],
                "lines":[{"id":"olroths-hubris","primaryValue":2.0}]}"#,
        );
        let (board, status) = board(&scan, "L", Some(&ninja), &rates(), "exalted");
        let rows: Vec<_> = board
            .rows
            .iter()
            .map(|r| (r.name.as_str(), r.price.currency.as_str(), r.thin))
            .collect();
        assert_eq!(
            rows,
            [
                ("Olroth's Hubris", "divine", false),
                ("Runic Infusion", "exalted", true),
                ("Skyfall", "exalted", false),
            ]
        );
        assert!((board.rows[2].price.amount - 5.0).abs() < 1e-9);
        assert_eq!(status.none_listed, ["Leylines"]);
        assert_eq!(status.unpriced.len(), names().len() - 4);
        // Another league's prices aren't shown as this one's.
        let (other, _) = super::board(&scan, "Other", None, &rates(), "exalted");
        assert!(other.rows.is_empty());
    }
}
