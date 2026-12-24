//! Price-move alerts on Market at a glance's favourites: the price each
//! favourite had when it was last looked at (its baseline, kept between
//! runs as `alerts.json`), and the ones that have moved by at least the
//! configured share since. A move stays until it is marked seen, which
//! makes today's price the new baseline.
//!
//! Prices are measured in the display currency (exalted, say), as the
//! board shows them: in divines, every favourite would move whenever the
//! divine itself did. Baselines belong to a league: a new one starts them
//! afresh.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::market::Row;
use crate::price::Money;

/// Each favourite's price when last looked at, and the league it was in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Baselines {
    /// The league the baselines are of ("" before the first board).
    #[serde(default)]
    pub league: String,
    pub seen: HashMap<String, Money>,
}

/// A favourite whose price moved.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Move {
    /// Its favourite key (`Ritual:omen-of-light`).
    pub key: String,
    pub name: String,
    /// The change since the baseline, in percent.
    pub pct: f64,
    /// Its price now, as the board shows it.
    pub now: Money,
}

impl Move {
    /// "Omen of Light +18% (now 151 ex)".
    pub fn text(&self) -> String {
        format!("{} {:+.0}% (now {})", self.name, self.pct, self.now)
    }
}

/// A row's price to measure moves in: its value in the display currency
/// (in divines, without the rates).
fn measured(row: &Row) -> Option<Money> {
    row.value
        .clone()
        .or_else(|| {
            row.divines.map(|amount| Money {
                amount,
                currency: "divine".to_owned(),
            })
        })
        .filter(|m| m.amount > 0.0 && m.amount.is_finite())
}

impl Baselines {
    /// Reads saved baselines one by one: one that isn't a usable price is
    /// left out alone (a bare number from before prices had a currency is
    /// one: it starts again). A file that isn't JSON at all is none.
    pub fn from_json(json: &str) -> Self {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
            return Self::default();
        };
        let seen = match value.get("seen") {
            Some(serde_json::Value::Object(map)) => map
                .iter()
                .filter_map(|(k, v)| {
                    let price: Money = serde_json::from_value(v.clone()).ok()?;
                    (price.amount > 0.0 && price.amount.is_finite()).then(|| (k.clone(), price))
                })
                .collect(),
            _ => HashMap::new(),
        };
        let league = value
            .get("league")
            .and_then(|l| l.as_str())
            .unwrap_or_default()
            .to_owned();
        Self { league, seen }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("baselines always serialize")
    }

    /// The moves among `rows` (favourite key, row) of at least `pct`
    /// percent either way, in `league`. A favourite seen for the first time
    /// (or last seen in another currency) takes its price as its baseline,
    /// and so hasn't moved; another league starts every baseline again.
    /// Says whether a baseline was added, for saving.
    pub fn moves(&mut self, rows: &[(String, &Row)], pct: u32, league: &str) -> (Vec<Move>, bool) {
        let mut added = false;
        if !league.is_empty() && self.league != league {
            self.seen.clear();
            self.league = league.to_owned();
            added = true;
        }
        let mut found = Vec::new();
        for (key, row) in rows {
            let Some(now) = measured(row) else {
                continue;
            };
            let then = match self.seen.get(key) {
                Some(then) if then.currency == now.currency => then.amount,
                _ => {
                    self.seen.insert(key.clone(), now);
                    added = true;
                    continue;
                }
            };
            if pct == 0 {
                continue;
            }
            let change = (now.amount / then - 1.0) * 100.0;
            if change.abs() >= f64::from(pct) {
                found.push(Move {
                    key: key.clone(),
                    name: row.name.clone(),
                    pct: change,
                    now: row.price.clone(),
                });
            }
        }
        found.sort_by(|a, b| b.pct.abs().total_cmp(&a.pct.abs()));
        (found, added)
    }

    /// Marks moves seen: their price now is their new baseline.
    pub fn seen(&mut self, rows: &[(String, &Row)], keys: &[String]) {
        for (key, row) in rows {
            if keys.contains(key)
                && let Some(now) = measured(row)
            {
                self.seen.insert(key.clone(), now);
            }
        }
    }

    /// Drops baselines of rows no longer starred.
    pub fn keep_only(&mut self, favourites: &[String]) {
        self.seen.retain(|k, _| favourites.contains(k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAGUE: &str = "Rise of the Abyssal";

    fn ex(amount: f64) -> Money {
        Money {
            amount,
            currency: "exalted".to_owned(),
        }
    }

    /// A row worth `exalted` (and, at 100 ex a divine, its divines).
    fn row(name: &str, exalted: f64) -> Row {
        Row {
            id: name.to_lowercase(),
            name: name.to_owned(),
            price: ex(exalted),
            divines: Some(exalted / 100.0),
            value: Some(ex(exalted)),
            change: None,
            sparkline: None,
            volume: None,
            thin: false,
            base: None,
            looked_up: None,
        }
    }

    #[test]
    fn a_first_sighting_is_a_baseline_and_a_big_move_is_an_alert() {
        let mut b = Baselines::default();
        let light = row("Light", 100.0);
        let rows = vec![("Ritual:light".to_owned(), &light)];
        let (moves, added) = b.moves(&rows, 15, LEAGUE);
        assert!(moves.is_empty() && added);

        let up = row("Light", 120.0);
        let rows = vec![("Ritual:light".to_owned(), &up)];
        let (moves, added) = b.moves(&rows, 15, LEAGUE);
        assert!(!added);
        assert_eq!(moves.len(), 1);
        assert!((moves[0].pct - 20.0).abs() < 1e-9);
        assert_eq!(moves[0].text(), "Light +20% (now 120 ex)");

        // Under the threshold: no alert.
        let (moves, _) = b.moves(&rows, 25, LEAGUE);
        assert!(moves.is_empty());
        // 0 is off.
        let (moves, _) = b.moves(&rows, 0, LEAGUE);
        assert!(moves.is_empty());

        // Seen: the new price is the baseline.
        b.seen(&rows, &["Ritual:light".to_owned()]);
        let (moves, _) = b.moves(&rows, 15, LEAGUE);
        assert!(moves.is_empty());
    }

    #[test]
    fn the_divine_moving_doesnt_move_a_favourite_priced_in_exalted() {
        let mut b = Baselines::default();
        let omen = row("Omen", 50.0);
        b.moves(&[("k".to_owned(), &omen)], 15, LEAGUE);
        // The divine went from 100 ex to 125: the omen's divines fell 20%,
        // its exalted price didn't.
        let mut same = row("Omen", 50.0);
        same.divines = Some(0.4);
        let (moves, _) = b.moves(&[("k".to_owned(), &same)], 15, LEAGUE);
        assert!(moves.is_empty(), "{moves:?}");
    }

    #[test]
    fn a_new_league_starts_the_baselines_again() {
        let mut b = Baselines::default();
        let omen = row("Omen", 50.0);
        b.moves(&[("k".to_owned(), &omen)], 15, LEAGUE);
        assert_eq!(b.league, LEAGUE);
        // Launch day: a tenth of the price, in a new league. Not a move.
        let new = row("Omen", 5.0);
        let (moves, added) = b.moves(&[("k".to_owned(), &new)], 15, "Next League");
        assert!(moves.is_empty() && added);
        assert_eq!(b.seen["k"].amount, 5.0);
        assert_eq!(b.league, "Next League");
    }

    #[test]
    fn a_fall_counts_too_and_unstarred_baselines_go() {
        let mut b = Baselines {
            league: LEAGUE.into(),
            ..Baselines::default()
        };
        b.seen.insert("a".into(), ex(100.0));
        b.seen.insert("b".into(), ex(100.0));
        let down = row("A", 70.0);
        let (moves, _) = b.moves(&[("a".to_owned(), &down)], 15, LEAGUE);
        assert!((moves[0].pct + 30.0).abs() < 1e-9);
        b.keep_only(&["a".to_owned()]);
        assert_eq!(b.seen.len(), 1);
        assert_eq!(Baselines::from_json(&b.to_json()), b);
        assert_eq!(Baselines::from_json("x"), Baselines::default());
        let one_bad = Baselines::from_json(
            r#"{"seen":{"a":{"amount":1.5,"currency":"exalted"},"b":null,"c":"x","old":2.0}}"#,
        );
        assert_eq!(
            one_bad.seen,
            HashMap::from([("a".to_owned(), ex(1.5))]),
            "only the bad (and the old bare numbers) are gone"
        );
    }

    #[test]
    fn biggest_moves_come_first_and_unpriced_rows_are_left_alone() {
        let mut b = Baselines {
            league: LEAGUE.into(),
            ..Baselines::default()
        };
        for k in ["a", "b", "c"] {
            b.seen.insert(k.into(), ex(100.0));
        }
        let a = row("A", 120.0);
        let c = row("C", 50.0);
        let mut unpriced = row("B", 300.0);
        unpriced.divines = None;
        unpriced.value = None;
        let rows = vec![
            ("a".to_owned(), &a),
            ("b".to_owned(), &unpriced),
            ("c".to_owned(), &c),
        ];
        let (moves, added) = b.moves(&rows, 15, LEAGUE);
        let names: Vec<&str> = moves.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["C", "A"], "-50% before +20%; no rate, no move");
        assert!(!added);

        // A new favourite with no rate gets no baseline until it has one.
        let (_, added) = b.moves(&[("d".to_owned(), &unpriced)], 15, LEAGUE);
        assert!(!added && !b.seen.contains_key("d"));

        // Seen marks only the moves named.
        b.seen(&rows, &["a".to_owned()]);
        assert_eq!(b.seen["a"], ex(120.0));
        assert_eq!(b.seen["c"], ex(100.0), "not named: still moved");
        assert_eq!(b.seen["b"], ex(100.0), "no rate: unchanged");
    }
}
