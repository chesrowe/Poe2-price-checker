//! The death journal: every death of a character, from the game's log, and
//! what the game's own Death Summary said of it, read off a picture.
//!
//! The two halves come apart on purpose. The log tells of every death, with
//! the time and the place, but never what did it. The summary does, but only
//! a player can open it (a button on the death screen), and the app presses
//! nothing in the game. So a death is written down at once from the log, and
//! the summary added when the player opens it and has a picture taken; a
//! death whose summary was never opened still counts.
//!
//! Reading the picture is Windows' (`recap.rs` in the app); what the words
//! found there mean is worked out here ([`read`]), where it can be tested
//! anywhere. Windows reads the summary well but not perfectly (`O COLD`,
//! `846 P HYSICAL`, `DEBI-JFFS`), so words are matched loosely, and the
//! numbers are checked against each other: the five kinds of damage add up
//! to the total the summary gives.

use serde::{Deserialize, Serialize};

use crate::client_log::LogTime;

/// The kinds of damage, in the summary's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Damage {
    Physical,
    Fire,
    Cold,
    Lightning,
    Chaos,
}

impl Damage {
    pub const ALL: [Damage; 5] = [
        Damage::Physical,
        Damage::Fire,
        Damage::Cold,
        Damage::Lightning,
        Damage::Chaos,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Damage::Physical => "Physical",
            Damage::Fire => "Fire",
            Damage::Cold => "Cold",
            Damage::Lightning => "Lightning",
            Damage::Chaos => "Chaos",
        }
    }
}

/// What the game's Death Summary said.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Recap {
    /// All the damage taken, over `seconds`.
    pub total: u32,
    #[serde(default)]
    pub seconds: Option<f32>,
    /// By kind, in [`Damage::ALL`]'s order.
    pub damage: [u32; 5],
    /// How many hits it was.
    #[serde(default)]
    pub hits: Option<u32>,
    /// Whatever words stood under Attackers, as read. The game names none
    /// by itself; what it shows on a hover ends up here.
    #[serde(default)]
    pub attackers: Vec<String>,
    /// The kinds add up to the total: the numbers were read right.
    #[serde(default)]
    pub sure: bool,
}

impl Recap {
    /// The kinds that did any damage, most first.
    pub fn kinds(&self) -> Vec<(Damage, u32)> {
        let mut kinds: Vec<_> = Damage::ALL
            .into_iter()
            .zip(self.damage)
            .filter(|(_, n)| *n > 0)
            .collect();
        kinds.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        kinds
    }

    /// The kind that did the most.
    pub fn worst(&self) -> Option<Damage> {
        self.kinds().first().map(|(kind, _)| *kind)
    }
}

/// One death.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Death {
    /// As the game's log has it (local time).
    pub when: LogTime,
    pub character: String,
    /// The character's level, when the log or GGG has told it.
    #[serde(default)]
    pub level: Option<u32>,
    /// The area's id (`MapOasis`), its name once the log gave it, and level.
    #[serde(default)]
    pub area: String,
    #[serde(default)]
    pub area_name: Option<String>,
    #[serde(default)]
    pub area_level: u32,
    /// An Omen of Amelioration softened it.
    #[serde(default)]
    pub omen: bool,
    /// The experience it took (`road::death_loss`; 0 in the campaign).
    #[serde(default)]
    pub lost: u64,
    #[serde(default)]
    pub recap: Option<Recap>,
    /// The picture's file, in the journal's folder.
    #[serde(default)]
    pub picture: Option<String>,
}

impl Death {
    /// Where, as the journal says it.
    pub fn place(&self) -> &str {
        match &self.area_name {
            Some(name) => name,
            None if self.area.is_empty() => "Somewhere",
            None => &self.area,
        }
    }

    /// Which death this is: a character dies once at a time.
    pub fn key(&self) -> Key {
        (self.when, self.character.clone())
    }
}

pub type Key = (LogTime, String);

/// Deaths kept: some years of them. The oldest go first.
const KEPT: usize = 2000;

/// The summary looks at this many of the latest deaths with a recap: old
/// ones were another build's, or other gear's.
pub const LATEST: usize = 10;

/// Every death known, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Journal {
    #[serde(default)]
    pub deaths: Vec<Death>,
}

/// What a character's latest deaths have in common.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Pattern {
    /// The deaths looked at: the latest [`LATEST`] with a recap.
    pub of: usize,
    /// How many of them each kind did the most damage in, most first.
    pub worst: Vec<(Damage, usize)>,
}

impl Journal {
    /// Adds a death; false for one it has. The log is read again now and
    /// then (after a crash, or from its start for a new version), so the
    /// same death can come twice.
    pub fn add(&mut self, death: Death) -> bool {
        // By time, so one found late (in an older log) goes where it belongs.
        let at = self.deaths.partition_point(|d| d.when <= death.when);
        let same = self.deaths[..at]
            .iter()
            .rev()
            .take_while(|d| d.when == death.when)
            .any(|d| d.character == death.character);
        if same {
            return false;
        }
        self.deaths.insert(at, death);
        let over = self.deaths.len().saturating_sub(KEPT);
        self.deaths.drain(..over);
        true
    }

    /// Puts what was read, and its picture, on a death. No recap: the
    /// picture couldn't be read, and what an earlier one said stays.
    pub fn read(&mut self, key: &Key, recap: Option<Recap>, picture: Option<String>) -> bool {
        let found = self
            .deaths
            .iter_mut()
            .find(|d| d.when == key.0 && d.character == key.1);
        if let Some(death) = found {
            death.recap = recap.or(death.recap.take());
            death.picture = picture;
            return true;
        }
        false
    }

    /// A character's deaths, newest first.
    pub fn of<'a>(&'a self, character: &'a str) -> impl Iterator<Item = &'a Death> {
        self.deaths
            .iter()
            .rev()
            .filter(move |d| d.character == character)
    }

    /// The characters in it, the one who died last first.
    pub fn characters(&self) -> Vec<&str> {
        let mut names: Vec<&str> = Vec::new();
        for d in self.deaths.iter().rev() {
            if !names.contains(&d.character.as_str()) {
                names.push(&d.character);
            }
        }
        names
    }

    /// What the latest deaths with a recap have in common; none without any.
    pub fn pattern(&self, character: &str) -> Option<Pattern> {
        let worst: Vec<Damage> = self
            .of(character)
            .filter_map(|d| d.recap.as_ref()?.worst())
            .take(LATEST)
            .collect();
        let mut counts: Vec<_> = Damage::ALL
            .into_iter()
            .map(|kind| (kind, worst.iter().filter(|w| **w == kind).count()))
            .filter(|(_, n)| *n > 0)
            .collect();
        counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        (!worst.is_empty()).then_some(Pattern {
            of: worst.len(),
            worst: counts,
        })
    }
}

/// A box in a picture, in its pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A line of text found in a picture.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Text {
    pub text: String,
    /// Where it starts, and its letters' height.
    pub area: Area,
}

/// What [`read`] made of a picture's text.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    pub recap: Recap,
    /// The summary's whole panel, to cut the picture to. It may reach past
    /// the picture's edges.
    pub panel: Option<Area>,
    /// The "Hits Taken:" words, and the place under them the number is in:
    /// Windows passes over a digit standing alone, so the app shows it the
    /// two side by side.
    pub hits: Option<[Area; 2]>,
}

/// The letters of a text, as capitals: what is left to compare once the
/// marks and stray digits of a misread are gone.
fn letters(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// How many letters to change, add or drop to get from `a` to `b`.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let changed = corner + usize::from(ca != *cb);
            corner = row[j + 1];
            row[j + 1] = changed.min(corner + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// Whether `text` is `word` (capitals, no spaces), give or take a misread
/// letter in every three or so.
fn is(text: &str, word: &str) -> bool {
    distance(&letters(text), word) <= word.len() / 3
}

/// A number as read: digits, with the letters Windows takes them for, and
/// thousands marks dropped. None when anything else is in it.
fn number(text: &str) -> Option<u32> {
    let mut digits = String::new();
    for c in text.chars() {
        match c {
            '0'..='9' => digits.push(c),
            'O' | 'o' | 'Q' | 'D' => digits.push('0'),
            'l' | 'I' | '|' => digits.push('1'),
            'S' | 's' => digits.push('5'),
            'B' => digits.push('8'),
            ',' | '.' | '\'' | ':' => {}
            _ => return None,
        }
    }
    digits.parse().ok()
}

/// `TAKEN 7301 DAMAGE IN 8.6 SECONDS`.
fn headline(text: &str) -> Option<(u32, Option<f32>)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let damage = words.iter().position(|w| is(w, "DAMAGE"))?;
    let taken = words[..damage].iter().rposition(|w| is(w, "TAKEN"))?;
    // Joined: a number can be read in two pieces (`7 301`).
    let total = number(&words[taken + 1..damage].concat())?;
    let seconds = words[damage + 1..]
        .iter()
        .find(|w| w.starts_with(|c: char| c.is_ascii_digit()))
        .and_then(|w| w.replace(',', ".").parse().ok());
    Some((total, seconds))
}

/// `3381 FIRE`: the number, and the kind if its word can be made out.
/// Marks before the number are the kind's picture, read as text.
fn damage_line(text: &str) -> Option<(u32, Option<Damage>)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let (at, amount) = words
        .iter()
        .enumerate()
        .find_map(|(i, w)| Some((i, number(w)?)))?;
    let name = letters(&words[at + 1..].concat());
    let kind = Damage::ALL
        .into_iter()
        .find(|k| is(&name, &letters(k.name())));
    Some((amount, kind))
}

/// Reads a Death Summary out of a picture's text; none when the picture
/// shows no summary.
///
/// The headline is what makes it one: nothing else in the game reads like
/// it, while words such as Fire or Buffs stand in many places.
pub fn read(lines: &[Text]) -> Option<Found> {
    let (head, (total, seconds)) = lines
        .iter()
        .find_map(|l| Some((l.area, headline(&l.text)?)))?;
    let heading = |word: &str| {
        lines
            .iter()
            .filter(|l| l.area.y > head.y)
            .find(|l| is(&l.text, word))
            .map(|l| l.area)
    };
    let taken = heading("DAMAGETAKEN");
    let attackers = heading("ATTACKERS");

    // The kinds stand in the left column, under its heading. Without the
    // headings, everything under the headline is looked at, by name only.
    let left = taken.map_or(f32::MIN, |t| t.x);
    let right = attackers.map_or(f32::MAX, |a| a.x);
    let rows: Vec<(f32, u32, Option<Damage>)> = lines
        .iter()
        .filter(|l| l.area.y > head.y && l.area.x >= left - head.h && l.area.x < right)
        .filter_map(|l| damage_line(&l.text).map(|(n, kind)| (l.area.y, n, kind)))
        .collect();
    let mut damage = [None; 5];
    for (_, amount, kind) in &rows {
        if let Some(kind) = kind {
            damage[*kind as usize].get_or_insert(*amount);
        }
    }
    by_place(&rows, &mut damage);
    let sum: u32 = damage.iter().flatten().sum();
    let missing = damage.iter().filter(|d| d.is_none()).count();
    // One row not read is what the others leave of the total.
    if let (1, Some(rest)) = (missing, total.checked_sub(sum)) {
        for d in &mut damage {
            d.get_or_insert(rest);
        }
    }
    // Each number is rounded by itself, so the sum may be off by a few.
    let sure = missing == 0 && sum.abs_diff(total) <= 3;

    let hits_words = lines
        .iter()
        .find(|l| l.area.x > right && is(&l.text, "HITSTAKEN"))
        .map(|l| l.area);
    let debuffs = heading("DEBUFFS").map_or(f32::MAX, |d| d.y);
    let named: Vec<String> = attackers
        .map(|a| {
            lines
                .iter()
                .filter(|l| l.area.x > right && l.area.y > a.y + a.h && l.area.y < debuffs)
                .filter(|l| !is(&l.text, "HITSTAKEN") && letters(&l.text).len() >= 3)
                .map(|l| l.text.trim().to_owned())
                .collect()
        })
        .unwrap_or_default();

    // The panel's edges, by the distance between its two columns: measured
    // on a real one (the test's), and the same at every size of the game.
    let panel = taken.zip(attackers).map(|(t, a)| {
        let unit = a.x - t.x;
        Area {
            x: t.x - 0.08 * unit,
            y: t.y - 0.30 * unit,
            w: 2.10 * unit,
            h: 1.34 * unit,
        }
    });
    Some(Found {
        recap: Recap {
            total,
            seconds,
            damage: damage.map(Option::unwrap_or_default),
            hits: None,
            attackers: named,
            sure,
        },
        panel,
        hits: hits_words.map(|w| {
            [
                Area {
                    x: w.x - 0.3 * w.h,
                    y: w.y - 0.4 * w.h,
                    // Seven times as wide as tall, the colon included.
                    w: 7.6 * w.h,
                    h: 1.8 * w.h,
                },
                Area {
                    x: w.x - 0.3 * w.h,
                    y: w.y + 1.55 * w.h,
                    w: 4.0 * w.h,
                    h: 1.8 * w.h,
                },
            ]
        }),
    })
}

/// Gives rows whose word wasn't made out the kind their place in the
/// column says: the five are always there, evenly spaced, in one order.
fn by_place(rows: &[(f32, u32, Option<Damage>)], damage: &mut [Option<u32>; 5]) {
    let known: Vec<(f32, f32)> = rows
        .iter()
        .filter_map(|(y, _, kind)| Some((*y, (*kind)? as u8 as f32)))
        .collect();
    let (Some((y0, i0)), Some((y1, i1))) = (known.first(), known.last()) else {
        return;
    };
    if i0 == i1 {
        return;
    }
    let step = (y1 - y0) / (i1 - i0);
    for (y, amount, _) in rows.iter().filter(|(_, _, kind)| kind.is_none()) {
        let at = i0 + (y - y0) / step;
        // Well between two rows it is something else.
        if (at - at.round()).abs() < 0.2 && (0.0..=4.0).contains(&at.round()) {
            damage[at.round() as usize].get_or_insert(*amount);
        }
    }
}

/// The number in `HITS TAKEN: 5`.
pub fn hits(text: &str) -> Option<u32> {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    let last = words.pop()?;
    // The words must be there: a stray mark alone is no number.
    is(&words.concat(), "HITSTAKEN").then(|| number(last))?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Windows read in Ches's death summary (2026-12-24), by the size
    /// the picture was given to it. `[x,y,height] text`.
    fn lines(text: &str) -> Vec<Text> {
        text.lines()
            .map(|l| {
                let (at, text) = l.trim()[1..].split_once("] ").unwrap();
                let n: Vec<f32> = at.split(',').map(|n| n.parse().unwrap()).collect();
                Text {
                    text: text.into(),
                    area: Area {
                        x: n[0],
                        y: n[1],
                        w: 0.0,
                        h: n[2],
                    },
                }
            })
            .collect()
    }

    const AT_4K: &str = "[52,236,25] DAMAGE TAKEN
        [165,311,25] 846 P HYSICAL
        [165,433,25] 3381 FIRE
        [165,557,20] O COLD
        [165,679,22] 3074 LIGHTNING
        [165,800,20] O CHAOS
        [508,87,35] DEATH SUMMARY
        [415,161,24] TAKEN 7301 DAMAGE IN 8.6 SECONDS
        [711,236,25] ATTACKERS
        [952,300,23] HITS TAKEN:
        [714,533,25] DEBI-JFFS
        [729,648,19] -30%
        [714,719,25] BUFFS
        [840,648,18] 11%
        [843,835,18] 682";

    /// At 1080p, not enlarged: a picture before the first number, letters
    /// taken for others.
    const AT_1080P: &str = "[254,43,18] DEATH SUMMARY
        [207,81,12] TAKEN 7301 DAMAGE IN 8.6 SECONDS
        [26,118,13] DAMAGE TAKEN
        [43,157,10] •m • 846 PHYSICAL
        [83,216,13] 3381 FIRE
        [82,278,11] O COLD
        [83,339,12] 3074 LICHTNINC
        [82,400,10] O CHAOS
        [355,118,13] ArrACKERS
        [357,266,13] DEBUFFS
        [357,359,13] BUFFS
        [476,150,12] HITS TAKEN:";

    /// Smaller still: a row lost, a word gone, and one unreadable.
    const TINY: &str = "[17,78,8] DAMAGE TAKEN
        [54,102,9] 846 PHYSICAL
        [54,183,8] O Coto
        [55,224,8] 3074
        [54,264,7] O CHAOS
        [168,28,12] DEATH SUMMARY
        [136,53,8] TAKEN 7301 DAMAGE IN 86 SECONDS
        [234,78,8] ATTACKERS
        [314,99,7] H VIS TAKEN;";

    #[test]
    fn a_real_summary_is_read_at_every_size() {
        for (text, sure) in [(AT_4K, true), (AT_1080P, true), (TINY, false)] {
            let found = read(&lines(text)).unwrap();
            let r = &found.recap;
            assert_eq!(r.total, 7301);
            assert_eq!(r.damage, [846, 3381, 0, 3074, 0], "{text}");
            assert_eq!(r.sure, sure, "a number worked out isn't one read");
            assert_eq!(r.attackers, Vec::<String>::new());
            assert!(found.hits.is_some());
        }
        let r = read(&lines(AT_4K)).unwrap().recap;
        assert_eq!(r.seconds, Some(8.6));
        assert_eq!(
            r.kinds(),
            [
                (Damage::Fire, 3381),
                (Damage::Lightning, 3074),
                (Damage::Physical, 846)
            ]
        );
    }

    #[test]
    fn the_panels_edges_are_the_real_ones() {
        // The picture's own: the panel fills it from 0 to 1385, 40 to 920.
        let p = read(&lines(AT_4K)).unwrap().panel.unwrap();
        assert!(p.x.abs() < 10.0 && (p.y - 40.0).abs() < 10.0, "{p:?}");
        assert!((p.x + p.w - 1385.0).abs() < 10.0, "{p:?}");
        assert!((p.y + p.h - 920.0).abs() < 10.0, "{p:?}");
    }

    #[test]
    fn a_wrong_number_shows_in_the_sum() {
        let text = AT_4K.replace("3381", "3881");
        assert!(!read(&lines(&text)).unwrap().recap.sure);
    }

    #[test]
    fn words_under_attackers_are_kept() {
        let text = format!("{AT_4K}\n[952,360,23] Bloated Miller");
        assert_eq!(
            read(&lines(&text)).unwrap().recap.attackers,
            ["Bloated Miller"]
        );
    }

    #[test]
    fn no_summary_no_reading() {
        assert_eq!(read(&[]), None);
        // The death screen with the summary closed, and an item's tooltip.
        let other = "[10,10,20] RESURRECT IN HIDEOUT
            [10,50,20] 30 FIRE DAMAGE TAKEN
            [10,90,20] ADDS 5 TO 10 PHYSICAL DAMAGE";
        assert_eq!(read(&lines(other)), None);
    }

    #[test]
    fn hits_are_read_beside_their_words() {
        assert_eq!(hits("HITS TAKEN: 5"), Some(5));
        assert_eq!(hits("H VIS TAKEN; 12"), Some(12));
        assert_eq!(hits("HITS TAKEN:"), None);
        assert_eq!(hits("5"), None);
    }

    fn death(second: u8, character: &str, damage: [u32; 5]) -> Death {
        Death {
            when: LogTime {
                year: 2026,
                month: 12,
                day: 26,
                hour: 10,
                minute: 0,
                second,
            },
            character: character.into(),
            level: Some(92),
            area: "MapOasis".into(),
            area_name: None,
            area_level: 79,
            omen: false,
            lost: 0,
            recap: (damage != [0; 5]).then(|| Recap {
                damage,
                ..Recap::default()
            }),
            picture: None,
        }
    }

    #[test]
    fn a_death_is_kept_once_in_its_place() {
        let mut j = Journal::default();
        assert!(j.add(death(5, "Hero", [0; 5])));
        assert!(j.add(death(3, "Hero", [0; 5])));
        assert!(j.add(death(5, "Alt", [0; 5])));
        assert!(!j.add(death(5, "Hero", [0; 5])), "read again");
        assert!(j.deaths.is_sorted_by_key(|d| d.when));
        assert_eq!(j.of("Hero").count(), 2);
        assert_eq!(j.characters(), ["Alt", "Hero"]);
        // What was read stays when the log is read again.
        let recap = Recap {
            total: 9,
            ..Recap::default()
        };
        assert!(j.read(&death(5, "Hero", [0; 5]).key(), Some(recap), None));
        assert!(!j.add(death(5, "Hero", [0; 5])));
        assert_eq!(
            j.of("Hero").next().unwrap().recap.as_ref().unwrap().total,
            9
        );
    }

    #[test]
    fn the_pattern_counts_what_did_the_most() {
        let mut j = Journal::default();
        assert_eq!(j.pattern("Hero"), None);
        j.add(death(1, "Hero", [0, 9, 0, 1, 0]));
        j.add(death(2, "Hero", [5, 0, 0, 1, 0]));
        j.add(death(3, "Hero", [0, 9, 0, 1, 0]));
        j.add(death(4, "Hero", [0; 5]));
        let p = j.pattern("Hero").unwrap();
        assert_eq!(p.of, 3, "the one without a recap says nothing");
        assert_eq!(p.worst, [(Damage::Fire, 2), (Damage::Physical, 1)]);
    }
}
