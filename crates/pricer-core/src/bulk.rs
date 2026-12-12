//! Currency in bulk: the trade site's exchange, where sellers offer a
//! stackable for exalted, divine or chaos orbs at a ratio, with a stock.
//!
//! Follows EE2's `trade/pathofexile-bulk.ts` and `bulk-api.ts`: one request
//! for all the currencies paid with, only offers of a single trade, grouped
//! by what is paid, cheapest per item first, eight a group. Pure: no I/O.

use std::time::{Duration, SystemTime};

use serde::Serialize;

use crate::config::ListingStatus;
use crate::price::{Seller, parse_time};
use crate::trade::{Choice, ExchangeQuery, ExchangeRequest, ExchangeResponse, ExchangeSort};

/// How many offers a group shows (EE2's `SHOW_RESULTS`).
pub const SHOWN: usize = 8;

/// What to pay with for `want`: exalted, divine and chaos, less the item
/// itself (EE2 also leaves out the others' usual pairs, so an exalted orb
/// is priced in divine and chaos).
pub fn have_for(want: &str) -> Vec<&'static str> {
    ["exalted", "divine", "chaos"]
        .into_iter()
        .filter(|h| *h != want)
        .collect()
}

/// The exchange search for `want`. The exchange has no instant buyout, so
/// `securable` and `available` ask for online sellers (as EE2 does).
pub fn request(want: &str, status: ListingStatus, minimum: Option<u32>) -> ExchangeRequest {
    let status = match status {
        ListingStatus::Any => "any",
        _ => "online",
    };
    ExchangeRequest {
        engine: "new",
        query: ExchangeQuery {
            status: Choice::new(status),
            have: have_for(want).into_iter().map(str::to_owned).collect(),
            want: vec![want.to_owned()],
            minimum,
        },
        sort: ExchangeSort { have: "asc" },
    }
}

/// One seller's offer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BulkOffer {
    pub account: String,
    pub seller: Seller,
    pub age: Option<Duration>,
    /// What the buyer pays, in the group's currency...
    pub pay: f64,
    /// ...for this many of the item.
    pub get: f64,
    /// How many of the item the seller has.
    pub stock: f64,
}

impl BulkOffer {
    /// The price of one item, in the group's currency.
    pub fn each(&self) -> f64 {
        self.pay / self.get
    }

    /// How many times the trade can be made from the stock.
    pub fn trades(&self) -> u64 {
        (self.stock / self.get).floor().max(0.0) as u64
    }
}

/// The offers paid in one currency, cheapest per item first.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BulkGroup {
    pub currency: String,
    /// The first [`SHOWN`].
    pub offers: Vec<BulkOffer>,
    /// How many offers there were in this currency.
    pub found: usize,
}

/// What the exchange offers for an item.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BulkBook {
    pub want: String,
    /// The offers the site counted, every currency together.
    pub total: u64,
    /// In [`have_for`]'s order; currencies with no offers are left out.
    pub groups: Vec<BulkGroup>,
}

/// Sorts an exchange answer into groups by the currency paid. Offers that
/// bundle several trades, or that aren't for `want`, are left out (EE2).
pub fn summarize(response: &ExchangeResponse, want: &str, now: SystemTime) -> BulkBook {
    let mut groups: Vec<BulkGroup> = have_for(want)
        .into_iter()
        .map(|c| BulkGroup {
            currency: c.to_owned(),
            offers: Vec::new(),
            found: 0,
        })
        .collect();
    for r in &response.result {
        let [offer] = r.listing.offers.as_slice() else {
            continue;
        };
        if offer.item.currency != want || offer.item.amount <= 0.0 || offer.exchange.amount <= 0.0 {
            continue;
        }
        let Some(group) = groups
            .iter_mut()
            .find(|g| g.currency == offer.exchange.currency)
        else {
            continue;
        };
        group.offers.push(BulkOffer {
            account: r.listing.account.name.clone(),
            seller: Seller::of(&r.listing.account),
            age: r
                .listing
                .indexed
                .as_deref()
                .and_then(parse_time)
                .and_then(|t| now.duration_since(t).ok()),
            pay: offer.exchange.amount,
            get: offer.item.amount,
            stock: offer.item.stock.unwrap_or(0.0),
        });
    }
    for g in &mut groups {
        g.offers.sort_by(|a, b| a.each().total_cmp(&b.each()));
        g.found = g.offers.len();
        g.offers.truncate(SHOWN);
    }
    groups.retain(|g| g.found > 0);
    BulkBook {
        want: want.to_owned(),
        total: response.total,
        groups,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded() -> ExchangeResponse {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/http/trade/exchange_recorded.json"
        ))
        .unwrap();
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn the_request_pays_with_the_other_two_core_currencies() {
        let r = serde_json::to_value(request("chaos", ListingStatus::Securable, None)).unwrap();
        assert_eq!(
            r,
            serde_json::json!({
                "engine": "new",
                "query": {
                    "status": {"option": "online"},
                    "have": ["exalted", "divine"],
                    "want": ["chaos"]
                },
                "sort": {"have": "asc"}
            })
        );
        let r = request("Greater Rune of X", ListingStatus::Any, Some(10));
        assert_eq!(r.query.have, ["exalted", "divine", "chaos"]);
        assert_eq!(r.query.status.option, "any");
        assert_eq!(r.query.minimum, Some(10));
    }

    #[test]
    fn a_recorded_answer_reads_in_order_and_groups_by_what_is_paid() {
        let response = recorded();
        assert_eq!(response.total, 34);
        assert_eq!(response.result.len(), 12);
        assert_eq!(response.result[0].listing.account.name, "Seller1#0001");

        let now = parse_time("2026-12-12T12:00:00Z").unwrap();
        let book = summarize(&response, "chaos", now);
        let shape: Vec<(&str, usize, usize)> = book
            .groups
            .iter()
            .map(|g| (g.currency.as_str(), g.found, g.offers.len()))
            .collect();
        assert_eq!(shape, [("exalted", 6, 6), ("divine", 6, 6)]);
        let divine = &book.groups[1];
        // 1 divine for 5 chaos is the cheapest chaos in divine.
        let first = &divine.offers[0];
        assert_eq!((first.pay, first.get, first.stock), (1.0, 5.0, 29.0));
        assert_eq!(first.each(), 0.2);
        assert_eq!(first.trades(), 5);
        assert_eq!(first.seller, Seller::Online);
        assert!(first.age.is_some());
        let each: Vec<f64> = book.groups[0].offers.iter().map(BulkOffer::each).collect();
        assert!(each.is_sorted(), "{each:?}");
    }

    #[test]
    fn odd_offers_are_left_out_and_groups_hold_eight() {
        let offer = |pay: &str, amount: f64, get: &str, n: usize| {
            serde_json::json!({
                "listing": {
                    "account": {"name": "A"},
                    "offers": vec![serde_json::json!({
                        "exchange": {"currency": pay, "amount": amount},
                        "item": {"currency": get, "amount": 1, "stock": 3}
                    }); n]
                }
            })
        };
        let mut results: Vec<serde_json::Value> = (1..=10)
            .map(|i| offer("exalted", f64::from(11 - i), "chaos", 1))
            .collect();
        results.push(offer("exalted", 0.5, "chaos", 2)); // two trades in one
        results.push(offer("exalted", 0.5, "divine", 1)); // not what was asked for
        results.push(offer("regal", 0.5, "chaos", 1)); // not paid in a core currency
        results.push(serde_json::Value::Null);
        let response: ExchangeResponse =
            serde_json::from_value(serde_json::json!({"id": "x", "result": results, "total": 14}))
                .unwrap();
        assert_eq!(response.result.len(), 13, "the null is dropped");
        let book = summarize(&response, "chaos", SystemTime::now());
        assert_eq!(book.groups.len(), 1);
        let g = &book.groups[0];
        assert_eq!((g.found, g.offers.len()), (10, SHOWN));
        assert_eq!(g.offers[0].pay, 1.0);
        assert_eq!(g.offers[0].age, None);
    }
}
