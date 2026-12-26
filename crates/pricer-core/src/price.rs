//! Prices: currency conversion with poe.ninja's rates, and the summary of a
//! trade search's listings.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::estimate::{self, Estimate, LeftOut, SearchFacts};
use crate::ninja::{ExchangeOverview, ItemOverview, Sparkline, UniqueLine};
use crate::trade::{FetchResult, ItemDetails};

/// What every currency is worth, from poe.ninja's `Currency` overview: the
/// one table that converts a listing's price into the display currency.
// Deserialize too: a backtest sample keeps the rates it was taken under
// (`crate::backtest::Sample`), so a replay converts prices as they were then.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rates {
    /// The currency values are given in (`divine`).
    primary: String,
    /// Currency id (the trade site's short id) -> its value in `primary`.
    value: HashMap<String, f64>,
    /// Currency id -> its name.
    names: HashMap<String, String>,
}

/// The currency shown once a price reaches one of it (EE2 shows divines so).
pub const BIG_CURRENCY: &str = "divine";

impl Rates {
    /// The rates in a `Currency` overview; `None` if it has no prices.
    pub fn from_overview(overview: &ExchangeOverview) -> Option<Self> {
        let core = &overview.core;
        if core.primary.is_empty() {
            return None;
        }
        let mut value: HashMap<String, f64> = overview
            .lines
            .iter()
            .filter(|l| l.primary_value > 0.0)
            .map(|l| (l.id.clone(), l.primary_value))
            .collect();
        for (id, per_primary) in &core.rates {
            if *per_primary > 0.0 {
                value.entry(id.clone()).or_insert(1.0 / per_primary);
            }
        }
        value.insert(core.primary.clone(), 1.0);
        if value.len() < 2 {
            return None;
        }
        let names = overview
            .items
            .iter()
            .chain(&core.items)
            .map(|i| (i.id.clone(), i.name.clone()))
            .collect();
        Some(Self {
            primary: core.primary.clone(),
            value,
            names,
        })
    }

    pub fn primary(&self) -> &str {
        &self.primary
    }

    /// What `amount` of `currency` is worth in the primary currency.
    pub fn to_primary(&self, amount: f64, currency: &str) -> Option<f64> {
        self.value.get(currency).map(|v| amount * v)
    }

    /// `value` (in the primary currency) as `currency`.
    pub fn from_primary(&self, value: f64, currency: &str) -> Option<Money> {
        let each = self.value.get(currency)?;
        Some(Money {
            amount: value / each,
            currency: currency.to_owned(),
        })
    }

    /// How a value (in the primary currency) is shown: in divines once it is
    /// worth one, else in `display`.
    pub fn show(&self, value: f64, display: &str) -> Option<Money> {
        if value
            >= self
                .value
                .get(BIG_CURRENCY)
                .copied()
                .unwrap_or(f64::INFINITY)
        {
            return self.from_primary(value, BIG_CURRENCY);
        }
        self.from_primary(value, display)
            .or_else(|| self.from_primary(value, &self.primary))
    }

    pub fn name(&self, id: &str) -> Option<&str> {
        self.names.get(id).map(String::as_str)
    }
}

/// An amount of one currency, by its trade site id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Money {
    pub amount: f64,
    pub currency: String,
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {}",
            amount_text(self.amount),
            short_name(&self.currency)
        )
    }
}

/// An amount with as many digits as it needs: 1240, 37.5, 0.85, and two
/// significant ones below a tenth (0.0021).
pub fn amount_text(amount: f64) -> String {
    let text = if amount >= 100.0 {
        format!("{amount:.0}")
    } else if amount >= 10.0 {
        format!("{amount:.1}")
    } else if amount >= 0.1 {
        format!("{amount:.2}")
    } else {
        let digits = (-amount.abs().log10()).ceil().clamp(0.0, 10.0) as usize + 1;
        format!("{amount:.digits$}")
    };
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

/// The short names players write prices in; other ids as they are.
fn short_name(id: &str) -> &str {
    match id {
        "exalted" => "ex",
        "divine" => "div",
        "chaos" => "c",
        other => other,
    }
}

/// One listing as the summary shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listing {
    /// The price as listed.
    pub price: Money,
    /// The price in the display currency, if the rates are known.
    pub shown: Option<Money>,
    #[serde(skip)]
    value: Option<f64>,
    pub account: String,
    /// Whether the seller was online, away or offline when the search ran.
    pub seller: Seller,
    /// It can be bought at once from the seller's hideout (it has a fee).
    pub instant: bool,
    /// How many times the seller listed it at this price (EE2's "x N"):
    /// each account shows once, at its cheapest.
    pub listed_times: u32,
    pub age: Option<Duration>,
    pub item_level: Option<u32>,
    pub corrupted: bool,
    /// The item itself, for a closer look.
    pub details: ItemDetails,
    /// Why the estimate doesn't count it, if it doesn't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_out: Option<LeftOut>,
    /// How its rolls compare with the item's (set once the search is known).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub versus: Option<crate::versus::Versus>,
    /// The trade site's listing it was made from: what "Travel to Hideout"
    /// finds it by again ([`crate::hideout`]). Not written out: the summary's
    /// JSON (snapshots, `check --json`) is what a person reads, and this is
    /// the site's raw answer.
    #[serde(skip)]
    pub result: Option<Box<crate::trade::FetchResult>>,
}

impl Listing {
    /// The price in the primary currency, if the rates are known.
    pub(crate) fn value(&self) -> Option<f64> {
        self.value
    }

    /// The price as listed, when `shown` converted it from another currency
    /// (so it is worth showing beside it); `None` when both are in the same
    /// currency, or nothing was converted.
    pub fn converted_from(&self) -> Option<&Money> {
        self.shown
            .as_ref()
            .filter(|shown| shown.currency != self.price.currency)
            .map(|_| &self.price)
    }
}

/// A seller's state when the search ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Seller {
    Online,
    Afk,
    Offline,
}

impl Seller {
    pub(crate) fn of(account: &crate::trade::Account) -> Self {
        match &account.online {
            Some(o) if o.status.as_deref() == Some("afk") => Self::Afk,
            Some(_) => Self::Online,
            None => Self::Offline,
        }
    }
}

/// The listings of a search, cheapest first, one an account.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Summary {
    /// The cheapest listing, as listed (bait and mistakes included).
    pub lowest: Option<Money>,
    /// What the item would likely sell for, from the listings that look real.
    pub estimate: Option<Estimate>,
    /// How many items the search matched in all.
    pub total: u64,
    /// The search matched too many to count exactly.
    pub inexact: bool,
    pub listings: Vec<Listing>,
    /// Most listings are in person and ask for a token amount of some lesser
    /// currency: likely price fixing, which a filter on exalted and divine
    /// prices avoids. Never said of instant buyouts ([`is_token`]).
    pub price_fixed: bool,
    /// Worth nothing much: it won't sell, so vendor it ([`Summary::worthless_why`]).
    pub worthless: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worthless_why: Option<Worthless>,
    /// Mods the dearer listings have and the cheaper ones don't.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub drivers: Vec<crate::drivers::Driver>,
}

/// Why an item is worthless.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Worthless {
    /// A low-level item, not a unique, most of whose listings ask the least
    /// anyone asks (and so not price fixing, which it isn't then called).
    LowLevel,
    /// Several sellers offer it for one Transmutation or Augmentation, at
    /// any level: nobody wants it.
    Floor { sellers: usize },
    /// Its estimate is [`UNSELLABLE_EXALTED`] or less: in the endgame an
    /// item worth that never actually sells (the user, 2026-12-14).
    Unsellable,
}

/// An item whose fair price is at most this many exalted orbs won't sell.
pub const UNSELLABLE_EXALTED: f64 = 1.0;

/// The currencies real prices are asked in.
pub(crate) const PRICE_CURRENCIES: [&str; 3] = ["exalted", "divine", "chaos"];
/// Price fixing is called once there are this many listings...
const FIXING_MIN_LISTINGS: usize = 8;
/// ...and fewer than one in this many is priced in [`PRICE_CURRENCIES`].
const FIXING_SHARE: usize = 4;

/// The floor: what's asked for an item nobody wants, one of these or less.
/// Several sellers there, at any item level, mean the item is worthless:
/// not bait, and not price fixing (that is a token amount of a dearer
/// currency, a regal say). The user's rule, 2026-12-14.
const FLOOR_CURRENCIES: [&str; 4] = ["transmute", "aug", "transmutation-shard", "wisdom"];
/// At least this many sellers at the floor...
const FLOOR_SELLERS: usize = 3;
/// ...and at least one listing in this many.
const FLOOR_SHARE: usize = 3;

/// How many sellers ask the floor, if they make the item worthless: at
/// least [`FLOOR_SELLERS`], and a [`FLOOR_SHARE`]th of the listings.
fn floor_sellers(listings: &[Listing]) -> usize {
    let floor = listings
        .iter()
        .filter(|l| FLOOR_CURRENCIES.contains(&l.price.currency.as_str()) && l.price.amount <= 1.0)
        .count();
    if floor >= FLOOR_SELLERS && floor * FLOOR_SHARE >= listings.len() {
        floor
    } else {
        0
    }
}

/// Below this item level an item rolls only low tiers (the early
/// campaign), so a floor price is what it's worth.
pub const WORTHLESS_BELOW_ILVL: u32 = 45;
/// The floor: listings asking at most this many exalted orbs.
const FLOOR_EXALTED: f64 = 2.0;

/// Whether the item is worth nothing much: low-level, not a unique, and at
/// least three in four of its (at least [`FIXING_MIN_LISTINGS`]) listings
/// ask no more than the floor.
fn worthless(
    listings: &[Listing],
    plan: Option<&crate::query::QueryPlan>,
    rates: Option<&Rates>,
) -> bool {
    let low = plan.is_some_and(|p| {
        p.rarity != Some("unique")
            && p.item_level
                .as_ref()
                .is_some_and(|f| f.value < WORTHLESS_BELOW_ILVL)
    });
    let Some(floor) = rates.and_then(|r| r.to_primary(FLOOR_EXALTED, "exalted")) else {
        return false;
    };
    let cheap = listings
        .iter()
        .filter(|l| l.value.is_some_and(|v| v <= floor * 1.0001))
        .count();
    low && listings.len() >= FIXING_MIN_LISTINGS && cheap * 4 >= listings.len() * 3
}

/// What the panel and `check` say of a [`Summary::worthless`] item.
pub fn worthless_text(why: Option<Worthless>, plan: Option<&crate::query::QueryPlan>) -> String {
    match why {
        Some(Worthless::Floor { sellers }) => {
            return format!(
                "Trash: {sellers} sellers ask one Transmutation or Augmentation \
                 (or less). Vendor it."
            );
        }
        Some(Worthless::Unsellable) => {
            return "Trash: worth about an exalted or less, and items at that price \
                    don't sell. Vendor it."
                .to_owned();
        }
        Some(Worthless::LowLevel) | None => {}
    }
    let level = plan
        .and_then(|p| p.item_level.as_ref())
        .map(|f| format!(" (item level {})", f.value))
        .unwrap_or_default();
    format!(
        "Trash: a low-level item{level}, and most listings ask the least anyone asks. \
         Vendor it."
    )
}

/// Whether an estimate is too low to sell: its fair price at most
/// [`UNSELLABLE_EXALTED`]. Not when it is only a lower bound (a stat was
/// dropped to find listings, so the item may be worth more).
fn unsellable(estimate: &Estimate, rates: Option<&Rates>) -> bool {
    if estimate.at_least {
        return false;
    }
    let fair = &estimate.fair;
    let (Some(rates), true) = (rates, fair.amount.is_finite()) else {
        return fair.currency == "exalted" && fair.amount <= UNSELLABLE_EXALTED;
    };
    match (
        rates.to_primary(fair.amount, &fair.currency),
        rates.to_primary(UNSELLABLE_EXALTED, "exalted"),
    ) {
        (Some(fair), Some(limit)) => fair <= limit * 1.0001,
        _ => false,
    }
}

/// Whether a listing's price looks like a token: in person, asked in a
/// currency other than [`PRICE_CURRENCIES`] and, by `rates`, worth less than
/// a divine (or of no known worth). A mirror is a real price.
///
/// An instant buyout never is, whatever its currency: price fixing works by
/// listing low and then not answering buyers, and an instant buyout sells to
/// whoever comes, so its price is one the item can be had for. (Ches,
/// 2026-12-26: price fixing "really isn't a thing anymore" there. In-person
/// listings, searched when instant buyout finds too few, keep the rule: their
/// sellers can still not answer.)
pub(crate) fn is_token(l: &Listing, rates: Option<&Rates>) -> bool {
    if l.instant || PRICE_CURRENCIES.contains(&l.price.currency.as_str()) {
        return false;
    }
    let divine = rates.and_then(|r| r.to_primary(1.0, "divine"));
    match (l.value, divine) {
        (Some(value), Some(divine)) => value < divine,
        _ => true,
    }
}

/// Whether listings look price-fixed (adapted from EE2's
/// `isLikelyPriceFixed`, which looks at more listings than a check fetches).
pub fn likely_price_fixed(listings: &[Listing], rates: Option<&Rates>) -> bool {
    let real = listings.iter().filter(|l| !is_token(l, rates)).count();
    listings.len() >= FIXING_MIN_LISTINGS && real * FIXING_SHARE < listings.len()
}

/// Sums up fetched listings. Unpriced listings are left out, and each account
/// keeps only its cheapest. Without `rates`, prices stay as listed, in the
/// site's own order (it sorts by price). `facts` say how the search went,
/// for the estimate's confidence.
pub fn summarize(
    results: &[FetchResult],
    total: u64,
    inexact: bool,
    rates: Option<&Rates>,
    display: &str,
    now: SystemTime,
    facts: SearchFacts,
) -> Summary {
    let mut listings: Vec<Listing> = results
        .iter()
        .filter_map(|r| {
            let price = r.listing.price.as_ref().filter(|p| p.amount > 0.0)?;
            let price = Money {
                amount: price.amount,
                currency: price.currency.clone(),
            };
            let value = rates.and_then(|r| r.to_primary(price.amount, &price.currency));
            Some(Listing {
                shown: value.and_then(|v| rates?.show(v, display)),
                value,
                price,
                account: r.listing.account.name.clone(),
                age: listing_age(r.listing.indexed.as_deref(), now),
                seller: Seller::of(&r.listing.account),
                instant: r.listing.fee.is_some(),
                listed_times: 1,
                item_level: r.item.ilvl,
                corrupted: r.item.corrupted,
                details: r.item.details(),
                left_out: None,
                versus: None,
                result: Some(Box::new(r.clone())),
            })
        })
        .collect();
    if listings.iter().all(|l| l.value.is_some()) {
        listings.sort_by(|a, b| {
            a.value
                .partial_cmp(&b.value)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    // How many times each account listed each price.
    let mut times: HashMap<(String, String, u64), u32> = HashMap::new();
    let key = |l: &Listing| {
        (
            l.account.clone(),
            l.price.currency.clone(),
            l.price.amount.to_bits(),
        )
    };
    for l in &listings {
        *times.entry(key(l)).or_default() += 1;
    }
    let mut seen = HashSet::new();
    listings.retain(|l| l.account.is_empty() || seen.insert(l.account.clone()));
    for l in listings.iter_mut().filter(|l| !l.account.is_empty()) {
        l.listed_times = times[&key(l)];
    }

    let lowest = listings
        .first()
        .map(|l| l.shown.clone().unwrap_or_else(|| l.price.clone()));
    if let Some(plan) = facts.plan {
        for l in &mut listings {
            l.versus = Some(crate::versus::compare(plan, &l.details));
        }
    }
    let plan = facts.plan;
    let sellers = floor_sellers(&listings);
    let mut worthless_why = if sellers > 0 {
        Some(Worthless::Floor { sellers })
    } else if worthless(&listings, plan, rates) {
        Some(Worthless::LowLevel)
    } else {
        None
    };
    // Token prices on a worthless item are its price, not price fixing.
    let price_fixed = likely_price_fixed(&listings, rates) && worthless_why.is_none();
    let estimate = estimate::estimate(
        &mut listings,
        price_fixed,
        worthless_why.is_some(),
        facts,
        rates,
        display,
    );
    if worthless_why.is_none() && estimate.as_ref().is_some_and(|e| unsellable(e, rates)) {
        worthless_why = Some(Worthless::Unsellable);
    }
    let drivers = plan.map_or_else(Vec::new, |p| crate::drivers::drivers(p, &listings));
    Summary {
        lowest,
        estimate,
        total,
        inexact,
        price_fixed,
        worthless: worthless_why.is_some(),
        worthless_why,
        drivers,
        listings,
    }
}

/// How long ago a listing was indexed (`indexed`, the site's time), as of
/// `now`: a time a little ahead of this PC's clock is now, not unknown.
pub fn listing_age(indexed: Option<&str>, now: SystemTime) -> Option<Duration> {
    let at = parse_time(indexed?)?;
    Some(now.duration_since(at).unwrap_or_default())
}

/// The trade site's listing times, `2026-12-10T18:22:04Z` (fractions and
/// offsets allowed: `+01:00`, `+0100` or `+01`).
pub fn parse_time(text: &str) -> Option<SystemTime> {
    let text = text.trim();
    let (date, time) = text.split_once(['T', ' '])?;
    let mut d = date.split('-').map(|p| p.parse::<i64>());
    let (year, month, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let zone_at = time.find(['Z', '+', '-']).unwrap_or(time.len());
    let (clock, zone) = time.split_at(zone_at);
    let mut c = clock.split(':');
    let (hour, minute) = (
        c.next()?.parse::<i64>().ok()?,
        c.next()?.parse::<i64>().ok()?,
    );
    let second = c
        .next()
        .map_or(Some(0.0), |s| s.parse::<f64>().ok())?
        .floor() as i64;
    let offset = match zone {
        "" | "Z" => 0,
        z => {
            let sign = if z.starts_with('-') { -1 } else { 1 };
            // `hh:mm`, `hhmm` (ISO 8601's basic format) or `hh`.
            let digits = &z[1..];
            if !digits.bytes().all(|b| b.is_ascii_digit() || b == b':') {
                return None;
            }
            let (h, m) = match (digits.len(), digits.split_once(':')) {
                (5, Some((h, m))) => (h, m),
                (4, None) => digits.split_at(2),
                (2, None) => (digits, "00"),
                _ => return None,
            };
            let two = |s: &str| {
                if s.len() == 2 {
                    s.parse::<i64>().ok()
                } else {
                    None
                }
            };
            let (h, m) = (two(h)?, two(m)?);
            if h > 23 || m > 59 {
                return None;
            }
            sign * (h * 3600 + m * 60)
        }
    };
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let unix =
        days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset;
    u64::try_from(unix)
        .ok()
        .map(|s| UNIX_EPOCH + Duration::from_secs(s))
}

/// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// "now", "45m", "3h", "12d".
pub fn age_text(age: Duration) -> String {
    let s = age.as_secs();
    match s {
        0..60 => "now".into(),
        60..3600 => format!("{}m", s / 60),
        3600..86_400 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86_400),
    }
}

/// A price from poe.ninja.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NinjaPrice {
    pub name: String,
    /// One item's value in the overview's primary currency.
    pub value: f64,
    pub volume: Option<f64>,
    pub listing_count: Option<u32>,
    pub variant: Option<String>,
    /// How the price moved over the last week, when poe.ninja says.
    pub trend: Option<Sparkline>,
}

/// A unique with fewer listings than this on poe.ninja has a thin market.
pub const THIN_LISTINGS: u32 = 5;
/// A stackable whose traded volume is under this many of it (volume / price)
/// has a thin market. poe.ninja's volume comes in sixths of a unit (it looks
/// like an hourly average over a few hours, but it isn't documented), so
/// this is one or two trades in its window.
pub const THIN_TRADED: f64 = 0.5;

/// Why a poe.ninja price stands on little, if it does.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Thin {
    /// A unique seen in only this many listings.
    FewListings { listings: u32 },
    /// A stackable barely traded: about this many units in poe.ninja's
    /// window (volume / price).
    LittleTraded { units: f64 },
}

impl Thin {
    /// One line for the panel or the CLI.
    pub fn text(&self) -> String {
        match self {
            Self::FewListings { listings: 1 } => {
                "Only 1 listing on poe.ninja: the price may be far off.".to_owned()
            }
            Self::FewListings { listings } => {
                format!("Only {listings} listings on poe.ninja: the price may be off.")
            }
            Self::LittleTraded { .. } => {
                "Rarely traded lately on poe.ninja: the price may be off.".to_owned()
            }
        }
    }
}

impl NinjaPrice {
    /// Whether the price comes from a thin market: a unique with fewer than
    /// [`THIN_LISTINGS`] listings, a stackable with less than
    /// [`THIN_TRADED`] traded. Unknown counts don't count as thin.
    pub fn thin(&self) -> Option<Thin> {
        if let Some(n) = self.listing_count.filter(|&n| n < THIN_LISTINGS) {
            return Some(Thin::FewListings { listings: n });
        }
        thin_traded(self.volume, self.value)
    }
}

/// [`Thin::LittleTraded`] for a volume and price in one currency.
pub fn thin_traded(volume: Option<f64>, value: f64) -> Option<Thin> {
    let units = volume? / value;
    (value > 0.0 && units.is_finite() && units < THIN_TRADED)
        .then_some(Thin::LittleTraded { units })
}

/// A trend worth showing: one with a total change.
fn trend(s: Option<&Sparkline>) -> Option<Sparkline> {
    s.filter(|s| s.total_change.is_some_and(f64::is_finite))
        .cloned()
}

/// The line for a stackable named `name`.
pub fn exchange_price(overview: &ExchangeOverview, name: &str) -> Option<NinjaPrice> {
    let (item, line) = overview.by_name(name)?;
    (line.primary_value > 0.0).then(|| NinjaPrice {
        name: item.name.clone(),
        value: line.primary_value,
        volume: line.volume_primary_value,
        listing_count: None,
        variant: None,
        trend: trend(line.sparkline.as_ref()),
    })
}

/// The line for a unique: by name, on its base when the line names one,
/// corrupted or not as the item is when lines differ so, and then the one
/// with the most listings.
pub fn unique_price(
    overview: &ItemOverview,
    name: &str,
    base: Option<&str>,
    corrupted: bool,
) -> Option<NinjaPrice> {
    let lines = overview.lines.iter().filter(|l| {
        l.name.eq_ignore_ascii_case(name)
            && l.primary_value > 0.0
            && (l.base_type.is_empty() || base.is_none_or(|b| l.base_type.eq_ignore_ascii_case(b)))
    });
    let lines: Vec<&UniqueLine> = lines.collect();
    let same_state: Vec<&UniqueLine> = lines
        .iter()
        .copied()
        .filter(|l| l.corrupted.unwrap_or(false) == corrupted)
        .collect();
    let pool = if same_state.is_empty() {
        lines
    } else {
        same_state
    };
    let line = pool
        .into_iter()
        .max_by_key(|l| l.listing_count.unwrap_or(0))?;
    Some(NinjaPrice {
        name: line.name.clone(),
        value: line.primary_value,
        volume: None,
        listing_count: line.listing_count,
        variant: line.variant.clone(),
        trend: trend(line.sparkline.as_ref()),
    })
}

#[cfg(test)]
pub(crate) mod tests {

    #[test]
    fn thin_markets_are_few_listings_or_little_traded() {
        let p = |volume, listing_count| NinjaPrice {
            name: "x".into(),
            value: 6.0,
            volume,
            listing_count,
            variant: None,
            trend: None,
        };
        assert_eq!(
            p(None, Some(1)).thin(),
            Some(Thin::FewListings { listings: 1 })
        );
        assert_eq!(
            p(None, Some(4)).thin(),
            Some(Thin::FewListings { listings: 4 })
        );
        assert_eq!(p(None, Some(5)).thin(), None, "five listings is enough");
        // 1 of a 6 ex item traded: a sixth of a unit.
        assert_eq!(
            p(Some(1.0), None).thin(),
            Some(Thin::LittleTraded { units: 1.0 / 6.0 })
        );
        assert_eq!(p(Some(3.0), None).thin(), None, "half a unit is enough");
        assert_eq!(p(None, None).thin(), None, "unknown isn't thin");
        assert!(
            Thin::FewListings { listings: 1 }
                .text()
                .starts_with("Only 1 listing ")
        );
    }

    #[test]
    fn recorded_soul_cores_are_thin_and_divines_are_not() {
        let read = |name: &str| -> crate::ninja::ExchangeOverview {
            let path = format!(
                "{}/../../fixtures/http/ninja/{name}",
                env!("CARGO_MANIFEST_DIR")
            );
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
        };
        let cores = read("exchange_soul_cores.json");
        let thin = exchange_price(&cores, "Xopec's Soul Core of Power").unwrap();
        assert!(
            matches!(thin.thin(), Some(Thin::LittleTraded { .. })),
            "{thin:?}"
        );
        let currency = read("exchange_currency_more.json");
        assert_eq!(
            exchange_price(&currency, "Divine Orb").unwrap().thin(),
            None
        );
    }
    use super::*;
    use crate::trade::FetchResponse;

    fn overview(json: &str) -> ExchangeOverview {
        serde_json::from_str(json).unwrap()
    }

    pub(crate) fn rates() -> Rates {
        // A divine is 400 ex or 20 chaos; an annul is a tenth of a divine, a
        // transmute a thousandth.
        Rates::from_overview(&overview(
            r#"{"core":{"primary":"divine","rates":{"exalted":400,"chaos":20},
                "items":[{"id":"divine","name":"Divine Orb"},{"id":"exalted","name":"Exalted Orb"}]},
                "lines":[{"id":"annul","primaryValue":0.1},{"id":"transmute","primaryValue":0.001}],
                "items":[{"id":"annul","name":"Orb of Annulment"},
                    {"id":"transmute","name":"Orb of Transmutation"}]}"#,
        ))
        .unwrap()
    }

    #[test]
    fn prices_convert_through_the_primary_currency() {
        let r = rates();
        assert_eq!(r.to_primary(200.0, "exalted"), Some(0.5));
        assert_eq!(r.to_primary(2.0, "annul"), Some(0.2));
        assert_eq!(r.to_primary(1.0, "mirror"), None);
        assert_eq!(r.show(0.5, "exalted").unwrap().to_string(), "200 ex");
        assert_eq!(
            r.show(2.5, "exalted").unwrap().to_string(),
            "2.5 div",
            "a divine or more shows in divines"
        );
        assert_eq!(r.show(0.05, "chaos").unwrap().to_string(), "1 c");
        assert_eq!(
            r.show(0.5, "nothing").unwrap().to_string(),
            "0.5 div",
            "an unknown display falls back to the primary"
        );
        assert_eq!(r.name("annul"), Some("Orb of Annulment"));
        assert_eq!(
            Rates::from_overview(&overview(r#"{"core":{"primary":"divine"},"lines":[]}"#)),
            None,
            "no prices"
        );
    }

    #[test]
    fn amounts_show_the_digits_they_need() {
        assert_eq!(amount_text(1240.4), "1240");
        assert_eq!(amount_text(37.54), "37.5");
        assert_eq!(amount_text(3.0), "3");
        assert_eq!(amount_text(0.857), "0.86");
        assert_eq!(amount_text(0.002_14), "0.0021");
        assert_eq!(amount_text(0.000_253_9), "0.00025");
    }

    #[test]
    fn times_and_ages_read() {
        let t = parse_time("2026-12-10T18:22:04Z").unwrap();
        assert_eq!(
            t.duration_since(UNIX_EPOCH).unwrap().as_secs(),
            1_796_926_924
        );
        assert_eq!(parse_time("2026-12-10T19:22:04.512+01:00"), Some(t));
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(UNIX_EPOCH));
        assert_eq!(
            parse_time("2024-02-29T00:00:00Z")
                .unwrap()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            1_709_164_800
        );
        assert_eq!(parse_time("yesterday"), None);
        assert_eq!(parse_time("2026-13-10T18:22:04Z"), None);
        assert_eq!(age_text(Duration::from_secs(30)), "now");
        assert_eq!(age_text(Duration::from_secs(45 * 60)), "45m");
        assert_eq!(age_text(Duration::from_secs(3 * 3600 + 5)), "3h");
        assert_eq!(age_text(Duration::from_secs(12 * 86_400)), "12d");
    }

    #[test]
    fn offsets_without_colon() {
        let z = parse_time("2026-12-10T18:22:04Z").unwrap();
        assert_eq!(parse_time("2026-12-10T19:22:04+01:00"), Some(z));
        // ISO 8601's basic format: "+0100" is an hour, not a hundred.
        assert_eq!(parse_time("2026-12-10T19:22:04+0100"), Some(z));
        assert_eq!(parse_time("2026-12-10T17:52:04-0030"), Some(z));
        // Hours alone.
        assert_eq!(parse_time("2026-12-10T19:22:04+01"), Some(z));
        // Anything else isn't an offset.
        assert_eq!(parse_time("2026-12-10T19:22:04+100"), None);
        assert_eq!(parse_time("2026-12-10T19:22:04+010000"), None);
        assert_eq!(parse_time("2026-12-10T19:22:04+01:0"), None);
        assert_eq!(parse_time("2026-12-10T19:22:04+0160"), None);
    }

    fn listing(account: &str, amount: f64, currency: &str) -> String {
        format!(
            r#"{{"id":"x","listing":{{"indexed":"2026-12-10T18:00:00Z","account":{{"name":"{account}"}},
                "price":{{"type":"~price","amount":{amount},"currency":"{currency}"}}}},"item":{{"ilvl":80}}}}"#
        )
    }

    pub(crate) fn fetched(listings: &[String]) -> Vec<FetchResult> {
        let json = format!(r#"{{"result":[{}]}}"#, listings.join(","));
        serde_json::from_str::<FetchResponse>(&json)
            .unwrap()
            .result
            .into_iter()
            .flatten()
            .collect()
    }

    #[test]
    fn a_summary_sorts_by_value_and_keeps_each_account_s_cheapest() {
        let results = fetched(&[
            listing("a", 1.0, "divine"),
            listing("b", 100.0, "exalted"),
            listing("a", 40.0, "exalted"),
            listing("c", 1.0, "annul"),
            listing("d", 300.0, "exalted"),
            listing("e", 0.0, "exalted"),
        ]);
        let now = parse_time("2026-12-10T21:00:00Z").unwrap();
        let s = summarize(
            &results,
            57,
            false,
            Some(&rates()),
            "exalted",
            now,
            SearchFacts::default(),
        );
        let shown: Vec<String> = s
            .listings
            .iter()
            .map(|l| l.shown.as_ref().unwrap().to_string())
            .collect();
        assert_eq!(
            shown,
            ["40 ex", "40 ex", "100 ex", "300 ex"],
            "a's divine listing gave way to its cheaper one; e had no price"
        );
        assert_eq!(
            s.listings
                .iter()
                .map(|l| l.account.as_str())
                .collect::<Vec<_>>(),
            ["a", "c", "b", "d"]
        );
        let from: Vec<Option<String>> = s
            .listings
            .iter()
            .map(|l| l.converted_from().map(ToString::to_string))
            .collect();
        assert_eq!(
            from,
            [None, Some("1 annul".to_owned()), None, None],
            "only the annul listing was converted to exalted"
        );
        assert_eq!(s.lowest.unwrap().to_string(), "40 ex");
        assert!(s.estimate.is_some());
        assert_eq!(s.total, 57);
        assert_eq!(s.listings[0].age, Some(Duration::from_secs(3 * 3600)));
        assert_eq!(s.listings[0].item_level, Some(80));
    }

    /// A listing with more to it: `extra` goes into `listing`, `online` into
    /// `listing.account` (`null` for none).
    fn listing_with(
        account: &str,
        amount: f64,
        currency: &str,
        extra: &str,
        online: &str,
    ) -> String {
        format!(
            r#"{{"id":"x","listing":{{"indexed":"2026-12-10T18:00:00Z",{extra}
                "account":{{"name":"{account}","online":{online}}},
                "price":{{"type":"~price","amount":{amount},"currency":"{currency}"}}}},"item":{{}}}}"#
        )
    }

    #[test]
    fn rows_say_who_is_there_how_to_buy_and_how_often_it_was_listed() {
        let online = r#"{"league":"Standard"}"#;
        let afk = r#"{"league":"Standard","status":"afk"}"#;
        let results = fetched(&[
            listing_with("a", 20.0, "exalted", r#""fee":9,"#, online),
            listing_with("a", 20.0, "exalted", "", online),
            listing_with("b", 30.0, "exalted", "", afk),
            listing_with("a", 50.0, "exalted", "", online),
            listing_with("c", 30.0, "exalted", "", "null"),
            listing_with("c", 30.0, "exalted", "", "null"),
            listing_with("c", 30.0, "exalted", "", "null"),
        ]);
        let s = summarize(
            &results,
            7,
            false,
            Some(&rates()),
            "exalted",
            SystemTime::now(),
            SearchFacts::default(),
        );
        let rows: Vec<(&str, Seller, bool, u32)> = s
            .listings
            .iter()
            .map(|l| (l.account.as_str(), l.seller, l.instant, l.listed_times))
            .collect();
        assert_eq!(
            rows,
            [
                ("a", Seller::Online, true, 2),
                ("b", Seller::Afk, false, 1),
                ("c", Seller::Offline, false, 3),
            ],
            "a's 50 ex listing is a third one, at another price"
        );
        assert!(!s.price_fixed);
    }

    #[test]
    fn a_low_level_item_at_the_floor_is_worthless_not_price_fixed() {
        use crate::query::{MinFilter, QueryPlan};
        // An augmentation at 1.2 exalted: the least anyone asks.
        let rates = Rates::from_overview(&overview(
            r#"{"core":{"primary":"divine","rates":{"exalted":400,"chaos":20},
                "items":[{"id":"divine","name":"Divine Orb"},{"id":"exalted","name":"Exalted Orb"}]},
                "lines":[{"id":"aug","primaryValue":0.003}],
                "items":[{"id":"aug","name":"Orb of Augmentation"}]}"#,
        ))
        .unwrap();
        let tokens: Vec<String> = (0..10)
            .map(|i| listing(&format!("t{i}"), 1.0, "aug"))
            .collect();
        let r = fetched(&tokens);
        let path = format!(
            "{}/../../fixtures/items/ee2_wand_rare_item.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        let item = crate::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        let options =
            crate::query::QueryOptions::from_config(&crate::config::Config::default(), None);
        let base = crate::query::build(&item, &options);
        let plan = |ilvl: u32, rarity: Option<&'static str>| QueryPlan {
            item_level: Some(MinFilter {
                value: ilvl,
                min: ilvl,
                enabled: true,
            }),
            rarity,
            ..base.clone()
        };
        let summary = |plan: &QueryPlan| {
            summarize(
                &r,
                427,
                false,
                Some(&rates),
                "exalted",
                SystemTime::now(),
                SearchFacts {
                    plan: Some(plan),
                    ..SearchFacts::default()
                },
            )
        };
        let low = summary(&plan(1, None));
        assert!(low.worthless && !low.price_fixed);
        // Its token prices are its price: counted, not left out.
        assert!(low.listings.iter().all(|l| l.left_out.is_none()));
        assert!(low.estimate.is_some());
        // Ten sellers at one augmentation: worthless at any level, a unique
        // too (the floor rule), not price fixing.
        for (plan, what) in [
            (plan(80, None), "a high-level item"),
            (plan(1, Some("unique")), "a unique"),
        ] {
            let s = summary(&plan);
            assert!(s.worthless && !s.price_fixed, "{what}");
            assert_eq!(
                s.worthless_why,
                Some(Worthless::Floor { sellers: 10 }),
                "{what}"
            );
            assert!(worthless_text(s.worthless_why, Some(&plan)).contains("10 sellers"));
        }
    }

    #[test]
    fn an_item_worth_an_exalted_or_less_is_unsellable() {
        let priced = |amounts: &[f64]| {
            let l: Vec<String> = amounts
                .iter()
                .enumerate()
                .map(|(i, a)| listing(&format!("s{i}"), *a, "exalted"))
                .collect();
            let r = fetched(&l);
            summarize(
                &r,
                9,
                false,
                Some(&rates()),
                "exalted",
                SystemTime::now(),
                SearchFacts::default(),
            )
        };
        // Endgame gear "worth" an exalted never actually sells.
        let one = priced(&[1.0, 1.0, 1.0, 1.0, 2.0, 3.0]);
        assert_eq!(one.worthless_why, Some(Worthless::Unsellable));
        assert!(one.worthless);
        assert!(worthless_text(one.worthless_why, None).contains("don't sell"));
        let five = priced(&[4.0, 5.0, 5.0, 6.0, 7.0]);
        assert!(!five.worthless, "{:?}", five.estimate);
    }

    #[test]
    fn a_few_floor_sellers_among_many_dearer_are_not_the_price() {
        let floor = |n: usize, dearer: usize| {
            let mut l: Vec<String> = (0..n)
                .map(|i| listing(&format!("f{i}"), 1.0, "transmute"))
                .collect();
            l.extend((0..dearer).map(|i| listing(&format!("r{i}"), 40.0 + i as f64, "exalted")));
            let r = fetched(&l);
            summarize(
                &r,
                99,
                false,
                Some(&rates()),
                "exalted",
                SystemTime::now(),
                SearchFacts::default(),
            )
        };
        // Three at the floor and three dearer: worthless, and the cheap ones
        // are the price, not "far below the next listings".
        let s = floor(3, 3);
        assert_eq!(s.worthless_why, Some(Worthless::Floor { sellers: 3 }));
        assert!(
            s.listings.iter().all(|l| l.left_out.is_none()),
            "{:?}",
            s.listings
        );
        // Two, or three among ten dearer: not enough to call it the floor.
        let floor_rule = |s: Summary| matches!(s.worthless_why, Some(Worthless::Floor { .. }));
        assert!(!floor_rule(floor(2, 1)));
        assert!(!floor_rule(floor(3, 10)));
        assert!(!floor(3, 10).worthless, "the dearer ones are the price");
        // Two transmutes each isn't the floor.
        let two: Vec<String> = (0..5)
            .map(|i| listing(&format!("t{i}"), 2.0, "transmute"))
            .collect();
        let r = fetched(&two);
        let s = summarize(
            &r,
            5,
            false,
            Some(&rates()),
            "exalted",
            SystemTime::now(),
            SearchFacts::default(),
        );
        assert!(!floor_rule(s));
    }

    /// Eight sellers asking a mirror or so each are asking a real price, in
    /// a currency worth more than a divine: not tokens, not price fixing.
    /// Fifth audit, finding 12.
    #[test]
    fn dear_currencies_are_real_prices_not_tokens() {
        let rates = Rates::from_overview(&overview(
            r#"{"core":{"primary":"divine","rates":{"exalted":400,"chaos":20},
                "items":[{"id":"divine","name":"Divine Orb"},{"id":"exalted","name":"Exalted Orb"}]},
                "lines":[{"id":"mirror","primaryValue":12950},{"id":"annul","primaryValue":0.1}],
                "items":[{"id":"mirror","name":"Mirror of Kalandra"},
                    {"id":"annul","name":"Orb of Annulment"}]}"#,
        ))
        .unwrap();
        let sum = |currency: &str| {
            let l: Vec<String> = (0..8)
                .map(|i| listing(&format!("s{i}"), 1.0 + f64::from(i) / 10.0, currency))
                .collect();
            summarize(
                &fetched(&l),
                8,
                false,
                Some(&rates),
                "divine",
                SystemTime::now(),
                SearchFacts::default(),
            )
        };
        let mirrors = sum("mirror");
        assert!(!mirrors.price_fixed);
        assert!(mirrors.estimate.is_some());
        assert!(
            mirrors.listings.iter().all(|l| l.left_out.is_none()),
            "{:?}",
            mirrors
                .listings
                .iter()
                .map(|l| l.left_out)
                .collect::<Vec<_>>()
        );
        // A tenth of a divine each, in annuls: tokens still.
        assert!(sum("annul").price_fixed);
    }

    /// A listing indexed a few seconds after this PC's clock (the site's
    /// clock runs ahead) is new, not of unknown age. Fifth audit, finding 13.
    #[test]
    fn a_listing_from_a_moment_ahead_is_new() {
        let indexed = parse_time("2026-12-10T18:00:00Z").unwrap();
        let now = indexed - std::time::Duration::from_secs(5);
        let s = summarize(
            &fetched(&[listing("a", 10.0, "exalted")]),
            1,
            false,
            Some(&rates()),
            "exalted",
            now,
            SearchFacts::default(),
        );
        assert_eq!(s.listings[0].age, Some(std::time::Duration::ZERO));
        assert_eq!(
            listing_age(Some("2026-12-10T18:00:00Z"), now),
            Some(std::time::Duration::ZERO)
        );
        assert_eq!(listing_age(Some("not a time"), now), None);
        assert_eq!(listing_age(None, now), None);
    }

    #[test]
    fn mostly_token_prices_look_price_fixed() {
        let listings = |real: usize, token: usize| {
            let mut l: Vec<String> = (0..token)
                .map(|i| listing(&format!("t{i}"), 1.0, "regal"))
                .collect();
            l.extend((0..real).map(|i| listing(&format!("r{i}"), 30.0 + i as f64, "exalted")));
            let r = fetched(&l);
            summarize(
                &r,
                99,
                false,
                Some(&rates()),
                "exalted",
                SystemTime::now(),
                SearchFacts::default(),
            )
            .price_fixed
        };
        assert!(listings(1, 9), "one real price in ten");
        assert!(listings(2, 10), "two in twelve");
        assert!(!listings(3, 9), "a quarter priced for real is enough");
        assert!(!listings(0, 7), "too few listings to say");
        assert!(!listings(10, 0));
    }

    #[test]
    fn without_rates_the_site_s_order_stands() {
        let results = fetched(&[
            listing("a", 2.0, "exalted"),
            listing("b", 3.0, "exalted"),
            listing("c", 9.0, "exalted"),
        ]);
        let s = summarize(
            &results,
            3,
            false,
            None,
            "exalted",
            SystemTime::now(),
            SearchFacts::default(),
        );
        assert_eq!(s.lowest.unwrap().to_string(), "2 ex");
        assert_eq!(s.estimate.unwrap().fair.to_string(), "3 ex");
        let mixed = fetched(&[listing("a", 2.0, "exalted"), listing("b", 1.0, "divine")]);
        let s = summarize(
            &mixed,
            2,
            false,
            None,
            "exalted",
            SystemTime::now(),
            SearchFacts::default(),
        );
        assert_eq!(
            s.estimate, None,
            "two currencies can't be compared without rates"
        );
        let s = summarize(
            &[],
            0,
            false,
            None,
            "exalted",
            SystemTime::now(),
            SearchFacts::default(),
        );
        assert_eq!((s.lowest, s.estimate), (None, None));
    }

    #[test]
    fn a_price_carries_its_week() {
        let o = overview(
            r#"{"core":{"primary":"divine"},
                "lines":[{"id":"chaos","primaryValue":0.2,"sparkline":{"totalChange":-50.67,"data":[-6.05,null,-50.67]}},
                         {"id":"annul","primaryValue":0.1,"sparkline":{"data":[]}}],
                "items":[{"id":"chaos","name":"Chaos Orb"},{"id":"annul","name":"Orb of Annulment"}]}"#,
        );
        let t = exchange_price(&o, "Chaos Orb").unwrap().trend.unwrap();
        assert_eq!(t.total_change, Some(-50.67));
        assert_eq!(t.data, [Some(-6.05), None, Some(-50.67)]);
        assert_eq!(
            exchange_price(&o, "Orb of Annulment").unwrap().trend,
            None,
            "no total change, nothing to show"
        );
    }

    #[test]
    fn unique_lines_match_name_base_and_corruption() {
        let o: ItemOverview = serde_json::from_str(
            r#"{"lines":[
                {"name":"Headhunter","baseType":"Heavy Belt","primaryValue":100,"corrupted":false,"listingCount":40},
                {"name":"Headhunter","baseType":"Heavy Belt","primaryValue":80,"corrupted":true,"listingCount":5},
                {"name":"Other","baseType":"Heavy Belt","primaryValue":1}]}"#,
        )
        .unwrap();
        assert_eq!(
            unique_price(&o, "Headhunter", Some("Heavy Belt"), false)
                .unwrap()
                .value,
            100.0
        );
        assert_eq!(
            unique_price(&o, "Headhunter", Some("Heavy Belt"), true)
                .unwrap()
                .value,
            80.0
        );
        assert!(unique_price(&o, "Headhunter", Some("Rawhide Belt"), false).is_none());
        assert!(unique_price(&o, "Nothing", None, false).is_none());
    }
}
