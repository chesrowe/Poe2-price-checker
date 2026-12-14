//! Price-move alerts on Market at a glance's favourites: the price each
//! favourite had when it was last looked at (its baseline, kept between
//! runs as `alerts.json`), and the ones that have moved by at least the
//! configured share since. A move stays until it is marked seen, which
//! makes today's price the new baseline.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::market::Row;

/// Each favourite's price (in divine orbs) when last looked at.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Baselines {
    pub seen: HashMap<String, f64>,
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
    pub now: crate::price::Money,
}

impl Move {
    /// "Omen of Light +18% (now 151 ex)".
    pub fn text(&self) -> String {
        format!("{} {:+.0}% (now {})", self.name, self.pct, self.now)
    }
}

impl Baselines {
    /// Reads saved baselines one by one: one that isn't a usable price is
    /// left out alone. A file that isn't JSON at all is none.
    pub fn from_json(json: &str) -> Self {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
            return Self::default();
        };
        let seen = match value.get("seen") {
            Some(serde_json::Value::Object(map)) => map
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_f64().filter(|p| p.is_finite())?)))
                .collect(),
            _ => HashMap::new(),
        };
        Self { seen }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("baselines always serialize")
    }

    /// The moves among `rows` (favourite key, row) of at least `pct`
    /// percent either way. A favourite seen for the first time takes its
    /// price as its baseline (and so hasn't moved). Says whether a
    /// baseline was added, for saving.
    pub fn moves(&mut self, rows: &[(String, &Row)], pct: u32) -> (Vec<Move>, bool) {
        let mut added = false;
        let mut found = Vec::new();
        for (key, row) in rows {
            let Some(now) = row.divines.filter(|v| *v > 0.0 && v.is_finite()) else {
                continue;
            };
            let Some(&then) = self.seen.get(key) else {
                self.seen.insert(key.clone(), now);
                added = true;
                continue;
            };
            if then <= 0.0 || pct == 0 {
                continue;
            }
            let change = (now / then - 1.0) * 100.0;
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
                && let Some(now) = row.divines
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
    use crate::price::Money;

    fn row(name: &str, divines: f64) -> Row {
        Row {
            id: name.to_lowercase(),
            name: name.to_owned(),
            price: Money {
                amount: divines * 100.0,
                currency: "exalted".to_owned(),
            },
            divines: Some(divines),
            change: None,
            sparkline: None,
            volume: None,
            thin: false,
        }
    }

    #[test]
    fn a_first_sighting_is_a_baseline_and_a_big_move_is_an_alert() {
        let mut b = Baselines::default();
        let light = row("Light", 1.0);
        let rows = vec![("Ritual:light".to_owned(), &light)];
        let (moves, added) = b.moves(&rows, 15);
        assert!(moves.is_empty() && added);

        let up = row("Light", 1.2);
        let rows = vec![("Ritual:light".to_owned(), &up)];
        let (moves, added) = b.moves(&rows, 15);
        assert!(!added);
        assert_eq!(moves.len(), 1);
        assert!((moves[0].pct - 20.0).abs() < 1e-9);
        assert_eq!(moves[0].text(), "Light +20% (now 120 ex)");

        // Under the threshold: no alert.
        let (moves, _) = b.moves(&rows, 25);
        assert!(moves.is_empty());
        // 0 is off.
        let (moves, _) = b.moves(&rows, 0);
        assert!(moves.is_empty());

        // Seen: the new price is the baseline.
        b.seen(&rows, &["Ritual:light".to_owned()]);
        let (moves, _) = b.moves(&rows, 15);
        assert!(moves.is_empty());
    }

    #[test]
    fn a_fall_counts_too_and_unstarred_baselines_go() {
        let mut b = Baselines::default();
        b.seen.insert("a".into(), 1.0);
        b.seen.insert("b".into(), 1.0);
        let down = row("A", 0.7);
        let (moves, _) = b.moves(&[("a".to_owned(), &down)], 15);
        assert!((moves[0].pct + 30.0).abs() < 1e-9);
        b.keep_only(&["a".to_owned()]);
        assert_eq!(b.seen.len(), 1);
        assert_eq!(Baselines::from_json(&b.to_json()), b);
        assert_eq!(Baselines::from_json("x"), Baselines::default());
        let one_bad = Baselines::from_json(r#"{"seen":{"a":1.5,"b":null,"c":"x"}}"#);
        assert_eq!(
            one_bad.seen,
            HashMap::from([("a".to_owned(), 1.5)]),
            "only the bad ones are gone"
        );
    }

    #[test]
    fn biggest_moves_come_first_and_unpriced_rows_are_left_alone() {
        let mut b = Baselines::default();
        for k in ["a", "b", "c"] {
            b.seen.insert(k.into(), 1.0);
        }
        let a = row("A", 1.2);
        let c = row("C", 0.5);
        let mut unpriced = row("B", 3.0);
        unpriced.divines = None;
        let rows = vec![
            ("a".to_owned(), &a),
            ("b".to_owned(), &unpriced),
            ("c".to_owned(), &c),
        ];
        let (moves, added) = b.moves(&rows, 15);
        let names: Vec<&str> = moves.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["C", "A"], "-50% before +20%; no rate, no move");
        assert!(!added);

        // A new favourite with no rate gets no baseline until it has one.
        let (_, added) = b.moves(&[("d".to_owned(), &unpriced)], 15);
        assert!(!added && !b.seen.contains_key("d"));

        // Seen marks only the moves named.
        b.seen(&rows, &["a".to_owned()]);
        assert_eq!(b.seen["a"], 1.2);
        assert_eq!(b.seen["c"], 1.0, "not named: still moved");
        assert_eq!(b.seen["b"], 1.0, "no rate: unchanged");
    }
}
