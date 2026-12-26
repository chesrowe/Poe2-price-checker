//! The shop helper: the user's own items for sale, as the trade site lists
//! them.
//!
//! Why the trade site's search and nothing else: GGG's account API has no
//! PoE2 stashes (its developer reference marks them PoE1 only, read
//! 2026-12-26) and the game's files hold none, so the one allowed way to
//! see a shop is to ask the public trade search for one seller, as anybody
//! can on the site's page ("Seller Account"). It needs only the account's
//! name, never a session.
//!
//! The search answers at most [`MAX_IDS`] listings but says how many there
//! are, so a larger shop is asked for in parts ([`next_search`]) and what
//! still couldn't be seen is counted, never hidden: a list that silently
//! left items out would make the app think they had sold.
//!
//! What is done with the list: each item is priced as a price check would
//! ([`parsed`], [`Worth`]) and its asking price judged against that
//! ([`Shop::judge`]). An item that leaves the shop is asked about once
//! ([`Shop::gone`]): only the user knows whether it sold. Their answers
//! ([`Sale`]) are the one place the app sees real sales, not asking prices,
//! and move its suggestions ([`Shop::lean`]).

use std::collections::HashSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::category;
use crate::estimate::Confidence;
use crate::item::ParsedItem;
use crate::price::{Money, Rates, Summary};
use crate::trade::{FetchResult, FetchedItem, Price, plain_text};

/// The most listings one search answers.
pub const MAX_IDS: usize = 100;

/// One search of a shop: which end of the prices it starts from, and the
/// rarity it is kept to (`None`: all of them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    pub rarity: Option<&'static str>,
    pub dearest_first: bool,
}

/// The searches a shop may take, in order. Two ends of the prices show 200
/// listings; kept to one rarity at a time, 200 of each. More than that is
/// left out and said so: every further search is taken from the user's own
/// price checks, which share the limit.
const PARTS: [Part; 10] = {
    const fn part(rarity: Option<&'static str>, dearest_first: bool) -> Part {
        Part {
            rarity,
            dearest_first,
        }
    }
    [
        part(None, false),
        part(None, true),
        part(Some("rare"), false),
        part(Some("rare"), true),
        part(Some("unique"), false),
        part(Some("unique"), true),
        part(Some("magic"), false),
        part(Some("magic"), true),
        part(Some("normal"), false),
        part(Some("normal"), true),
    ]
};

/// The trade search for `account`'s listings. Status `any`: a shop's items
/// are for sale (or waiting) whether or not the seller is in the game, and
/// the other statuses leave out listings by who is online.
pub fn request(account: &str, part: Part) -> Value {
    let mut filters = json!({
        "trade_filters": { "filters": { "account": { "input": account } } }
    });
    if let Some(rarity) = part.rarity {
        filters["type_filters"] = json!({ "filters": { "rarity": { "option": rarity } } });
    }
    json!({
        "query": {
            "status": { "option": "any" },
            "stats": [{ "type": "and", "filters": [] }],
            "filters": filters,
        },
        "sort": { "price": if part.dearest_first { "desc" } else { "asc" } },
    })
}

/// The listings found so far, over a shop's searches.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// Each listing once, in the order found.
    pub ids: Vec<String>,
    /// How many the site says there are (its first, unnarrowed answer).
    pub total: u64,
    seen: HashSet<String>,
    asked: usize,
}

impl Found {
    /// The search to send next; `None` once every listing is in hand or no
    /// part is left.
    pub fn next_search(&self) -> Option<Part> {
        if self.asked > 0 && self.missing() == 0 {
            return None;
        }
        PARTS.get(self.asked).copied()
    }

    /// Takes the answer to [`Self::next_search`].
    pub fn take(&mut self, ids: &[String], total: u64) {
        if self.asked == 0 {
            self.total = total;
        }
        self.asked += 1;
        for id in ids {
            if self.seen.insert(id.clone()) {
                self.ids.push(id.clone());
            }
        }
    }

    /// Listings the site counts and none of the searches showed.
    pub fn missing(&self) -> u64 {
        self.total.saturating_sub(self.ids.len() as u64)
    }
}

/// Whether a listing is `account`'s. Checked on every one fetched, though
/// the search asked for that seller alone: were the site ever to ignore the
/// filter, somebody else's items must not be shown as the user's. Case is
/// ignored, as the site's own box does.
pub fn is_own(listing: &FetchResult, account: &str) -> bool {
    listing
        .listing
        .account
        .name
        .trim()
        .eq_ignore_ascii_case(account.trim())
}

/// Under this name in the cache folder: every shop read, with its sales.
pub const FILE: &str = "shop.json";
/// An open window reads the shop again once the last reading is this old.
pub const READ_AGAIN: Duration = Duration::from_secs(15 * 60);
/// An item is priced again once its price is this old. Longer than a
/// price check's answer lives: a whole shop priced again every hour would
/// eat the searches the user's own checks share.
pub const PRICE_AGAIN: Duration = Duration::from_secs(12 * 3600);
/// Up at one price for this long, an item is sitting: things priced to
/// sell mostly go within a day or two.
const SITTING: Duration = Duration::from_secs(3 * 24 * 3600);
/// How far off the market an asking price may be before it is called too
/// cheap or too dear. An estimate of low confidence needs a wider miss: a
/// firm "too cheap" out of two odd listings would cost the user money.
const MARGIN: f64 = 1.25;
const MARGIN_UNSURE: f64 = 2.0;
/// Sales needed before they move a suggestion, and how many (the latest)
/// count: a handful of luck is no pattern, and last month's market is gone.
const SALES_MIN: usize = 5;
const SALES_COUNTED: usize = 20;
/// The most sales may move a suggestion either way.
const LEAN: std::ops::RangeInclusive<f64> = 0.6..=1.4;
/// Sold within this time at less than the app's figure, an item says only
/// that it was cheap, not what buyers would have paid.
const SOLD_AT_ONCE: Duration = Duration::from_secs(3600);
/// Items asked about at most; the oldest are let go unanswered.
const GONE_KEPT: usize = 40;
/// Sales kept.
const SALES_KEPT: usize = 500;

/// Unix seconds.
fn unix(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A listed item as the app's own checks read one: rebuilt as the game's
/// copy, then parsed. `None` for one that can't be (no name).
///
/// The fetch answer doesn't say the item's class, but the class only
/// matters for what has a trade category, and that is known by the base.
pub fn parsed(item: &FetchedItem) -> Option<ParsedItem> {
    let base = plain_text(&item.base_type);
    let class = category::of_base(&base).and_then(category::class_for);
    // Stackables, coins and gems have no rarity of their own there; the
    // frame's name is what the game calls it.
    let rarity = item
        .rarity
        .as_deref()
        .or(item.frame_type_id.as_deref())
        .unwrap_or("Normal");
    crate::parse(&crate::backtest::copy_text(class, rarity, item)).ok()
}

/// What an item is worth today, as a price check had it. Amounts are kept
/// in exalted orbs, so that any two compare; [`shown`] writes them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Worth {
    /// Sells soon at this; and the fair price.
    pub fast: f64,
    pub fair: f64,
    /// The prices behind it are few or far apart.
    pub unsure: bool,
    /// The listings compared are of lesser items: worth at least this.
    pub at_least: bool,
    /// `fair` is what a better one asks right now, for anyone to buy: a
    /// firm top, however far apart the other prices are.
    #[serde(default)]
    pub capped: bool,
    /// Hardly sells at all, whatever it asks.
    pub worthless: bool,
    /// What it rests on: "7 sellers", "poe.ninja".
    pub basis: String,
}

/// A search that finds about this many has hit the most the site counts
/// (10,000), and what it then shows as cheapest isn't: two such searches for
/// Djinn Baryas began at 2 and at 5 exalted, the wider one at 5
/// (2026-12-26). A little under, since the user's own are taken off.
const TOO_MANY: u64 = 9_900;

/// A fair price this many times what sells soon isn't known well, though
/// each seller's price may be a normal one: a real coin came out at "139 to
/// 341 exalted" from 6 sellers (2026-12-26).
const WIDE: f64 = 2.0;

impl Worth {
    /// From a trade search's listings; `None` when they say nothing (none
    /// found, or no rates).
    pub fn from_summary(summary: &Summary, rates: &Rates) -> Option<Worth> {
        let e = summary.estimate.as_ref()?;
        let (fast, fair) = (exalted(&e.fast, rates)?, exalted(&e.fair, rates)?);
        Some(Worth {
            fast,
            fair,
            unsure: e.confidence == Confidence::Low
                || summary.total >= TOO_MANY
                || fair >= fast * WIDE,
            at_least: e.at_least,
            capped: e.capped,
            worthless: summary.worthless,
            basis: e.basis(),
        })
    }

    /// poe.ninja's one price (for the whole stack): what the item trades
    /// at, so both what sells and what's fair.
    pub fn from_ninja(price: &Money, thin: bool, rates: &Rates) -> Option<Worth> {
        let value = exalted(price, rates)?;
        Some(Worth {
            fast: value,
            fair: value,
            unsure: thin,
            at_least: false,
            capped: false,
            worthless: false,
            basis: "poe.ninja".into(),
        })
    }
}

/// An amount in exalted orbs.
pub fn exalted(m: &Money, rates: &Rates) -> Option<f64> {
    let value = rates.to_primary(m.amount, &m.currency)?;
    Some(rates.from_primary(value, "exalted")?.amount)
}

/// An asking price in exalted orbs; none for one with no rate.
pub fn asked(price: &Price, rates: &Rates) -> Option<f64> {
    exalted(
        &Money {
            amount: price.amount,
            currency: price.currency.clone(),
        },
        rates,
    )
}

/// [`Item::worth`] where the file has one, `null` included.
fn checked<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<Worth>>, D::Error> {
    Option::deserialize(d).map(Some)
}

/// An item in the shop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub listing: FetchResult,
    /// The asking price in exalted orbs, by the rates when it was read.
    pub ask: Option<f64>,
    /// Up at this price since then, Unix seconds.
    pub since: u64,
    /// Its last price check: `None` for one never made. (The inner `None`:
    /// made, and nothing like it was for sale.)
    /// Kept as nothing at all and as `null`: serde alone reads both back as
    /// never checked, and the search would be spent again at every start.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "checked"
    )]
    pub worth: Option<Option<Worth>>,
    /// When that was, and its search on the trade site.
    #[serde(default)]
    pub priced: u64,
    #[serde(default)]
    pub url: Option<String>,
}

impl Item {
    pub fn title(&self) -> String {
        self.listing.item.details().title
    }

    pub fn up_for(&self, now: u64) -> Duration {
        Duration::from_secs(now.saturating_sub(self.since))
    }

    /// Whether `other` is the same item under another id (moved to another
    /// tab, taken out and put back): everything it is, its price aside.
    fn same_item(&self, other: &FetchedItem) -> bool {
        // The note is the price tag. Compared as a whole otherwise, so two
        // rolls of one base never pass for each other.
        let bare = |i: &FetchedItem| FetchedItem {
            note: None,
            ..i.clone()
        };
        bare(&self.listing.item) == bare(other)
    }
}

/// An item that left the shop: sold, or taken out. Only the user knows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gone {
    pub item: Item,
    /// Between these two readings, Unix seconds.
    pub last_seen: u64,
    pub missed: u64,
}

/// A sale the user confirmed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sale {
    pub title: String,
    /// What it asked, and what the app's last check said was fair, in
    /// exalted orbs.
    pub ask: Option<f64>,
    pub fair: Option<f64>,
    /// How long it was up at that price, at most: until the reading that
    /// missed it.
    pub took: u64,
    pub at: u64,
}

/// What to say of an asking price.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Not priced yet.
    Waiting,
    TooCheap,
    TooDear,
    /// The price looks right, yet nobody has bought it.
    Sitting,
    Fine,
    /// Hardly sells at any price.
    Worthless,
    /// Nothing to compare it with, or its own price can't be read.
    Unknown,
}

impl Verdict {
    /// The shop's order: what to act on comes first.
    pub fn rank(self) -> u8 {
        match self {
            Self::TooCheap => 0,
            Self::TooDear => 1,
            Self::Sitting => 2,
            Self::Worthless => 3,
            Self::Unknown => 4,
            Self::Waiting => 5,
            Self::Fine => 6,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Waiting => "Not priced yet",
            Self::TooCheap => "Too cheap",
            Self::TooDear => "Too dear",
            Self::Sitting => "Sitting too long",
            Self::Fine => "Good price",
            Self::Worthless => "Hardly worth selling",
            Self::Unknown => "Can't tell",
        }
    }
}

/// A verdict, with the price to ask instead (exalted orbs) when there is a
/// better one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Judged {
    pub verdict: Verdict,
    pub suggest: Option<f64>,
}

/// One account's shop in one league.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Shop {
    pub league: String,
    pub account: String,
    /// The last reading, Unix seconds.
    #[serde(default)]
    pub read: u64,
    /// Listings the site counts that the last reading couldn't show.
    #[serde(default)]
    pub missing: u64,
    /// A divine orb in exalted orbs, for writing prices.
    #[serde(default)]
    pub divine: Option<f64>,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(default)]
    pub gone: Vec<Gone>,
    #[serde(default)]
    pub sales: Vec<Sale>,
}

/// A reading of the shop, for [`Shop::update`].
#[derive(Debug, Clone, Default)]
pub struct Reading {
    /// Each listing, with its asking price in exalted orbs.
    pub listings: Vec<(FetchResult, Option<f64>)>,
    /// Listings the site counts and the reading hasn't got.
    pub missing: u64,
    pub divine: Option<f64>,
}

impl Shop {
    /// Takes a new reading. An item no longer there is asked about, unless
    /// the reading was incomplete: then it is kept, as it may only be among
    /// those not seen.
    pub fn update(&mut self, reading: Reading, now: SystemTime) {
        let now = unix(now);
        let mut before = std::mem::take(&mut self.items);
        let mut items: Vec<Item> = Vec::with_capacity(reading.listings.len());
        // Two passes, ids first: a moved item must not take the place of a
        // twin that is still there under its own id.
        let mut fresh = Vec::new();
        for (listing, ask) in reading.listings {
            match before.iter().position(|i| i.listing.id == listing.id) {
                Some(at) => items.push(carried(before.swap_remove(at), listing, ask, now)),
                None => fresh.push((listing, ask)),
            }
        }
        for (listing, ask) in fresh {
            let same = |i: &Item| i.listing.id == listing.id || i.same_item(&listing.item);
            let old = if let Some(at) = before.iter().position(same) {
                Some(before.swap_remove(at))
            } else {
                // Asked about, and back: it hadn't sold.
                self.gone
                    .iter()
                    .position(|g| same(&g.item))
                    .map(|at| self.gone.remove(at).item)
            };
            items.push(match old {
                Some(old) => carried(old, listing, ask, now),
                None => Item {
                    since: listed(&listing, now),
                    listing,
                    ask,
                    worth: None,
                    priced: 0,
                    url: None,
                },
            });
        }
        if reading.missing > 0 {
            items.append(&mut before);
        } else {
            // In the order they were in (`swap_remove` mixes them).
            before.sort_by_key(|i| i.since);
            for item in before {
                self.gone.push(Gone {
                    item,
                    last_seen: self.read,
                    missed: now,
                });
            }
            let over = self.gone.len().saturating_sub(GONE_KEPT);
            self.gone.drain(..over);
        }
        self.items = items;
        self.read = now;
        self.missing = reading.missing;
        if reading.divine.is_some() {
            self.divine = reading.divine;
        }
    }

    /// The item to price next: one never priced, the dearest first (a wrong
    /// price costs most there), else the one priced longest ago once that
    /// is [`PRICE_AGAIN`]. `skip`: those to leave for now.
    pub fn next(&self, now: SystemTime, skip: impl Fn(&str) -> bool) -> Option<&Item> {
        let now = unix(now);
        let due = |i: &&Item| {
            !skip(&i.listing.id)
                && (i.worth.is_none() || now.saturating_sub(i.priced) >= PRICE_AGAIN.as_secs())
        };
        let ask = |i: &Item| i.ask.unwrap_or(0.0);
        self.items.iter().filter(due).min_by(|a, b| {
            a.priced
                .cmp(&b.priced)
                .then_with(|| ask(b).total_cmp(&ask(a)))
        })
    }

    /// Keeps an item's price check.
    pub fn priced(&mut self, id: &str, worth: Option<Worth>, url: Option<String>, now: SystemTime) {
        if let Some(i) = self.items.iter_mut().find(|i| i.listing.id == id) {
            i.worth = Some(worth);
            i.priced = unix(now);
            i.url = url;
        }
    }

    /// The user's answer about an item that left: sold, or not.
    pub fn answer(&mut self, id: &str, sold: bool) {
        let Some(at) = self.gone.iter().position(|g| g.item.listing.id == id) else {
            return;
        };
        let gone = self.gone.remove(at);
        if !sold {
            return;
        }
        let worth = gone.item.worth.clone().flatten();
        self.sales.push(Sale {
            title: gone.item.title(),
            ask: gone.item.ask,
            // An unsure figure would teach nothing about real sales.
            fair: worth
                .filter(|w| !w.unsure && !w.at_least && !w.worthless)
                .map(|w| w.fair),
            took: gone.missed.saturating_sub(gone.item.since),
            at: gone.missed,
        });
        let over = self.sales.len().saturating_sub(SALES_KEPT);
        self.sales.drain(..over);
    }

    /// What the user's sales went for, as a share of the app's fair price
    /// (0.85: 15% under it), and how many sales say so. Suggestions are
    /// moved by it. `None` until [`SALES_MIN`] do.
    ///
    /// The middle one of the latest, so a slip or a lucky sale changes
    /// little. One sold at once below the app's figure isn't counted: it
    /// says the price was low, not that buyers wouldn't pay more, and
    /// counting it would talk every suggestion down.
    pub fn lean(&self) -> Option<(f64, usize)> {
        let mut shares: Vec<f64> = self
            .sales
            .iter()
            .rev()
            .filter_map(|s| {
                let share = s.ask? / s.fair.filter(|f| *f > 0.0)?;
                (share >= 1.0 || s.took > SOLD_AT_ONCE.as_secs()).then_some(share)
            })
            .take(SALES_COUNTED)
            .collect();
        if shares.len() < SALES_MIN {
            return None;
        }
        shares.sort_by(f64::total_cmp);
        let middle = shares[shares.len() / 2];
        Some((middle.clamp(*LEAN.start(), *LEAN.end()), shares.len()))
    }

    /// Judges an item's asking price.
    pub fn judge(&self, item: &Item, now: SystemTime) -> Judged {
        let only = |verdict| Judged {
            verdict,
            suggest: None,
        };
        let Some(worth) = &item.worth else {
            return only(Verdict::Waiting);
        };
        let (Some(worth), Some(ask)) = (worth, item.ask) else {
            return only(Verdict::Unknown);
        };
        let lean = self.lean().map_or(1.0, |(share, _)| share);
        let (fast, fair) = (worth.fast * lean, worth.fair * lean);
        let margin = if worth.unsure { MARGIN_UNSURE } else { MARGIN };
        // A better one on sale for less is no guess, whatever the rest ask.
        let margin_dear = if worth.capped { MARGIN } else { margin };
        let sitting = item.up_for(unix(now)) >= SITTING;
        let verdict = if worth.worthless && !worth.at_least {
            // A suggestion would only move it from one price it won't sell
            // at to another.
            return only(Verdict::Worthless);
        } else if ask * margin < fast {
            Verdict::TooCheap
        } else if worth.at_least {
            // Compared with lesser items: nothing says it is too dear.
            return only(Verdict::Unknown);
        } else if ask > fair * margin_dear {
            Verdict::TooDear
        } else if ask * MARGIN < fast || ask > fair * MARGIN {
            // Off by enough to say so, were the figures sure: calling it a
            // good price would be as much of a guess.
            return only(Verdict::Unknown);
        } else if sitting && ask > fast {
            Verdict::Sitting
        } else {
            return only(Verdict::Fine);
        };
        // One that nobody bought for days goes to what sells soon. So does
        // one far too cheap by an unsure figure: that is already a gain, and
        // the top of a guess may never sell.
        let soon = match verdict {
            Verdict::TooCheap => worth.unsure,
            _ => sitting,
        };
        let target = if soon { fast } else { fair };
        let suggest = tidy(target, self.divine);
        // "Sitting" at the very price that sells: rounding left no better.
        let better = match verdict {
            Verdict::TooCheap => suggest > ask,
            _ => suggest < ask,
        };
        match (better, verdict) {
            (true, _) => Judged {
                verdict,
                suggest: Some(suggest),
            },
            (false, Verdict::Sitting) => only(Verdict::Fine),
            (false, _) => only(verdict),
        }
    }

    /// The items with their verdicts, what to act on first, the dearest of
    /// each first.
    pub fn judged(&self, now: SystemTime) -> Vec<(&Item, Judged)> {
        let mut out: Vec<_> = self.items.iter().map(|i| (i, self.judge(i, now))).collect();
        out.sort_by(|(a, x), (b, y)| {
            let ask = |i: &Item| i.ask.unwrap_or(0.0);
            (x.verdict.rank().cmp(&y.verdict.rank())).then_with(|| ask(b).total_cmp(&ask(a)))
        });
        out
    }

    /// An amount in exalted orbs as it is written: divines from one up.
    pub fn shown(&self, value: f64) -> Money {
        shown(value, self.divine)
    }
}

/// When a listing went up: the site's own time for it.
fn listed(listing: &FetchResult, now: u64) -> u64 {
    listing
        .listing
        .indexed
        .as_deref()
        .and_then(crate::price::parse_time)
        .map_or(now, unix)
}

/// An item seen before, with its new listing: what was known of it stays.
/// Its time at this price does too while the price is the same, though the
/// site dates a listing anew when it is only moved.
fn carried(old: Item, listing: FetchResult, ask: Option<f64>, now: u64) -> Item {
    let same_price = old.listing.listing.price == listing.listing.price;
    let up = listed(&listing, now);
    Item {
        since: if same_price { old.since.min(up) } else { up },
        listing,
        ask,
        ..old
    }
}

/// [`Shop::shown`], with a divine's worth in exalted orbs.
pub fn shown(value: f64, divine: Option<f64>) -> Money {
    match divine.filter(|d| *d > 0.0 && value >= *d) {
        Some(d) => Money {
            amount: value / d,
            currency: "divine".into(),
        },
        None => Money {
            amount: value,
            currency: "exalted".into(),
        },
    }
}

/// A price as a seller would type it (the game takes whole orbs): whole
/// divines when that is within a tenth of it, else exalted orbs to two
/// figures, never under one.
fn tidy(value: f64, divine: Option<f64>) -> f64 {
    if let Some(d) = divine.filter(|d| *d > 0.0) {
        let whole = (value / d).round();
        if whole >= 1.0 && (whole * d - value).abs() <= value * 0.1 {
            return whole * d;
        }
    }
    if value < 10.0 {
        return value.round().max(1.0);
    }
    let unit = 10f64.powf(value.log10().floor() - 1.0);
    (value / unit).round() * unit
}

/// Every shop kept, by account and league: a second account or an old
/// league's sales don't mix, and none is lost by looking at another.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Shops {
    pub shops: Vec<Shop>,
}

impl Shops {
    /// Reads the kept file. `Err` with one that isn't: its sales are the
    /// user's own answers, so the caller keeps it aside instead of writing
    /// over it.
    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| e.to_string())
    }

    /// The shop, made empty when it is new.
    pub fn of(&mut self, account: &str, league: &str) -> &mut Shop {
        let same = |s: &Shop| s.account.eq_ignore_ascii_case(account) && s.league == league;
        let at = self.shops.iter().position(same).unwrap_or_else(|| {
            self.shops.push(Shop {
                league: league.to_owned(),
                account: account.to_owned(),
                ..Shop::default()
            });
            self.shops.len() - 1
        });
        &mut self.shops[at]
    }

    /// The account's shop read last, to show before a new reading comes.
    pub fn latest(&self, account: &str) -> Option<&Shop> {
        self.shops
            .iter()
            .filter(|s| s.account.eq_ignore_ascii_case(account))
            .max_by_key(|s| s.read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3600;
    /// A made-up "now", in Unix seconds.
    const NOW: u64 = 1_800_000_000;

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    fn listing(id: &str, base: &str, ask: f64) -> (FetchResult, Option<f64>) {
        let json = json!({
            "id": id,
            "listing": {
                "account": { "name": "Me#1" },
                "price": { "amount": ask, "currency": "exalted" },
            },
            "item": { "typeLine": base, "baseType": base, "rarity": "Normal" },
        });
        (serde_json::from_value(json).unwrap(), Some(ask))
    }

    fn reading(listings: Vec<(FetchResult, Option<f64>)>) -> Reading {
        Reading {
            listings,
            missing: 0,
            divine: Some(200.0),
        }
    }

    fn worth(fast: f64, fair: f64) -> Worth {
        Worth {
            fast,
            fair,
            unsure: false,
            at_least: false,
            capped: false,
            worthless: false,
            basis: "7 sellers".into(),
        }
    }

    /// A shop with one ring asking `ask`, priced at `worth`, read `up`
    /// seconds after it was first seen.
    fn ring(ask: f64, w: Worth, up: u64) -> Judged {
        let mut shop = Shop::default();
        shop.update(reading(vec![listing("a", "Ruby Ring", ask)]), at(NOW));
        shop.priced("a", Some(w), None, at(NOW));
        shop.judge(&shop.items[0], at(NOW + up))
    }

    /// An item nothing compares to, and one never checked, are told apart
    /// after a restart: only the second is due.
    #[test]
    fn what_was_checked_survives_the_file() {
        let mut shops = Shops::default();
        let shop = shops.of("Me#1", "L");
        let two = vec![
            listing("a", "Ruby Ring", 9.0),
            listing("b", "Iron Ring", 5.0),
        ];
        shop.update(reading(two), at(NOW));
        shop.priced("a", None, None, at(NOW));
        let kept = Shops::from_json(&serde_json::to_string(&shops).unwrap()).unwrap();
        assert_eq!(kept, shops);
        let next = kept.shops[0].next(at(NOW), |_| false).unwrap();
        assert_eq!(next.listing.id, "b");
        assert_eq!(kept.shops[0].items[0].worth, Some(None));
    }

    /// A Prospero's Coin as the trade site lists one (its details from a
    /// real listing): no properties or requirements after its name. It is
    /// searched for by its base, with its mods.
    #[test]
    fn an_item_with_nothing_after_its_name_keeps_its_base() {
        let coin = json!({
            "name": "", "typeLine": " Prospero's Coin - Harmony Within",
            "baseType": "Prospero's Coin", "ilvl": 81, "identified": true,
            "corrupted": true, "rarity": "Magic", "frameTypeId": "Magic",
            "properties": [{ "name": "[AssassinCoin|Coin]", "values": [], "displayMode": 0 }],
            "explicitMods": [
                { "description": "+11 to [Dexterity|Dexterity]",
                  "mods": [{ "name": "", "tier": "P2" }] },
                { "description": "37% of Damage is taken from Mana before Life",
                  "mods": [{ "name": "- Harmony Within", "tier": "S1" }] },
            ],
        });
        let item = parsed(&serde_json::from_value(coin).unwrap()).unwrap();
        assert_eq!(item.base_type.as_deref(), Some("Prospero's Coin"));
        assert_eq!(item.item_level, Some(81));
        assert_eq!(item.mods.len(), 2);
        // The same with a level needed: that line isn't the base either.
        let ring = json!({
            "name": "", "typeLine": "Ruby Ring", "baseType": "Ruby Ring", "ilvl": 80,
            "rarity": "Normal",
            "requirements": [{ "name": "Level", "values": [["60", 0]] }],
        });
        let item = parsed(&serde_json::from_value(ring).unwrap()).unwrap();
        assert_eq!(item.base_type.as_deref(), Some("Ruby Ring"));
        assert_eq!(item.item_level, Some(80));
    }

    #[test]
    fn a_price_is_judged_against_what_sells() {
        let says = |j: Judged| (j.verdict, j.suggest);
        assert_eq!(
            says(ring(10.0, worth(40.0, 50.0), 0)),
            (Verdict::TooCheap, Some(50.0))
        );
        assert_eq!(
            says(ring(90.0, worth(40.0, 50.0), 0)),
            (Verdict::TooDear, Some(50.0))
        );
        assert_eq!(
            says(ring(50.0, worth(40.0, 50.0), 0)),
            (Verdict::Fine, None)
        );
        // Days later the same fair price has not sold: down to what does.
        assert_eq!(
            says(ring(50.0, worth(40.0, 50.0), 80 * HOUR)),
            (Verdict::Sitting, Some(40.0))
        );
        assert_eq!(
            says(ring(40.0, worth(40.0, 50.0), 80 * HOUR)),
            (Verdict::Fine, None)
        );
    }

    #[test]
    fn an_unsure_or_lower_bound_estimate_says_less() {
        let unsure = Worth {
            unsure: true,
            ..worth(40.0, 50.0)
        };
        // Off, but not by enough to say so on such figures: not "good".
        assert_eq!(ring(30.0, unsure.clone(), 0).verdict, Verdict::Unknown);
        assert_eq!(ring(80.0, unsure.clone(), 0).verdict, Verdict::Unknown);
        assert_eq!(ring(45.0, unsure.clone(), 0).verdict, Verdict::Fine);
        // Far too cheap even so: up to what sells soon, not to the top.
        let j = ring(10.0, unsure.clone(), 0);
        assert_eq!((j.verdict, j.suggest), (Verdict::TooCheap, Some(40.0)));
        // A better one on sale for the fair price settles "too dear".
        let capped = Worth {
            capped: true,
            ..unsure
        };
        let j = ring(80.0, capped, 0);
        assert_eq!((j.verdict, j.suggest), (Verdict::TooDear, Some(50.0)));
        let least = Worth {
            at_least: true,
            ..worth(40.0, 50.0)
        };
        assert_eq!(ring(500.0, least.clone(), 0).verdict, Verdict::Unknown);
        assert_eq!(ring(10.0, least, 0).verdict, Verdict::TooCheap);
    }

    #[test]
    fn an_item_that_left_is_asked_about_once() {
        let mut shop = Shop::default();
        let both = vec![
            listing("a", "Ruby Ring", 50.0),
            listing("b", "Gold Ring", 5.0),
        ];
        shop.update(reading(both), at(NOW));
        shop.priced("a", Some(worth(40.0, 50.0)), None, at(NOW));
        shop.update(
            reading(vec![listing("b", "Gold Ring", 5.0)]),
            at(NOW + 2 * HOUR),
        );
        assert_eq!(shop.gone.len(), 1);
        shop.answer("a", true);
        assert_eq!((shop.gone.len(), shop.sales.len()), (0, 1));
        let sale = &shop.sales[0];
        assert_eq!(
            (sale.ask, sale.fair, sale.took),
            (Some(50.0), Some(50.0), 2 * HOUR)
        );
        // Taken out, not sold: nothing learnt.
        shop.update(reading(vec![]), at(NOW + 3 * HOUR));
        shop.answer("b", false);
        assert_eq!((shop.gone.len(), shop.sales.len()), (0, 1));
    }

    #[test]
    fn a_reading_with_listings_missing_calls_nothing_sold() {
        let mut shop = Shop::default();
        shop.update(reading(vec![listing("a", "Ruby Ring", 50.0)]), at(NOW));
        let partial = Reading {
            missing: 1,
            ..Reading::default()
        };
        shop.update(partial, at(NOW + HOUR));
        assert_eq!((shop.items.len(), shop.gone.len()), (1, 0));
    }

    #[test]
    fn an_item_moved_repriced_or_put_back_is_the_same_one() {
        let mut shop = Shop::default();
        shop.update(reading(vec![listing("a", "Ruby Ring", 50.0)]), at(NOW));
        shop.priced("a", Some(worth(40.0, 50.0)), None, at(NOW));
        // Another id, the same item and price: still the same time on sale.
        shop.update(
            reading(vec![listing("a2", "Ruby Ring", 50.0)]),
            at(NOW + HOUR),
        );
        assert_eq!((shop.gone.len(), shop.items[0].since), (0, NOW));
        assert!(shop.items[0].worth.is_some());
        // Repriced: the clock starts again, its check stays.
        shop.update(
            reading(vec![listing("a2", "Ruby Ring", 45.0)]),
            at(NOW + 2 * HOUR),
        );
        assert_eq!(shop.items[0].since, NOW + 2 * HOUR);
        assert!(shop.items[0].worth.is_some());
        // Out and back in: the question goes away.
        shop.update(reading(vec![]), at(NOW + 3 * HOUR));
        assert_eq!(shop.gone.len(), 1);
        shop.update(
            reading(vec![listing("a3", "Ruby Ring", 45.0)]),
            at(NOW + 4 * HOUR),
        );
        assert_eq!((shop.gone.len(), shop.items.len()), (0, 1));
    }

    #[test]
    fn the_dearest_unpriced_item_comes_first_then_the_oldest_price() {
        let mut shop = Shop::default();
        let all = vec![
            listing("a", "Ruby Ring", 5.0),
            listing("b", "Gold Ring", 50.0),
            listing("c", "Iron Ring", 20.0),
        ];
        shop.update(reading(all), at(NOW));
        let next = |s: &Shop, t: u64| s.next(at(t), |_| false).map(|i| i.listing.id.clone());
        assert_eq!(next(&shop, NOW).as_deref(), Some("b"));
        shop.priced("b", None, None, at(NOW));
        assert_eq!(next(&shop, NOW).as_deref(), Some("c"));
        shop.priced("c", None, None, at(NOW + 60));
        shop.priced("a", None, None, at(NOW + 120));
        assert_eq!(next(&shop, NOW + HOUR), None);
        assert_eq!(next(&shop, NOW + 13 * HOUR).as_deref(), Some("b"));
    }

    fn sale(ask: f64, fair: f64, took: u64) -> Sale {
        Sale {
            title: "x".into(),
            ask: Some(ask),
            fair: Some(fair),
            took,
            at: NOW,
        }
    }

    #[test]
    fn confirmed_sales_move_the_suggestions() {
        let mut shop = Shop::default();
        shop.update(reading(vec![listing("a", "Ruby Ring", 100.0)]), at(NOW));
        shop.priced("a", Some(worth(90.0, 100.0)), None, at(NOW));
        shop.sales = vec![sale(80.0, 100.0, 5 * HOUR); 4];
        assert_eq!(shop.lean(), None, "four are no pattern");
        // Sold at once, cheap: no word on what buyers would have paid.
        shop.sales.push(sale(10.0, 100.0, 60));
        assert_eq!(shop.lean(), None);
        shop.sales.push(sale(60.0, 100.0, 5 * HOUR));
        assert_eq!(shop.lean(), Some((0.8, 5)));
        let j = shop.judge(&shop.items[0], at(NOW + 80 * HOUR));
        assert_eq!((j.verdict, j.suggest), (Verdict::Sitting, Some(72.0)));
    }

    #[test]
    fn suggestions_are_prices_a_seller_would_type() {
        assert_eq!(tidy(0.3, Some(200.0)), 1.0);
        assert_eq!(tidy(7.4, Some(200.0)), 7.0);
        assert_eq!(tidy(137.0, Some(200.0)), 140.0);
        assert_eq!(tidy(190.0, Some(200.0)), 200.0, "a divine");
        assert_eq!(tidy(300.0, Some(200.0)), 300.0, "one and a half");
        assert_eq!(tidy(1010.0, Some(200.0)), 1000.0, "five divines");
        assert_eq!(shown(1000.0, Some(200.0)).to_string(), "5 div");
    }

    /// A search that found more than the site sorts is no sure price.
    #[test]
    fn too_many_found_or_far_apart_is_unsure() {
        let rates = crate::price::tests::rates();
        let found: Vec<FetchResult> = (0..10)
            .map(|i| {
                serde_json::from_value(json!({
                    "id": format!("i{i}"),
                    "listing": {
                        "account": { "name": format!("S{i}#1") }, "fee": 9,
                        "price": { "amount": 5, "currency": "exalted" },
                    },
                    "item": { "typeLine": "Djinn Barya", "baseType": "Djinn Barya" },
                }))
                .unwrap()
            })
            .collect();
        let summary = |total| {
            crate::price::summarize(
                &found,
                total,
                false,
                Some(&rates),
                "exalted",
                at(NOW),
                Default::default(),
            )
        };
        let unsure = |total| Worth::from_summary(&summary(total), &rates).unwrap().unsure;
        assert!(!unsure(40));
        assert!(unsure(10_000));

        // Six sellers whose prices each look normal, yet the fair price is
        // far over what sells soon.
        let wide = |fast: f64| {
            let mut s = summary(40);
            let e = s.estimate.as_mut().unwrap();
            e.fast.amount = fast;
            e.fair.amount = 341.0;
            Worth::from_summary(&s, &rates).unwrap().unsure
        };
        assert!(wide(139.0));
        assert!(!wide(200.0));
    }

    #[test]
    fn listed_items_read_as_a_price_check_reads_them() {
        use crate::item::Rarity;
        use crate::route::{Route, route};
        let read = |v: Value| parsed(&serde_json::from_value(v).unwrap()).unwrap();
        let barya = read(json!({
            "typeLine": "Djinn Barya", "baseType": "Djinn Barya", "ilvl": 81,
            "frameTypeId": "Currency",
            "properties": [
                { "name": "Area Level", "values": [["80", 0]], "displayMode": 0 },
                { "name": "Number of Trials", "values": [["4", 0]], "displayMode": 0 },
            ],
        }));
        assert_eq!(
            (barya.name.as_str(), &barya.rarity),
            ("Djinn Barya", &Rarity::Currency)
        );
        // Among those that open as high an area: the campaign's are others.
        let options = crate::query::QueryOptions::from_config(&crate::Config::default(), None);
        let request = crate::query::build(&barya, &options).to_request();
        let request = serde_json::to_value(request).unwrap();
        assert_eq!(
            request["query"]["filters"]["misc_filters"]["filters"]["area_level"]["min"],
            80.0
        );
        let orbs = read(json!({
            "typeLine": "Chaos Orb", "baseType": "Chaos Orb", "frameTypeId": "Currency",
            "properties": [
                { "name": "[StackSize|Stack Size]", "values": [["7/20", 0]], "displayMode": 0 },
            ],
        }));
        assert_eq!(orbs.stack_size.as_ref().unwrap().value, 7);
        assert!(matches!(route(&orbs), Route::Exchange { .. }));
        let recorded: crate::trade::FetchResponse = serde_json::from_str(include_str!(
            "../../../fixtures/http/trade/fetch_recorded.json"
        ))
        .unwrap();
        let dagger = parsed(&recorded.result[0].as_ref().unwrap().item).unwrap();
        assert_eq!(category::trade_category(&dagger), Some("weapon.dagger"));
        assert_eq!(dagger.mods.len(), 4);
    }

    #[test]
    fn shops_are_kept_apart_by_account_and_league() {
        let mut shops = Shops::default();
        shops.of("Me#1", "A").read = 5;
        shops.of("me#1", "B").read = 9;
        shops.of("Them#2", "A").read = 99;
        assert_eq!(shops.shops.len(), 3);
        assert_eq!(shops.latest("ME#1").unwrap().league, "B");
        let json = serde_json::to_string(&shops).unwrap();
        assert_eq!(Shops::from_json(&json).unwrap(), shops);
    }

    fn ids(range: std::ops::Range<usize>) -> Vec<String> {
        range.map(|i| format!("id{i}")).collect()
    }

    #[test]
    fn the_search_names_the_seller_and_nothing_narrower() {
        let found = Found::default();
        let request = request("Seller#1234", found.next_search().unwrap());
        assert_eq!(
            request,
            json!({
                "query": {
                    "status": { "option": "any" },
                    "stats": [{ "type": "and", "filters": [] }],
                    "filters": {
                        "trade_filters": { "filters": { "account": { "input": "Seller#1234" } } }
                    },
                },
                "sort": { "price": "asc" },
            })
        );
    }

    #[test]
    fn a_small_shop_takes_one_search_and_an_empty_one_too() {
        let mut found = Found::default();
        found.take(&ids(0..37), 37);
        assert_eq!((found.next_search(), found.missing()), (None, 0));
        let mut none = Found::default();
        none.take(&[], 0);
        assert_eq!((none.next_search(), none.missing()), (None, 0));
    }

    #[test]
    fn a_large_shop_is_asked_for_from_both_ends_without_doubles() {
        let mut found = Found::default();
        found.take(&ids(0..100), 150);
        let next = found.next_search().unwrap();
        assert_eq!(request("a", next)["sort"]["price"], "desc");
        let mut dearest = ids(50..150);
        dearest.reverse();
        found.take(&dearest, 150);
        assert_eq!((found.ids.len(), found.next_search()), (150, None));
    }

    #[test]
    fn what_no_search_shows_is_counted() {
        let mut found = Found::default();
        while found.next_search().is_some() {
            found.take(&ids(0..100), 1000);
        }
        assert_eq!(found.missing(), 900);
    }
}
