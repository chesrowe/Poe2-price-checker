//! Price drivers: which mods the dearer listings have and the cheaper ones
//! don't. A search fetches up to 100 listings, all with the stats it asked
//! for; past those, they differ. For each other stat that enough of them
//! have, and enough lack, the median asking price of those with it is set
//! against those without. A mod your item has but the search left out is
//! one to turn on; one it lacks explains why dearer listings are dearer.
//!
//! These are asking prices, and a mod can ride along with what really sets
//! a price, so a driver is a lead, not a proof; it needs no extra request.

use std::collections::HashMap;

use serde::Serialize;

use crate::item::ModKind;
use crate::price::Listing;
use crate::query::QueryPlan;
use crate::versus::{listing_stats, stat_key};

/// Fewer counted listings than this say nothing.
const MIN_LISTINGS: usize = 6;
/// Each side (with the mod, without it) needs this many.
const MIN_SIDE: usize = 2;
/// Listings with the mod must ask this many times those without.
const MIN_RATIO: f64 = 1.5;
/// At most this many drivers are shown.
const MOST: usize = 4;

/// A mod the dearer listings have.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Driver {
    /// The item's line when the item has the mod, else the stat's wording
    /// (`#% increased Attack Speed`).
    pub text: String,
    /// The item has it: the search left it out, so its filter could go on.
    /// The index is into `plan.stats`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_item: Option<usize>,
    /// How many counted listings have it, and how many don't.
    pub with: usize,
    pub without: usize,
    /// Median asking price of those with it over those without.
    pub ratio: f64,
}

impl Driver {
    /// "Listings with it ask 2.3x as much (7 of 15)".
    pub fn text(&self) -> String {
        format!(
            "Listings with it ask {:.1}x as much ({} of {})",
            self.ratio,
            self.with,
            self.with + self.without
        )
    }
}

/// The drivers among `listings` (those the estimate counts, with a
/// comparable price), dearest-making first.
pub fn drivers(plan: &QueryPlan, listings: &[Listing]) -> Vec<Driver> {
    let counted: Vec<(&Listing, f64)> = listings
        .iter()
        .filter(|l| l.left_out.is_none())
        .filter_map(|l| Some((l, l.value()?)))
        .collect();
    if counted.len() < MIN_LISTINGS {
        return Vec::new();
    }
    // Stats the search asked for: every listing has them.
    let searched: Vec<&str> = plan
        .stats
        .iter()
        .filter(|s| s.enabled)
        .flat_map(|s| s.trade_ids.iter().map(|t| stat_key(t)))
        .collect();

    // Each stat's wording, and which listings have it.
    let mut wording: HashMap<String, String> = HashMap::new();
    let mut has: Vec<Vec<String>> = Vec::new();
    for (l, _) in &counted {
        let mut keys = Vec::new();
        for m in listing_stats(&l.details) {
            if matches!(m.kind, ModKind::Implicit | ModKind::Enchant | ModKind::Rune) {
                continue;
            }
            let Some(key) = m.trade_ids.first().map(|t| stat_key(t).to_owned()) else {
                continue;
            };
            if searched.contains(&key.as_str()) || keys.contains(&key) {
                continue;
            }
            wording.entry(key.clone()).or_insert(m.reference);
            keys.push(key);
        }
        has.push(keys);
    }

    let mut found: Vec<Driver> = wording
        .into_iter()
        .filter_map(|(key, reference)| {
            let (with, without): (Vec<f64>, Vec<f64>) = counted
                .iter()
                .zip(&has)
                .map(|((_, v), keys)| (*v, keys.contains(&key)))
                .fold((Vec::new(), Vec::new()), |(mut w, mut o), (v, yes)| {
                    if yes {
                        w.push(v)
                    } else {
                        o.push(v)
                    }
                    (w, o)
                });
            if with.len() < MIN_SIDE || without.len() < MIN_SIDE {
                return None;
            }
            let ratio = median(with.clone()) / median(without.clone());
            // NaN (nothing to divide by) is no driver either.
            if ratio.is_nan() || ratio < MIN_RATIO {
                return None;
            }
            let on_item = plan
                .stats
                .iter()
                .position(|s| !s.enabled && s.trade_ids.iter().any(|t| stat_key(t) == key));
            Some(Driver {
                text: on_item.map_or(reference, |i| plan.stats[i].text.clone()),
                on_item,
                with: with.len(),
                without: without.len(),
                ratio,
            })
        })
        .collect();
    found.sort_by(|a, b| b.ratio.total_cmp(&a.ratio).then(a.text.cmp(&b.text)));
    found.truncate(MOST);
    found
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::estimate::SearchFacts;
    use crate::price::tests::{fetched, rates};
    use crate::price::{parse_time, summarize};

    /// Fresh instant-buyout listings from different sellers, each with
    /// these explicit mods, at these prices (exalted).
    fn listings(offers: &[(f64, &[&str])], plan: &QueryPlan) -> Vec<Listing> {
        let json: Vec<String> = offers
            .iter()
            .enumerate()
            .map(|(i, (price, mods))| {
                let mods = serde_json::to_string(mods).unwrap();
                format!(
                    r#"{{"id":"x","listing":{{"indexed":"2026-12-10T18:00:00Z","fee":5,
                    "account":{{"name":"s{i}","online":{{"league":"Standard"}}}},
                    "price":{{"type":"~price","amount":{price},"currency":"exalted"}}}},
                    "item":{{"explicitMods":{mods}}}}}"#
                )
            })
            .collect();
        let n = json.len() as u64;
        let facts = SearchFacts {
            plan: Some(plan),
            ..SearchFacts::default()
        };
        let now = parse_time("2026-12-10T21:00:00Z").unwrap();
        summarize(
            &fetched(&json),
            n,
            false,
            Some(&rates()),
            "exalted",
            now,
            facts,
        )
        .listings
    }

    fn wand_plan() -> QueryPlan {
        let path = format!(
            "{}/../../fixtures/items/ee2_wand_rare_item.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        let item = crate::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        let options =
            crate::query::QueryOptions::from_config(&crate::config::Config::default(), None);
        crate::query::build(&item, &options)
    }

    const SPEED: &str = "12% increased Cast Speed";
    const LIFE: &str = "+40 to maximum Life";
    const REGEN: &str = "25% increased Mana Regeneration Rate";

    #[test]
    fn a_mod_the_dear_listings_share_is_a_driver() {
        let plan = wand_plan();
        let l = listings(
            &[
                (10.0, &[LIFE]),
                (11.0, &[]),
                (12.0, &[LIFE]),
                (13.0, &[]),
                (30.0, &[SPEED, LIFE]),
                (32.0, &[SPEED]),
                (35.0, &[SPEED]),
            ],
            &plan,
        );
        let d = drivers(&plan, &l);
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(d[0].text, "#% increased Cast Speed");
        assert_eq!((d[0].with, d[0].without), (3, 4));
        assert!((d[0].ratio - 32.0 / 11.5).abs() < 1e-9, "{}", d[0].ratio);
        assert_eq!(d[0].text(), "Listings with it ask 2.8x as much (3 of 7)");
    }

    #[test]
    fn too_few_listings_say_nothing() {
        let plan = wand_plan();
        let l = listings(
            &[(10.0, &[]), (11.0, &[]), (30.0, &[SPEED]), (35.0, &[SPEED])],
            &plan,
        );
        assert!(drivers(&plan, &l).is_empty());
    }

    #[test]
    fn a_mod_on_the_item_left_out_of_the_search_points_at_its_filter() {
        let mut plan = wand_plan();
        let i = plan
            .stats
            .iter()
            .position(|s| s.text.contains("Mana Regeneration"))
            .expect("the wand has mana regeneration");
        plan.stats[i].enabled = false;
        let l = listings(
            &[
                (10.0, &[]),
                (11.0, &[]),
                (12.0, &[]),
                (30.0, &[REGEN]),
                (32.0, &[REGEN]),
                (35.0, &[REGEN]),
            ],
            &plan,
        );
        let d = drivers(&plan, &l);
        assert_eq!(d[0].on_item, Some(i));
        assert_eq!(d[0].text, plan.stats[i].text);
    }

    #[test]
    fn medians() {
        assert_eq!(median(vec![3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(vec![4.0, 1.0, 2.0, 3.0]), 2.5);
    }
}
