//! Finding numbers in mod lines, the way EE2 does (`stat-translations.ts`):
//! a number is an optional sign, digits and an optional decimal part, not
//! following a digit, `.` or `)`; the advanced copy may follow it with its
//! range, `5(1-5)`. The sign belongs to the number (`+57` is 57, and the stat
//! template reads `# to Accuracy Rating`). Parsing and stat matching both read
//! numbers through here, so they always agree.

use crate::item::Roll;

/// A number found in a line: where it is (byte offsets) and its value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Number {
    pub start: usize,
    pub end: usize,
    pub value: f64,
}

/// Every number in `text`, in order.
pub fn numbers(text: &str) -> Vec<Number> {
    let b = text.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if starts_number(b, i)
            && let Some((end, value)) = read_number(b, i)
        {
            found.push(Number {
                start: i,
                end,
                value,
            });
            i = end;
        } else {
            i += 1;
        }
    }
    found
}

/// Takes the advanced copy's ranges out of a mod line: `Adds 5(1-5) to
/// 82(62-89) Lightning Damage` becomes `Adds 5 to 82 Lightning Damage`, with
/// one [`Roll`] for each number in it.
pub fn take_rolls(line: &str) -> (String, Vec<Roll>) {
    // Ranges GGG describes in words, or leaves empty, carry no numbers.
    let line = line.replace("(...)", "").replace("()", "");
    let b = line.as_bytes();
    let mut text = String::with_capacity(line.len());
    let mut rolls = Vec::new();
    let mut copied = 0;
    let mut i = 0;
    while i < b.len() {
        let Some((end, value)) = starts_number(b, i).then(|| read_number(b, i)).flatten() else {
            i += 1;
            continue;
        };
        text.push_str(&line[copied..end]);
        let (after, min, max) = match read_range(b, end) {
            Some((after, lo, hi)) => (after, Some(lo.min(hi)), Some(lo.max(hi))),
            None => (end, None, None),
        };
        rolls.push(Roll { value, min, max });
        copied = after;
        i = after;
    }
    text.push_str(&line[copied..]);
    (text, rolls)
}

fn starts_number(b: &[u8], i: usize) -> bool {
    let after_ok = i == 0 || !matches!(b[i - 1], b'0'..=b'9' | b'.' | b')');
    let here = match b[i] {
        b'0'..=b'9' => true,
        b'+' | b'-' => b.get(i + 1).is_some_and(u8::is_ascii_digit),
        _ => false,
    };
    after_ok && here
}

/// Reads `[+-]digits[.digits]` at `i`: where it ends and its value.
fn read_number(b: &[u8], i: usize) -> Option<(usize, f64)> {
    let mut j = i;
    if matches!(b.get(j), Some(b'+' | b'-')) {
        j += 1;
    }
    let digits = j;
    while b.get(j).is_some_and(u8::is_ascii_digit) {
        j += 1;
    }
    if j == digits {
        return None;
    }
    // Thousands separators, as the game writes numbers from 1,000 up: a
    // comma and exactly three digits, then no more.
    let group = |at: usize| {
        b.get(at) == Some(&b',')
            && b.get(at + 1..at + 4)
                .is_some_and(|d| d.iter().all(u8::is_ascii_digit))
            && !b.get(at + 4).is_some_and(u8::is_ascii_digit)
    };
    if j - digits <= 3 {
        while group(j) {
            j += 4;
        }
    }
    if b.get(j) == Some(&b'.') && b.get(j + 1).is_some_and(u8::is_ascii_digit) {
        j += 1;
        while b.get(j).is_some_and(u8::is_ascii_digit) {
            j += 1;
        }
    }
    // All ASCII, so always UTF-8.
    let value = std::str::from_utf8(&b[i..j])
        .ok()?
        .replace(',', "")
        .parse()
        .ok()?;
    Some((j, value))
}

/// Reads `(a-b)` or `(a)` at `i`: where it ends and its bounds as written.
fn read_range(b: &[u8], i: usize) -> Option<(usize, f64, f64)> {
    if b.get(i) != Some(&b'(') {
        return None;
    }
    let (j, lo) = read_number(b, i + 1)?;
    match b.get(j)? {
        b')' => Some((j + 1, lo, lo)),
        b'-' => {
            let (k, hi) = read_number(b, j + 1)?;
            (b.get(k) == Some(&b')')).then_some((k + 1, lo, hi))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roll(value: f64, range: Option<(f64, f64)>) -> Roll {
        Roll {
            value,
            min: range.map(|r| r.0),
            max: range.map(|r| r.1),
        }
    }

    #[test]
    fn ranges_are_taken_out_and_kept() {
        let (text, rolls) = take_rolls("Adds 5(1-5) to 82(62-89) Lightning Damage");
        assert_eq!(text, "Adds 5 to 82 Lightning Damage");
        assert_eq!(
            rolls,
            [roll(5.0, Some((1.0, 5.0))), roll(82.0, Some((62.0, 89.0)))]
        );
    }

    #[test]
    fn signs_decimals_negatives_and_reversed_ranges() {
        assert_eq!(
            take_rolls("+57(41-60) to Accuracy Rating"),
            (
                "+57 to Accuracy Rating".into(),
                vec![roll(57.0, Some((41.0, 60.0)))]
            )
        );
        assert_eq!(
            take_rolls("+3.45(3.11-3.8)% to Critical Hit Chance"),
            (
                "+3.45% to Critical Hit Chance".into(),
                vec![roll(3.45, Some((3.11, 3.8)))]
            )
        );
        assert_eq!(
            take_rolls("-10(-15--5)% to all Resistances").1,
            [roll(-10.0, Some((-15.0, -5.0)))]
        );
        assert_eq!(
            take_rolls("33(35-30)% reduced Flask Charges").1,
            [roll(33.0, Some((30.0, 35.0)))]
        );
        assert_eq!(
            take_rolls("17(17) uses remaining").1,
            [roll(17.0, Some((17.0, 17.0)))]
        );
    }

    #[test]
    fn numbers_without_ranges_and_lines_without_numbers() {
        assert_eq!(
            take_rolls("+3 to Level of all Spell Skills"),
            (
                "+3 to Level of all Spell Skills".into(),
                vec![roll(3.0, None)]
            )
        );
        assert_eq!(
            take_rolls("Monsters are Armoured"),
            ("Monsters are Armoured".into(), vec![])
        );
        assert_eq!(
            take_rolls("Passives in Radius of Wicked Ward() can be Allocated").0,
            "Passives in Radius of Wicked Ward can be Allocated"
        );
    }

    #[test]
    fn thousands_separators_are_part_of_the_number() {
        assert_eq!(
            take_rolls("+1,500(1,200-1,600) to maximum Life"),
            (
                "+1,500 to maximum Life".into(),
                vec![roll(1500.0, Some((1200.0, 1600.0)))]
            )
        );
        assert_eq!(
            take_rolls("Adds 1(1-2) to 1,200(1,100-1,300) Lightning Damage").1,
            [
                roll(1.0, Some((1.0, 2.0))),
                roll(1200.0, Some((1100.0, 1300.0)))
            ]
        );
        let found: Vec<f64> = numbers("1,234,567 and 5,10 and 12,3456")
            .iter()
            .map(|n| n.value)
            .collect();
        // Only a comma and exactly three digits is a separator.
        assert_eq!(found, [1_234_567.0, 5.0, 10.0, 12.0, 3456.0]);
    }

    #[test]
    fn a_hyphen_after_a_digit_is_not_a_sign() {
        let found: Vec<f64> = numbers("Deals 10-20 Damage")
            .iter()
            .map(|n| n.value)
            .collect();
        assert_eq!(found, [10.0, 20.0]);
    }

    #[test]
    fn a_broken_range_is_left_as_text() {
        assert_eq!(
            take_rolls("5(1- Damage"),
            ("5(1- Damage".into(), vec![roll(5.0, None), roll(1.0, None)])
        );
    }

    #[test]
    fn number_offsets_point_at_the_number() {
        let text = "Gain +30 Mana";
        let n = numbers(text);
        assert_eq!(&text[n[0].start..n[0].end], "+30");
    }

    #[test]
    fn non_ascii_text_is_kept_whole() {
        assert_eq!(take_rolls("Ünïcode — 5(1-5) ✓").0, "Ünïcode — 5 ✓");
    }
}
