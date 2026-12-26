//! Currency to flip on the game's exchange: the Flips tab's second list
//! (Ches, 2026-12-26: "these chaoses are trading for more exalts than
//! usual"). Pure, like the rest of this crate.
//!
//! The exchange trades an item for each currency in a market of its own, and
//! the markets don't agree. On 2026-12-26 an Omen of Light cost 4258 exalted
//! or 14.5 divine, and 4258 exalted were worth 12.4 divine: bought with one
//! and sold for the other, it made 17%. Those are the [`Gap`]s. A [`Move`]
//! is a rate away from its own last week.
//!
//! **A rate on the move is no gap.** An hour later a divine had gone from
//! its usual 306 exalted to 347, and four items "made" 15 to 17%, every one
//! bought with exalted and sold for divines: their prices, averages of what
//! traded, still had the divine at 296. So a gap counts only if it is there
//! by the week's usual rates between the currencies as well as by now's,
//! and is said to be the smaller of the two.
//!
//! **What it can't promise.** poe.ninja's rates are up to an hour old and
//! are what traded, not what is on offer now; a gap closes as people use
//! it; and the exchange takes a fee in gold. So both lists say what to
//! check in the game rather than what to do, a market hardly used
//! ([`LEAST_DAILY`], [`LEAST_VOLUME`]) isn't listed at all, and nothing
//! here brings up a note: the same gaps stand for days, and would nag.
//!
//! **What it costs.** poe.ninja gives the markets one item at a time, and
//! the app sends it at most 30 requests an hour (CLAUDE.md, rule 6): so
//! only the [`ASKED`] busiest items are asked for, at most hourly, and only
//! while the list is on screen.

use serde::{Deserialize, Serialize};

use crate::ninja::{ExchangeItem, ExchangeOverview};
use crate::price::{Money, Rates};

/// The overviews the items come from: the categories with the most traded.
pub const KINDS: [&str; 2] = ["Currency", "Ritual"];
/// The currencies prices are paid in. Always looked at themselves, too.
const PAID_IN: [&str; 3] = ["divine", "exalted", "chaos"];
/// How many items' markets are asked for: with the overviews, a third of
/// poe.ninja's hourly budget.
pub const ASKED: usize = 8;
/// The least gap worth the clicks and the fee, in percent.
pub const LEAST_GAP: f64 = 5.0;
/// The least difference from the week's average worth showing, in percent:
/// rates move this much from one day to the next by themselves.
pub const LEAST_MOVE: f64 = 8.0;
/// The least traded a day in a market, in items and in divines: below, the
/// rate is a few people's trades and an order there may wait for days.
const LEAST_DAILY: f64 = 10.0;
const LEAST_VOLUME: f64 = 100.0;
/// How many days before today make "usual", and the fewest that will do.
const USUAL_DAYS: usize = 7;
const LEAST_DAYS: usize = 3;

/// poe.ninja's page of one exchange item: its price in each market.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Details {
    pub item: ExchangeItem,
    pub pairs: Vec<Pair>,
}

/// One market of an item.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Pair {
    /// The currency paid.
    pub id: String,
    /// How many of it one item costs.
    pub rate: f64,
    /// What was traded in a day, in the overviews' primary currency.
    pub volume_primary_value: f64,
    /// One entry a day, today's first.
    pub history: Vec<Day>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Day {
    pub rate: f64,
}

/// An item to ask poe.ninja about: its category and its page's id.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub kind: &'static str,
    pub details_id: String,
}

/// Which items to ask about: chaos and divine for themselves, then the
/// busiest that cost no more than `spend` (in the overviews' primary
/// currency, a divine on every league seen; `None`: no limit set).
/// Exalted needs no asking: its two markets are the others' seen from the
/// other side.
pub fn asks(overviews: &[(&'static str, &ExchangeOverview)], spend: Option<f64>) -> Vec<Ask> {
    let mut busy: Vec<(f64, Ask)> = Vec::new();
    for (kind, o) in overviews {
        for item in &o.items {
            let Some(line) = o.lines.iter().find(|l| l.id == item.id) else {
                continue;
            };
            let volume = line.volume_primary_value.unwrap_or(0.0);
            if item.details_id.is_empty()
                || PAID_IN.contains(&item.id.as_str())
                || volume < LEAST_VOLUME
                || spend.is_some_and(|s| line.primary_value > s)
            {
                continue;
            }
            busy.push((
                volume,
                Ask {
                    kind,
                    details_id: item.details_id.clone(),
                },
            ));
        }
    }
    busy.sort_by(|a, b| b.0.total_cmp(&a.0));
    ["chaos-orb", "divine-orb"]
        .into_iter()
        .map(|id| Ask {
            kind: "Currency",
            details_id: id.to_owned(),
        })
        .chain(busy.into_iter().map(|(_, a)| a))
        .take(ASKED)
        .collect()
}

/// An item cheaper in one currency than another pays for it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Gap {
    /// The trade site's id, for its picture, and the name.
    pub id: String,
    pub name: String,
    /// Bought for this, sold for that: each for one item.
    pub buy: Money,
    pub sell: Money,
    /// What one makes, in the currency it is sold for.
    pub gain: Money,
    pub percent: f64,
    /// How many are traded a day in the quieter of the two markets.
    pub daily: f64,
}

/// A rate well off its last week.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Move {
    pub id: String,
    pub name: String,
    pub now: Money,
    pub usual: Money,
    /// Above usual (positive) or below, in percent.
    pub percent: f64,
}

/// What the list shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CurrencyFlips {
    /// The widest first.
    pub gaps: Vec<Gap>,
    /// The furthest off first.
    pub moves: Vec<Move>,
}

/// The markets of an item busy enough to use, with what a unit of the
/// currency paid is worth.
fn markets<'a>(d: &'a Details, rates: &Rates) -> Vec<(&'a Pair, f64)> {
    // The volume is in poe.ninja's primary currency; the limits are in
    // divines, whatever that is.
    let Some(divine) = rates.to_primary(1.0, "divine") else {
        return Vec::new();
    };
    d.pairs
        .iter()
        .filter(|p| PAID_IN.contains(&p.id.as_str()) && p.id != d.item.id)
        .filter(|p| p.rate.is_finite() && p.rate > 0.0)
        .filter_map(|p| Some((p, rates.to_primary(1.0, &p.id)?)))
        .filter(|(p, worth)| {
            p.volume_primary_value >= LEAST_VOLUME * divine
                && p.volume_primary_value / (p.rate * worth) >= LEAST_DAILY
        })
        .collect()
}

fn money(amount: f64, currency: &str) -> Money {
    Money {
        amount,
        currency: currency.to_owned(),
    }
}

/// A market's rate over the days before today, on average; `None` with too
/// few of them to say.
fn usual(p: &Pair) -> Option<f64> {
    let days: Vec<f64> = p
        .history
        .iter()
        .skip(1)
        .take(USUAL_DAYS)
        .map(|h| h.rate)
        .filter(|r| r.is_finite() && *r > 0.0)
        .collect();
    (days.len() >= LEAST_DAYS).then(|| days.iter().sum::<f64>() / days.len() as f64)
}

/// How many of each currency a divine usually brings, off its own page.
fn usual_per_divine(details: &[Details], currency: &str) -> Option<f64> {
    if currency == "divine" {
        return Some(1.0);
    }
    let divine = details.iter().find(|d| d.item.id == "divine")?;
    usual(divine.pairs.iter().find(|p| p.id == currency)?)
}

/// The widest gap between an item's markets, if it is wide enough by the
/// usual rates too (`all`: every page read, the divine's among them).
fn gap(d: &Details, all: &[Details], rates: &Rates) -> Option<Gap> {
    let markets = markets(d, rates);
    let cost = |(p, worth): &(&Pair, f64)| p.rate * worth;
    let low = markets.iter().min_by(|a, b| cost(a).total_cmp(&cost(b)))?;
    let high = markets.iter().max_by(|a, b| cost(a).total_cmp(&cost(b)))?;
    let now = cost(high) / cost(low);
    let usually = |p: &Pair| Some(p.rate / usual_per_divine(all, &p.id)?);
    // Without the divine's page there is only now's rate to go by.
    let then = usually(high.0).zip(usually(low.0)).map(|(h, l)| h / l);
    let share = 1.0 - 1.0 / now.min(then.unwrap_or(now));
    let percent = (now.min(then.unwrap_or(now)) - 1.0) * 100.0;
    if percent < LEAST_GAP {
        return None;
    }
    let daily = |m: &(&Pair, f64)| m.0.volume_primary_value / cost(m);
    Some(Gap {
        id: d.item.id.clone(),
        name: d.item.name.clone(),
        buy: money(low.0.rate, &low.0.id),
        sell: money(high.0.rate, &high.0.id),
        gain: money(high.0.rate * share, &high.0.id),
        percent,
        daily: daily(low).min(daily(high)),
    })
}

/// How far each busy market is from its week, for `d`.
fn moves(d: &Details, rates: &Rates) -> Vec<Move> {
    let mut found = Vec::new();
    for (p, _) in markets(d, rates) {
        let Some(usual) = usual(p) else {
            continue;
        };
        let percent = (p.rate / usual - 1.0) * 100.0;
        if percent.abs() >= LEAST_MOVE {
            found.push(Move {
                id: d.item.id.clone(),
                name: d.item.name.clone(),
                now: money(p.rate, &p.id),
                usual: money(usual, &p.id),
                percent,
            });
        }
    }
    found
}

/// Both lists, from the items' pages.
pub fn find(details: &[Details], rates: &Rates) -> CurrencyFlips {
    let mut out = CurrencyFlips::default();
    for d in details {
        out.gaps.extend(gap(d, details, rates));
        let moves = moves(d, rates);
        if PAID_IN.contains(&d.item.id.as_str()) {
            // "A chaos for more exalted than usual": each market of the
            // main currencies is news of its own. Divine against chaos is
            // the chaos page's line seen from the other side.
            out.moves.extend(
                moves
                    .into_iter()
                    .filter(|m| !(d.item.id == "divine" && m.now.currency == "chaos")),
            );
        } else {
            // Any other item moves in all its markets at once: one line,
            // for its busiest (poe.ninja lists no order to rely on).
            let busiest = d
                .pairs
                .iter()
                .max_by(|a, b| a.volume_primary_value.total_cmp(&b.volume_primary_value));
            out.moves.extend(
                moves
                    .into_iter()
                    .find(|m| busiest.is_some_and(|p| p.id == m.now.currency)),
            );
        }
    }
    out.gaps.sort_by(|a, b| b.percent.total_cmp(&a.percent));
    out.moves
        .sort_by(|a, b| b.percent.abs().total_cmp(&a.percent.abs()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 344.2 exalted or 24.54 chaos to the divine, as on 2026-12-26.
    fn rates() -> Rates {
        let o: ExchangeOverview = serde_json::from_value(json!({
            "core": {"primary": "divine", "rates": {"exalted": 344.2, "chaos": 24.54}},
        }))
        .unwrap();
        Rates::from_overview(&o).unwrap()
    }

    /// Each market: currency, rate, a day's volume in divines, the rate on
    /// each day before.
    fn item(id: &str, markets: &[(&str, f64, f64, f64)]) -> Details {
        let pairs: Vec<_> = markets
            .iter()
            .map(|(c, rate, volume, before)| {
                let mut history = vec![json!({"rate": rate})];
                history.extend((0..14).map(|_| json!({"rate": before})));
                json!({"id": c, "rate": rate, "volumePrimaryValue": volume, "history": history})
            })
            .collect();
        serde_json::from_value(json!({"item": {"id": id, "name": id}, "pairs": pairs})).unwrap()
    }

    #[test]
    fn an_item_is_bought_where_it_is_cheap_and_sold_where_it_is_dear() {
        // An Omen of Light's real figures.
        let omen = item(
            "omen-of-light",
            &[
                ("divine", 14.54, 66434.0, 14.54),
                ("exalted", 4258.0, 164.9, 4258.0),
                ("chaos", 348.5, 22649.0, 348.5),
            ],
        );
        let found = find(&[omen], &rates());
        let [g] = &found.gaps[..] else {
            panic!("{found:?}")
        };
        assert_eq!((&*g.buy.currency, &*g.sell.currency), ("exalted", "divine"));
        assert!((g.percent - 17.5).abs() < 0.2, "{}", g.percent);
        assert!((g.gain.amount - 2.17).abs() < 0.02, "{}", g.gain);
        assert!((13.0..14.0).contains(&g.daily), "{}", g.daily);
        assert!(found.moves.is_empty(), "as it was all week");
    }

    /// 2026-12-26, 16:00 UTC: the divine up 13% on its week, and every item
    /// "cheaper" in exalted by just that.
    #[test]
    fn a_divine_on_the_move_makes_no_gap() {
        let divine = item("divine", &[("exalted", 344.2, 15_049.0, 306.0)]);
        let omen = item(
            "omen-of-light",
            &[
                ("divine", 14.64, 66434.0, 14.64),
                ("exalted", 4314.0, 260.0, 4314.0),
            ],
        );
        assert_eq!(find(&[divine.clone(), omen], &rates()).gaps, []);
        // One wider than that is a gap, by as much as is left of it.
        let wide = item(
            "omen-of-light",
            &[
                ("divine", 14.64, 66434.0, 14.64),
                ("exalted", 3672.0, 260.0, 3672.0),
            ],
        );
        let found = find(&[divine, wide], &rates());
        // 3672 are 12 divines at 306.
        assert!((found.gaps[0].percent - 22.0).abs() < 0.1, "{found:?}");
        assert!((found.gaps[0].gain.amount - 2.64).abs() < 0.01);
    }

    #[test]
    fn a_market_hardly_used_or_a_small_gap_is_no_flip() {
        let quiet = item(
            "a",
            &[
                ("divine", 14.54, 9000.0, 14.54),
                ("exalted", 4258.0, 50.0, 4258.0),
            ],
        );
        let close = item(
            "b",
            &[
                ("divine", 1.0, 9000.0, 1.0),
                ("exalted", 335.0, 900.0, 335.0),
            ],
        );
        assert_eq!(find(&[quiet, close], &rates()), CurrencyFlips::default());
    }

    #[test]
    fn chaos_paying_more_exalted_than_usual_is_said_once() {
        let chaos = item(
            "chaos",
            &[
                ("divine", 0.04074, 326_795.0, 0.0405),
                ("exalted", 15.11, 4370.0, 13.0),
            ],
        );
        let divine = item(
            "divine",
            &[
                ("exalted", 344.2, 15049.0, 344.0),
                ("chaos", 24.54, 326_795.0, 20.0),
            ],
        );
        let found = find(&[chaos, divine], &rates());
        let [m] = &found.moves[..] else {
            panic!("{found:?}")
        };
        assert_eq!((&*m.id, &*m.now.currency), ("chaos", "exalted"));
        assert!((m.percent - 16.2).abs() < 0.1);
    }

    #[test]
    fn the_busiest_affordable_items_are_asked_about() {
        let line = |id: &str, value: f64, volume: f64| {
            (
                json!({"id": id, "name": id, "detailsId": format!("{id}-page")}),
                json!({"id": id, "primaryValue": value, "volumePrimaryValue": volume}),
            )
        };
        let (items, lines): (Vec<_>, Vec<_>) = [
            line("mirror", 2000.0, 90_000.0),
            line("chaos", 0.04, 300_000.0),
            line("annul", 0.4, 20_000.0),
            line("omen", 14.0, 60_000.0),
            line("scrap", 0.01, 20.0),
        ]
        .into_iter()
        .unzip();
        let o: ExchangeOverview =
            serde_json::from_value(json!({"items": items, "lines": lines})).unwrap();
        let ids = |spend| -> Vec<String> {
            asks(&[("Currency", &o)], spend)
                .into_iter()
                .map(|a| a.details_id)
                .collect()
        };
        assert_eq!(
            ids(Some(20.0)),
            ["chaos-orb", "divine-orb", "omen-page", "annul-page"]
        );
        assert_eq!(ids(None)[2], "mirror-page");
    }
}
