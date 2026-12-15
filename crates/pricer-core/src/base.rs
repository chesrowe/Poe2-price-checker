//! Good-base detection: what a normal or magic item is worth as a base to
//! craft on, before it is vendored. A base search names the base type and
//! asks for at least the item's level, with no mods; the verdict sets its
//! estimate against `good_base_min` (in exalted orbs).

use serde::Serialize;

use crate::price::{Money, Rates, Summary};
use crate::query::QueryPlan;

/// What a base search found.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Verdict {
    /// Worth keeping: its estimate is at least `good_base_min`.
    Good { worth: Money },
    /// Listed, but for less.
    Ordinary { worth: Money },
    /// Nobody lists this base at this item level.
    Unlisted,
}

impl Verdict {
    pub fn text(&self) -> String {
        match self {
            Verdict::Good { worth } => format!("Good base: worth about {worth} to crafters"),
            Verdict::Ordinary { worth } => {
                format!("Ordinary base (about {worth}): fine to vendor")
            }
            Verdict::Unlisted => {
                "Nobody lists this base at this item level: likely not sought after".to_owned()
            }
        }
    }
}

/// Makes `plan` a base search: the base type named, at least the item's
/// level, every mod, total, damage and defence filter off. `false` (and
/// nothing changed) when the plan has no base to name.
pub fn as_base(plan: &mut QueryPlan) -> bool {
    let Some(base) = plan.item_base.clone() else {
        return false;
    };
    plan.base_type = Some(base);
    plan.as_base = true;
    if let Some(level) = &mut plan.item_level {
        level.enabled = true;
        level.min = level.value;
    }
    for s in &mut plan.stats {
        s.enabled = false;
    }
    if let Some(d) = &mut plan.dps {
        d.enabled = false;
    }
    for d in &mut plan.defences {
        d.enabled = false;
    }
    true
}

/// Whether `plan` is a base search: a named base of gear, by item level,
/// with no mod or property filter on.
pub fn is_base_search(plan: &QueryPlan) -> bool {
    plan.rarity == Some("nonunique")
        && plan.base_type.is_some()
        && plan.item_level.is_some_and(|l| l.enabled)
        && mods_off(plan)
}

/// Whether a search's answer is what the item itself is worth: not when
/// "Price as a base" made it a base search and its mods are still off
/// (widening it, without the item level or the base, doesn't make it the
/// item's price). A plan built that way at once (a normal item, an
/// unidentified one) is the item's own price.
pub fn prices_the_item(plan: &QueryPlan) -> bool {
    // An unidentified item has no mods to search by: it is worth what its
    // base is, however the search was made (`build` sets `identified` to
    // `Some(false)` only for one).
    plan.identified == Some(false) || !(plan.as_base && mods_off(plan))
}

/// No mod, damage or defence filter is on.
fn mods_off(plan: &QueryPlan) -> bool {
    plan.stats.iter().all(|s| !s.enabled)
        && plan.dps.as_ref().is_none_or(|d| !d.enabled)
        && plan.defences.iter().all(|d| !d.enabled)
}

/// The verdict on a base search's listings; `None` for another search, or
/// when the estimate can't be set against `min_exalted`.
pub fn verdict(
    plan: &QueryPlan,
    summary: &Summary,
    rates: Option<&Rates>,
    min_exalted: u32,
) -> Option<Verdict> {
    if !is_base_search(plan) {
        return None;
    }
    let Some(e) = &summary.estimate else {
        return (summary.total == 0).then_some(Verdict::Unlisted);
    };
    let worth = e.fair.clone();
    let good = match rates {
        Some(r) => {
            r.to_primary(worth.amount, &worth.currency)?
                >= r.to_primary(f64::from(min_exalted), "exalted")?
        }
        None if worth.currency == "exalted" => worth.amount >= f64::from(min_exalted),
        None => return None,
    };
    Some(if good {
        Verdict::Good { worth }
    } else {
        Verdict::Ordinary { worth }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::query::{QueryOptions, build};

    fn plan_of(name: &str) -> QueryPlan {
        let path = format!("{}/../../fixtures/items/{name}", env!("CARGO_MANIFEST_DIR"));
        let item = crate::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        build(&item, &QueryOptions::from_config(&Config::default(), None))
    }

    fn summary(fair: Option<f64>, total: u64) -> Summary {
        let ex = |amount| Money {
            amount,
            currency: "exalted".to_owned(),
        };
        Summary {
            lowest: fair.map(ex),
            estimate: fair.map(|f| crate::estimate::Estimate {
                fast: ex(f),
                fair: ex(f),
                confidence: crate::estimate::Confidence::High,
                why: Vec::new(),
                sellers: 5,
                asking: crate::estimate::Asking {
                    low: ex(f),
                    high: ex(f),
                },
                at_least: false,
            }),
            total,
            inexact: false,
            listings: Vec::new(),
            price_fixed: false,
            worthless: false,
            worthless_why: None,
            drivers: Vec::new(),
        }
    }

    #[test]
    fn a_normal_item_is_searched_as_a_base() {
        let plan = plan_of("ee2_normal_item.txt");
        assert!(is_base_search(&plan));
        assert!(
            prices_the_item(&plan),
            "a normal item's price is its base's"
        );
        let mut unidentified = plan_of("ee2_unidentified_base.txt");
        assert!(is_base_search(&unidentified), "searched by its base");
        assert!(
            prices_the_item(&unidentified),
            "an unidentified item's base search is its own price"
        );
        // Defensive: the panel doesn't offer "Price as a base" on an
        // unidentified item, but were it pressed, it has no mods, so the
        // base's price is its own.
        if let Some(level) = &mut unidentified.item_level {
            level.enabled = false;
        }
        assert!(as_base(&mut unidentified));
        assert!(prices_the_item(&unidentified));
        assert_eq!(
            verdict(&plan, &summary(Some(25.0), 12), None, 10),
            Some(Verdict::Good {
                worth: Money {
                    amount: 25.0,
                    currency: "exalted".to_owned()
                }
            })
        );
        assert!(matches!(
            verdict(&plan, &summary(Some(3.0), 12), None, 10),
            Some(Verdict::Ordinary { .. })
        ));
        assert_eq!(
            verdict(&plan, &summary(None, 0), None, 10),
            Some(Verdict::Unlisted)
        );
    }

    #[test]
    fn a_magic_item_becomes_a_base_search_on_request() {
        let mut plan = plan_of("ee2_magic_item.txt");
        assert!(!is_base_search(&plan), "a magic item searches its mods");
        assert_eq!(verdict(&plan, &summary(Some(25.0), 12), None, 10), None);
        assert!(prices_the_item(&plan));
        assert!(as_base(&mut plan));
        assert!(is_base_search(&plan));
        assert!(
            !prices_the_item(&plan),
            "a magic item priced as a base isn't the item's price"
        );
        // Widened (no item level, no base): still the base's worth.
        let mut wider = plan.clone();
        if let Some(level) = &mut wider.item_level {
            level.enabled = false;
        }
        wider.base_type = None;
        assert!(
            !prices_the_item(&wider),
            "a wider base search isn't the item's price"
        );
        // A mod turned back on: the item's price again.
        plan.stats[0].enabled = true;
        assert!(prices_the_item(&plan));
        assert_eq!(plan.base_type.as_deref(), Some("Temple Maul"));
        assert_eq!(
            plan.item_level.map(|l| (l.min, l.enabled)),
            Some((32, true))
        );
    }
}
