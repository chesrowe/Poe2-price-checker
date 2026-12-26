//! A command's answer cut down to what's worth sending.
//!
//! Whatever a tool answers is read again with every later question of the
//! chat, and the player pays for it each time. The commands print for
//! programs: indented, a dozen decimals, every empty field, sometimes a
//! hundred rows. So numbers are rounded, empty fields dropped, and lists cut
//! to their first rows (they come best first) until it fits, each cut said,
//! so that Claude knows there was more.

use serde_json::{Map, Value};

/// The most characters of one answer: about 6,000 tokens.
pub const MOST: usize = 24_000;

/// What a list is cut to, tried in turn until the whole fits.
const ROWS: [usize; 6] = [60, 30, 20, 12, 6, 3];

/// The output of a command, smaller. Not JSON: the text itself, cut.
pub fn compact(output: &str) -> String {
    let output = output.trim();
    let Ok(value) = serde_json::from_str::<Value>(output) else {
        return cut(output);
    };
    let whole = tidy(value, usize::MAX).to_string();
    if whole.len() <= MOST {
        return whole;
    }
    let value: Value = serde_json::from_str(&whole).unwrap_or_default();
    let mut last = whole;
    for rows in ROWS {
        last = tidy(value.clone(), rows).to_string();
        if last.len() <= MOST {
            return last;
        }
    }
    cut(&last)
}

fn cut(text: &str) -> String {
    if text.len() <= MOST {
        return text.to_owned();
    }
    let end = (0..=MOST)
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(0);
    format!("{} [cut here: the answer was longer]", &text[..end])
}

fn tidy(value: Value, rows: usize) -> Value {
    match value {
        Value::Number(n) if n.is_f64() => round(n.as_f64().unwrap_or_default()),
        Value::Array(mut list) => {
            let more = list.len().saturating_sub(rows);
            list.truncate(rows);
            let mut list: Vec<Value> = list.into_iter().map(|v| tidy(v, rows)).collect();
            if more > 0 {
                list.push(Value::String(format!("[{more} more left out]")));
            }
            Value::Array(list)
        }
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| (k, tidy(v, rows)))
                .filter(|(_, v)| !empty(v))
                .collect::<Map<_, _>>(),
        ),
        other => other,
    }
}

fn empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

/// Two decimals; four figures for what's below 1, where two decimals could
/// lose the whole of it (an attack every 0.035 seconds).
fn round(n: f64) -> Value {
    let places = if n.abs() >= 1.0 { 100.0 } else { 10_000.0 };
    let r = (n * places).round() / places;
    if r.fract() == 0.0 && r.abs() < 1e15 {
        return Value::from(r as i64);
    }
    Value::from(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_rounded_and_empty_fields_dropped() {
        let got = compact(
            r#"{ "ehp": 1143.2899740527, "rate": 0.03512345, "life": 1248.0,
                 "note": null, "list": [], "off": false, "zero": 0 }"#,
        );
        let got: Value = serde_json::from_str(&got).unwrap();
        assert_eq!(
            got,
            serde_json::json!({ "ehp": 1143.29, "rate": 0.0351, "life": 1248, "off": false, "zero": 0 })
        );
    }

    #[test]
    fn a_long_list_is_cut_to_what_fits_and_says_so() {
        let rows: Vec<Value> = (0..500)
            .map(|i| serde_json::json!({ "row": i, "text": "x".repeat(400) }))
            .collect();
        let got = compact(&serde_json::json!({ "rows": rows }).to_string());
        assert!(got.len() <= MOST, "{}", got.len());
        let got: Value = serde_json::from_str(&got).expect("still JSON");
        let rows = got["rows"].as_array().unwrap();
        assert_eq!(rows[0]["row"], 0);
        assert_eq!(
            rows.last().unwrap(),
            &format!("[{} more left out]", 500 - (rows.len() - 1))
        );
    }

    #[test]
    fn text_is_cut_between_letters() {
        assert_eq!(compact(" two deaths \n"), "two deaths");
        let got = compact(&"é".repeat(MOST));
        assert!(got.contains("[cut here"));
    }
}
