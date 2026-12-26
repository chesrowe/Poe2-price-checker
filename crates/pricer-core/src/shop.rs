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

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::trade::FetchResult;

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

#[cfg(test)]
mod tests {
    use super::*;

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
