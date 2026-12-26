//! What an item would likely sell for, from a trade search's listings.
//!
//! The trade site shows asking prices, not sales. So the estimate leaves out
//! listings that don't look like real prices, counts the ones a buyer can
//! actually get (fresh, seller there) for more, and says how sure it is.

use serde::Serialize;

use crate::price::{Listing, Money, Rates, Seller};

/// "Sell fast" is where this share of the counted listings' weight is
/// reached: about the second-cheapest of several, the cheapest of few.
const FAST: f64 = 0.25;
/// At most this many of the cheapest counted sellers make the estimate:
/// dearer listings say little about what sells.
const COMPARED: usize = 10;
/// Listings this many times cheaper than the next one up are left out, as
/// mistakes (or, in person, bait), if listed under [`FRESH`] ago...
const GAP: f64 = 3.0;
/// ...if they are among this many of the cheapest...
const GAP_MOST: usize = 3;
/// ...and at least this many listings are left above the gap.
const GAP_AFTER: usize = 3;
/// A cheap listing up at least this long isn't a mistake or bait: buyers
/// have had time to take it, so its price is what the market asks.
const FRESH: u64 = 3_600;
/// Confidence is high from this many counted sellers, low under the second.
const SELLERS_HIGH: usize = 6;
const SELLERS_LOW: usize = 3;
/// The middle half of the counted prices, as a share of the fair price: high
/// confidence up to the first, low past the second.
const SPREAD_HIGH: f64 = 0.5;
const SPREAD_LOW: f64 = 1.0;
/// Under this average weight, the listings are mostly old or hard to buy.
const WEIGHT_LOW: f64 = 0.55;
/// Under this average likeness, the listings' rolls are mostly unlike the item's.
const LIKENESS_LOW: f64 = 0.6;

const DAY: u64 = 86_400;

/// Why a listing isn't counted in the estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftOut {
    /// An in-person listing asking a token amount of a lesser currency,
    /// among listings that look price-fixed.
    TokenPrice,
    /// Far below the next listings and listed only just now. Instant buyouts
    /// too, though they can't be bait: one a buyer will take within the hour
    /// is a bargain, not what the item sells for.
    FarBelow,
    /// In a currency poe.ninja has no rate for, so it can't be compared.
    NoRate,
}

impl LeftOut {
    pub fn text(self) -> &'static str {
        match self {
            Self::TokenPrice => "a token price in a lesser currency",
            Self::FarBelow => "far below the next listings, and only just listed",
            Self::NoRate => "no rate for its currency",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

impl Confidence {
    pub fn text(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    /// How many of three bars a meter fills: one for low, three for high.
    pub fn bars(self) -> u8 {
        match self {
            Self::Low => 1,
            Self::Medium => 2,
            Self::High => 3,
        }
    }
}

/// How the search went, beyond its listings.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SearchFacts<'a> {
    /// The search as sent: each listing is compared with the item over its
    /// stats ([`crate::versus`]), and listings like the item count most.
    pub plan: Option<&'a crate::query::QueryPlan>,
    /// Instant buyout found too few, so in-person listings were searched too.
    pub widened: bool,
    /// Nothing matched every stat, so one was dropped: the listings are of
    /// lesser items.
    pub relaxed: bool,
}

/// What the item would likely sell for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Estimate {
    /// A price that sells soon: the weighted lower quarter of the counted
    /// listings (about the second-cheapest), never above `fair`.
    pub fast: Money,
    /// The weighted median of the counted listings.
    pub fair: Money,
    pub confidence: Confidence,
    /// Why the confidence isn't high, shortest first.
    pub why: Vec<&'static str>,
    /// How many sellers the estimate rests on.
    pub sellers: usize,
    /// Every one of them asks the same: a set price, or a fixed market.
    pub one_price: bool,
    /// The listings are of lesser items (a stat was dropped), so the item is
    /// worth at least this.
    pub at_least: bool,
    /// An item at least as good (over the search's stats) is on instant
    /// buyout for less than the counted listings say: anyone can buy that
    /// one now, so this one is worth no more ([`estimate`] caps `fair` and
    /// `fast` at its price).
    pub capped: bool,
}

impl Estimate {
    /// What the estimate rests on: "7 sellers", or "6 sellers, all asking
    /// 45 ex". (No range of asking prices: items sell at the low end, and a
    /// range would read as what sells. The lowest shows on its own line.)
    pub fn basis(&self) -> String {
        let sellers = match self.sellers {
            1 => "1 seller".to_owned(),
            n if self.one_price => format!("{n} sellers, all asking {}", self.fair),
            n => format!("{n} sellers"),
        };
        if self.capped {
            format!("{sellers}, a better one on sale for {}", self.fair)
        } else {
            sellers
        }
    }
}

/// How much a listing says about what sells: one a buyer can get at once,
/// listed lately, counts for most. (How alike it is to the item, its
/// [`crate::versus::Versus::likeness`], multiplies this in [`estimate`].)
pub fn weight(l: &Listing) -> f64 {
    let seller = match (l.instant, l.seller) {
        (true, _) => 1.0,
        (false, Seller::Online) => 0.8,
        (false, Seller::Afk) => 0.5,
        (false, Seller::Offline) => 0.3,
    };
    let age = match l.age.map(|a| a.as_secs()) {
        None => 0.7,
        Some(s) if s <= DAY => 1.0,
        Some(s) if s <= 3 * DAY => 0.85,
        Some(s) if s <= 7 * DAY => 0.7,
        Some(s) if s <= 14 * DAY => 0.55,
        Some(_) => 0.4,
    };
    seller * age
}

/// Marks the listings that don't count (`left_out`) and estimates from the
/// rest. `listings` are one a seller; they need comparable prices: converted
/// by `rates`, or all in one currency. On a `worthless` item the cheap
/// listings are its price: none is left out as far below the rest.
pub fn estimate(
    listings: &mut [Listing],
    price_fixed: bool,
    worthless: bool,
    facts: SearchFacts,
    rates: Option<&Rates>,
    display: &str,
) -> Option<Estimate> {
    // Each listing's comparable value: converted (a currency without a rate
    // is left out), or as listed when all are in one currency.
    let single = listings.first().map(|l| l.price.currency.clone());
    let all: Vec<Option<f64>> = match rates {
        Some(_) => listings.iter().map(Listing::value).collect(),
        None => listings
            .iter()
            .map(|l| (Some(&l.price.currency) == single.as_ref()).then_some(l.price.amount))
            .collect::<Option<Vec<f64>>>()?
            .into_iter()
            .map(Some)
            .collect(),
    };
    for (l, v) in listings.iter_mut().zip(&all) {
        if v.is_none() {
            l.left_out = Some(LeftOut::NoRate);
        }
    }
    let all: Vec<f64> = all.into_iter().map(|v| v.unwrap_or(0.0)).collect();

    if price_fixed {
        for l in listings.iter_mut() {
            if l.left_out.is_none() && crate::price::is_token(l, rates) {
                l.left_out = Some(LeftOut::TokenPrice);
            }
        }
    }
    let mut counted: Vec<usize> = (0..listings.len())
        .filter(|&i| listings[i].left_out.is_none())
        .collect();
    counted.sort_by(|&a, &b| {
        all[a]
            .partial_cmp(&all[b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    // An item at least as good as this one that anyone can buy right now
    // is no bait: its price is the most this one is worth.
    let ceiling = counted.iter().position(|&i| {
        !facts.relaxed && at_least_as_good_now(&listings[i]) && settled(&listings[i])
    });
    let cap = ceiling.map(|p| all[counted[p]]);

    // The last big gap among the cheapest few, under any such item: what's
    // under it goes, unless it has stayed up long enough to be a real price.
    let most = GAP_MOST
        .min(counted.len().saturating_sub(GAP_AFTER))
        .min(ceiling.unwrap_or(usize::MAX));
    let gap = (0..most)
        .rfind(|&k| all[counted[k + 1]] >= GAP * all[counted[k]])
        .filter(|_| !worthless);
    if let Some(k) = gap {
        let mut under = 0;
        counted.retain(|&i| {
            under += 1;
            if under > k + 1 || settled(&listings[i]) {
                return true;
            }
            listings[i].left_out = Some(LeftOut::FarBelow);
            false
        });
    }
    counted.truncate(COMPARED);
    if counted.is_empty() {
        return None;
    }

    let values: Vec<f64> = counted.iter().map(|&i| all[i]).collect();
    let weights: Vec<f64> = counted.iter().map(|&i| weight(&listings[i])).collect();
    let likeness: Vec<f64> = counted
        .iter()
        .map(|&i| listings[i].versus.as_ref().map_or(1.0, |v| v.likeness()))
        .collect();
    let counts: Vec<f64> = weights.iter().zip(&likeness).map(|(w, l)| w * l).collect();
    let median = weighted_quantile(&values, &counts, 0.5);
    let fair = cap.map_or(median, |c| median.min(c));
    let fast = weighted_quantile(&values, &counts, FAST).min(fair);

    let mut why = Vec::new();
    let mut confidence = Confidence::High;
    let mut cap = |to: Confidence, reason: &'static str| {
        confidence = confidence.min(to);
        why.push((to, reason));
    };
    let n = values.len();
    if n < SELLERS_LOW {
        cap(Confidence::Low, "few sellers");
    } else if n < SELLERS_HIGH {
        cap(Confidence::Medium, "few sellers");
    }
    if n >= SELLERS_LOW && fair > 0.0 {
        let spread = (quantile(&values, 0.75) - quantile(&values, 0.25)) / fair;
        if spread > SPREAD_LOW {
            cap(Confidence::Low, "prices vary widely");
        } else if spread > SPREAD_HIGH {
            cap(Confidence::Medium, "prices vary");
        }
    }
    if weights.iter().sum::<f64>() / n as f64 <= WEIGHT_LOW {
        cap(Confidence::Medium, "listings are old or hard to buy");
    }
    if likeness.iter().sum::<f64>() / n as f64 <= LIKENESS_LOW {
        cap(Confidence::Medium, "listings' rolls differ from yours");
    }
    if facts.relaxed {
        cap(Confidence::Low, "searched without a stat");
    }
    if facts.widened {
        cap(Confidence::Medium, "few instant-buyout listings");
    }
    if price_fixed {
        cap(Confidence::Medium, "price fixing seen");
    }
    why.sort_by_key(|&(c, _)| c);

    let money = |v: f64| match rates {
        Some(r) => r.show(v, display),
        None => single.clone().map(|currency| Money {
            amount: v,
            currency,
        }),
    };
    let one_price = values[0] == values[n - 1];
    Some(Estimate {
        fast: money(fast)?,
        fair: money(fair)?,
        confidence,
        why: why.into_iter().map(|(_, w)| w).collect(),
        sellers: n,
        one_price,
        at_least: facts.relaxed,
        capped: fair < median,
    })
}

/// Whether a buyer can take this listing right now (instant buyout) and its
/// rolls are at least the item's over every stat the search used.
fn at_least_as_good_now(l: &Listing) -> bool {
    use crate::versus::Verdict;
    l.instant
        && l.versus
            .as_ref()
            .is_some_and(|v| matches!(v.verdict, Some(Verdict::Better | Verdict::Same)))
}

/// Whether a listing has been up at least [`FRESH`] (an unknown age hasn't).
fn settled(l: &Listing) -> bool {
    l.age.is_some_and(|a| a.as_secs() >= FRESH)
}

/// The first of sorted `values` at which the weights reach `q` of their sum.
fn weighted_quantile(values: &[f64], weights: &[f64], q: f64) -> f64 {
    let enough = weights.iter().sum::<f64>() * q;
    let mut sum = 0.0;
    for (v, w) in values.iter().zip(weights) {
        sum += w;
        if sum >= enough - 1e-9 {
            return *v;
        }
    }
    values.last().copied().unwrap_or(0.0)
}

/// Sorted `values` at `q` (0..=1), between neighbours.
fn quantile(values: &[f64], q: f64) -> f64 {
    let at = q * (values.len() - 1) as f64;
    let (low, high) = (at.floor() as usize, at.ceil() as usize);
    values[low] + (values[high] - values[low]) * (at - low as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::price::tests::{fetched, rates};
    use crate::price::{Summary, parse_time, summarize};
    use std::time::SystemTime;

    const NOW: &str = "2026-12-10T21:00:00Z";
    const ONLINE: &str = r#"{"league":"Standard"}"#;

    fn now() -> SystemTime {
        parse_time(NOW).unwrap()
    }

    /// A listing: `fee` makes it instant buyout, `online` is the account's
    /// state (`null` for offline).
    fn offer(account: &str, price: (f64, &str), indexed: &str, fee: bool, online: &str) -> String {
        let fee = if fee { r#""fee":5,"# } else { "" };
        format!(
            r#"{{"id":"x","listing":{{"indexed":"{indexed}",{fee}
                "account":{{"name":"{account}","online":{online}}},
                "price":{{"type":"~price","amount":{},"currency":"{}"}}}},"item":{{}}}}"#,
            price.0, price.1
        )
    }

    fn sum_up(listings: &[String], facts: SearchFacts) -> Summary {
        let n = listings.len() as u64;
        summarize(
            &fetched(listings),
            n,
            false,
            Some(&rates()),
            "exalted",
            now(),
            facts,
        )
    }

    /// Fresh instant-buyout listings at these prices, one a seller.
    fn summary(prices: &[(f64, &str)], facts: SearchFacts) -> Summary {
        let l: Vec<String> = prices
            .iter()
            .enumerate()
            .map(|(i, &p)| offer(&format!("s{i}"), p, "2026-12-10T18:00:00Z", true, ONLINE))
            .collect();
        sum_up(&l, facts)
    }

    /// Instant-buyout listings at these prices, one a seller, listed ten
    /// minutes ago: too fresh to be sure the cheap ones are real.
    fn fresh_summary(prices: &[(f64, &str)], facts: SearchFacts) -> Summary {
        let l: Vec<String> = prices
            .iter()
            .enumerate()
            .map(|(i, &p)| offer(&format!("s{i}"), p, JUST_NOW, true, ONLINE))
            .collect();
        sum_up(&l, facts)
    }

    const JUST_NOW: &str = "2026-12-10T20:50:00Z";

    fn ex(amounts: &[f64]) -> Vec<(f64, &'static str)> {
        amounts.iter().map(|&a| (a, "exalted")).collect()
    }

    #[test]
    fn close_prices_from_many_sellers_are_sure() {
        let s = summary(
            &ex(&[40.0, 42.0, 45.0, 45.0, 48.0, 50.0, 55.0]),
            SearchFacts::default(),
        );
        let e = s.estimate.unwrap();
        assert_eq!(e.fast.to_string(), "42 ex");
        assert_eq!(e.fair.to_string(), "45 ex");
        assert_eq!(e.confidence, Confidence::High, "{:?}", e.why);
        assert!(e.why.is_empty());
        assert_eq!(e.sellers, 7);
        assert!(!e.at_least);
        assert_eq!(e.basis(), "7 sellers");
    }

    #[test]
    fn the_basis_names_the_sellers_not_a_range() {
        let e = summary(&ex(&[1.0, 60.0, 62.0]), SearchFacts::default())
            .estimate
            .unwrap();
        assert_eq!(e.basis(), "3 sellers");
        assert_eq!(e.confidence.bars(), 2);

        // Everyone at one price: said so.
        let e = summary(&ex(&[45.0; 6]), SearchFacts::default())
            .estimate
            .unwrap();
        assert!(e.one_price);
        assert_eq!(e.basis(), "6 sellers, all asking 45 ex");

        let e = summary(&ex(&[45.0]), SearchFacts::default())
            .estimate
            .unwrap();
        assert_eq!(e.basis(), "1 seller");
        assert_eq!(e.confidence.bars(), 1);

        // A wide market: one bar.
        let e = summary(
            &ex(&[5.0, 10.0, 20.0, 50.0, 100.0, 150.0]),
            SearchFacts::default(),
        )
        .estimate
        .unwrap();
        assert_eq!(e.basis(), "6 sellers");
        assert_eq!(e.confidence.bars(), 1);
    }

    #[test]
    fn bait_far_below_the_rest_is_left_out() {
        let s = fresh_summary(&ex(&[1.0, 10.0, 40.0, 45.0, 50.0]), SearchFacts::default());
        assert_eq!(
            s.listings.iter().filter(|l| l.left_out.is_some()).count(),
            2,
            "both gaps go, up to the last"
        );

        let s = fresh_summary(
            &ex(&[1.0, 2.0, 60.0, 62.0, 65.0, 70.0, 75.0, 80.0]),
            SearchFacts::default(),
        );
        let left: Vec<Option<LeftOut>> = s.listings.iter().map(|l| l.left_out).collect();
        assert_eq!(
            left[..3],
            [Some(LeftOut::FarBelow), Some(LeftOut::FarBelow), None]
        );
        let e = s.estimate.unwrap();
        assert_eq!(e.fast.to_string(), "62 ex");
        assert_eq!(e.fair.to_string(), "65 ex");
        assert_eq!(e.sellers, 6);
        assert_eq!(
            s.lowest.unwrap().to_string(),
            "1 ex",
            "the lowest is still shown as listed"
        );
    }

    #[test]
    fn cheap_listings_that_stayed_up_count_fresh_ones_may_be_bait() {
        // Cheap listings far below the rest, from sellers who are there but
        // not on instant buyout, with no rolls compared.
        let cheap = [5.0, 11.8, 59.1];
        let rest = [400.0, 400.0, 400.0, 800.0, 800.0];
        let listings = |indexed: &str| -> Vec<String> {
            let mut l: Vec<String> = cheap
                .iter()
                .enumerate()
                .map(|(i, &p)| offer(&format!("c{i}"), (p, "exalted"), indexed, false, ONLINE))
                .collect();
            l.extend(rest.iter().enumerate().map(|(i, &p)| {
                offer(
                    &format!("r{i}"),
                    (p, "exalted"),
                    "2026-12-10T18:00:00Z",
                    true,
                    ONLINE,
                )
            }));
            l
        };

        // Up for 17 hours and still not bought: that's what the market asks.
        let s = sum_up(&listings("2026-12-10T04:00:00Z"), SearchFacts::default());
        assert!(
            s.listings.iter().all(|l| l.left_out.is_none()),
            "listings up for hours are real prices"
        );
        assert_eq!(s.estimate.unwrap().sellers, 8);

        // Listed ten minutes ago: maybe a mistake nobody has bought yet.
        let s = sum_up(&listings(JUST_NOW), SearchFacts::default());
        let left: Vec<Option<LeftOut>> = s.listings.iter().map(|l| l.left_out).collect();
        let far = Some(LeftOut::FarBelow);
        assert_eq!(left[..4], [far, far, far, None]);
        assert_eq!(s.estimate.unwrap().sellers, 5);
    }

    #[test]
    fn a_cheap_listing_with_few_after_it_stays() {
        // Prices that climb steadily are a market, not bait.
        let s = summary(&ex(&[5.0, 10.0, 20.0, 50.0]), SearchFacts::default());
        assert!(s.listings.iter().all(|l| l.left_out.is_none()));

        let s = summary(&ex(&[1.0, 60.0, 62.0]), SearchFacts::default());
        assert!(s.listings.iter().all(|l| l.left_out.is_none()));
        let e = s.estimate.unwrap();
        assert_eq!(e.fast.to_string(), "1 ex");
        assert_eq!(e.confidence, Confidence::Medium);
        assert_eq!(e.why[0], "few sellers");
    }

    /// Twelve listings at a tenth of an annul (4 ex) and three asked in
    /// exalts, all up for hours: on instant buyout, or in person.
    fn mostly_annuls(instant: bool) -> Summary {
        let mut prices: Vec<(f64, &str)> = vec![(0.1, "annul"); 12];
        prices.extend(ex(&[30.0, 33.0, 35.0]));
        let l: Vec<String> = prices
            .iter()
            .enumerate()
            .map(|(i, &p)| offer(&format!("s{i}"), p, "2026-12-10T18:00:00Z", instant, ONLINE))
            .collect();
        sum_up(&l, SearchFacts::default())
    }

    #[test]
    fn in_person_token_prices_are_left_out_when_price_fixed() {
        let s = mostly_annuls(false);
        assert!(s.price_fixed);
        let tokens = s
            .listings
            .iter()
            .filter(|l| l.left_out == Some(LeftOut::TokenPrice))
            .count();
        assert_eq!(tokens, 12);
        let e = s.estimate.unwrap();
        assert_eq!(e.fair.to_string(), "33 ex");
        assert_eq!(e.sellers, 3);
        assert!(e.why.contains(&"price fixing seen"));
    }

    /// The same prices on instant buyout are what the item costs: the seller
    /// can't refuse to sell at them, so nothing is called price fixing or
    /// left out (Ches, 2026-12-26).
    #[test]
    fn instant_buyouts_in_a_lesser_currency_are_real_prices() {
        let s = mostly_annuls(true);
        assert!(!s.price_fixed);
        assert!(s.listings.iter().all(|l| l.left_out.is_none()));
        let e = s.estimate.unwrap();
        assert_eq!(e.fair.to_string(), "4 ex");
        assert!(!e.why.contains(&"price fixing seen"), "{:?}", e.why);
    }

    #[test]
    fn listings_like_the_item_count_most() {
        // Cheap listings far from the item's rolls, dearer ones like it.
        let mut s = summary(
            &ex(&[20.0, 21.0, 22.0, 40.0, 41.0, 42.0]),
            SearchFacts::default(),
        );
        let unlike = crate::versus::Versus {
            verdict: Some(crate::versus::Verdict::Worse),
            stats: vec![crate::versus::StatVersus {
                text: "+# to Accuracy Rating".to_owned(),
                ours: 100.0,
                theirs: Some(40.0),
                higher_is_better: true,
            }],
        };
        for l in &mut s.listings[..3] {
            l.versus = Some(unlike.clone());
        }
        let e = estimate(
            &mut s.listings,
            false,
            false,
            SearchFacts::default(),
            Some(&rates()),
            "exalted",
        )
        .unwrap();
        assert_eq!(e.fair.to_string(), "40 ex", "unlike listings count less");
        assert!(e.why.is_empty() || !e.why.contains(&"listings' rolls differ from yours"));

        for l in &mut s.listings {
            l.versus = Some(unlike.clone());
        }
        let e = estimate(
            &mut s.listings,
            false,
            false,
            SearchFacts::default(),
            Some(&rates()),
            "exalted",
        )
        .unwrap();
        assert_eq!(e.fair.to_string(), "22 ex", "all alike unlike: as before");
        assert!(e.why.contains(&"listings' rolls differ from yours"));
    }

    /// A listing with better rolls than the item's (over the search's stats).
    fn better() -> crate::versus::Versus {
        crate::versus::Versus {
            verdict: Some(crate::versus::Verdict::Better),
            stats: vec![crate::versus::StatVersus {
                text: "+# to Accuracy Rating".to_owned(),
                ours: 100.0,
                theirs: Some(110.0),
                higher_is_better: true,
            }],
        }
    }

    /// Estimates `s`'s listings again (after their `versus` was set), as
    /// [`summarize`] does once it has compared them.
    fn estimate_all(s: &mut Summary, facts: SearchFacts) -> Estimate {
        for l in &mut s.listings {
            l.left_out = None;
        }
        estimate(
            &mut s.listings,
            false,
            false,
            facts,
            Some(&rates()),
            "exalted",
        )
        .unwrap()
    }

    #[test]
    fn a_better_item_a_buyer_can_take_now_caps_the_price() {
        // As seen: better items at 5, 11.8 and 59 ex on instant buyout,
        // the rest at 1 to 3 divine (here 400 to 1200 ex).
        let prices = [
            5.0, 11.8, 59.1, 400.0, 400.0, 400.0, 800.0, 800.0, 1200.0, 1200.0,
        ];
        let mut s = summary(&ex(&prices), SearchFacts::default());
        for l in &mut s.listings {
            l.versus = Some(better());
        }
        let e = estimate_all(&mut s, SearchFacts::default());
        assert!(
            s.listings.iter().all(|l| l.left_out.is_none()),
            "a better item on instant buyout is no bait: anyone can buy it"
        );
        assert_eq!(
            (e.fast.to_string(), e.fair.to_string()),
            ("5 ex".to_owned(), "5 ex".to_owned()),
            "nobody pays more for this item than for a better one on sale"
        );
        assert!(e.capped);
        assert_eq!(e.basis(), "10 sellers, a better one on sale for 5 ex");
    }

    #[test]
    fn a_cheap_better_item_caps_only_what_a_buyer_can_take() {
        let prices = [5.0, 11.8, 59.1, 400.0, 400.0, 400.0, 800.0, 800.0];
        // Just listed, not on instant buyout: the seller may never answer,
        // so it may be bait.
        let l: Vec<String> = prices
            .iter()
            .enumerate()
            .map(|(i, &p)| offer(&format!("s{i}"), (p, "exalted"), JUST_NOW, i >= 3, ONLINE))
            .collect();
        let mut s = sum_up(&l, SearchFacts::default());
        for l in &mut s.listings {
            l.versus = Some(better());
        }
        let e = estimate_all(&mut s, SearchFacts::default());
        assert_eq!(e.fair.to_string(), "1 div");
        assert!(!e.capped);

        // Just listed on instant buyout: maybe a mistake nobody has
        // bought yet.
        let mut s = fresh_summary(&ex(&prices), SearchFacts::default());
        for l in &mut s.listings {
            l.versus = Some(better());
        }
        let e = estimate_all(&mut s, SearchFacts::default());
        assert_eq!(e.fair.to_string(), "1 div");
        assert!(!e.capped);

        // Not better: a worse item is cheap for a reason.
        let mut s = fresh_summary(&ex(&prices), SearchFacts::default());
        let e = estimate_all(&mut s, SearchFacts::default());
        assert_eq!(e.fair.to_string(), "1 div");
        assert!(!e.capped);
        assert_eq!(
            s.listings.iter().filter(|l| l.left_out.is_some()).count(),
            3
        );

        // Searched without a stat: "better" leaves out what was dropped.
        let relaxed = SearchFacts {
            relaxed: true,
            ..SearchFacts::default()
        };
        let mut s = fresh_summary(&ex(&prices), relaxed);
        for l in &mut s.listings {
            l.versus = Some(better());
        }
        let e = estimate_all(&mut s, relaxed);
        assert_eq!(e.fair.to_string(), "1 div");
        assert!(!e.capped);
    }

    #[test]
    fn spread_and_search_facts_lower_confidence() {
        let wide = summary(
            &ex(&[5.0, 10.0, 20.0, 50.0, 100.0, 150.0]),
            SearchFacts::default(),
        );
        let e = wide.estimate.unwrap();
        assert_eq!(e.confidence, Confidence::Low);
        assert_eq!(e.why, ["prices vary widely"]);

        let close: Vec<f64> = (0..8).map(|i| 40.0 + f64::from(i)).collect();
        let widened = SearchFacts {
            plan: None,
            widened: true,
            relaxed: false,
        };
        let e = summary(&ex(&close), widened).estimate.unwrap();
        assert_eq!(e.confidence, Confidence::Medium);
        assert_eq!(e.why, ["few instant-buyout listings"]);

        let both = SearchFacts {
            plan: None,
            widened: true,
            relaxed: true,
        };
        let e = summary(&ex(&close), both).estimate.unwrap();
        assert_eq!(e.confidence, Confidence::Low);
        assert!(e.at_least);
        assert_eq!(
            e.why,
            ["searched without a stat", "few instant-buyout listings"],
            "the reason that lowers it most comes first"
        );
    }

    #[test]
    fn fresh_listings_from_sellers_who_are_there_count_most() {
        // Three cheap listings three weeks old from offline sellers, four
        // dearer fresh instant-buyout ones.
        let mut l: Vec<String> = (0..3)
            .map(|i| {
                offer(
                    &format!("old{i}"),
                    (20.0, "exalted"),
                    "2026-11-19T21:00:00Z",
                    false,
                    "null",
                )
            })
            .collect();
        l.extend((0..4).map(|i| {
            offer(
                &format!("new{i}"),
                (40.0, "exalted"),
                "2026-12-10T20:00:00Z",
                true,
                ONLINE,
            )
        }));
        let e = sum_up(&l, SearchFacts::default()).estimate.unwrap();
        assert_eq!(
            (e.fast.to_string(), e.fair.to_string()),
            ("40 ex".to_owned(), "40 ex".to_owned()),
            "the fresh instant listings outweigh the stale offline ones"
        );

        let stale: Vec<String> = (0..8)
            .map(|i| {
                offer(
                    &format!("o{i}"),
                    (40.0, "exalted"),
                    "2026-11-19T21:00:00Z",
                    false,
                    "null",
                )
            })
            .collect();
        let e = sum_up(&stale, SearchFacts::default()).estimate.unwrap();
        assert_eq!(e.why, ["listings are old or hard to buy"]);
    }

    #[test]
    fn without_rates_one_currency_still_estimates() {
        let at = "2026-12-10T18:00:00Z";
        let one = [
            offer("a", (2.0, "exalted"), at, true, ONLINE),
            offer("b", (3.0, "exalted"), at, true, ONLINE),
            offer("c", (4.0, "exalted"), at, true, ONLINE),
        ];
        let summary = |l: &[String]| {
            summarize(
                &fetched(l),
                3,
                false,
                None,
                "exalted",
                now(),
                SearchFacts::default(),
            )
        };
        assert_eq!(summary(&one).estimate.unwrap().fair.to_string(), "3 ex");
        let mixed = [
            offer("a", (2.0, "exalted"), at, true, ONLINE),
            offer("b", (1.0, "divine"), at, true, ONLINE),
        ];
        assert_eq!(
            summary(&mixed).estimate,
            None,
            "two currencies can't be compared"
        );
    }

    #[test]
    fn a_currency_without_a_rate_is_left_out() {
        let mut prices = ex(&[40.0, 42.0, 45.0, 45.0, 48.0, 50.0]);
        prices.push((1.0, "mirror"));
        let s = summary(&prices, SearchFacts::default());
        let mirror = s.listings.iter().find(|l| l.price.currency == "mirror");
        assert_eq!(mirror.unwrap().left_out, Some(LeftOut::NoRate));
        assert_eq!(s.estimate.unwrap().sellers, 6);
    }

    #[test]
    fn helpers() {
        let even = [1.0, 1.0, 1.0];
        assert_eq!(weighted_quantile(&[1.0, 2.0, 3.0], &even, 0.5), 2.0);
        assert_eq!(
            weighted_quantile(&[1.0, 2.0, 3.0], &[0.1, 0.1, 1.0], 0.5),
            3.0
        );
        assert_eq!(quantile(&[0.0, 10.0], 0.25), 2.5);
    }
}
