//! The map tracker: every endgame map a character ran, how long it took,
//! the deaths in it and about how much experience it gave, by map and by the
//! waystone's mods, so the player sees which ones suit the build.
//!
//! What the pieces come from, and what they are worth:
//!
//! - **The runs, their time and deaths** come from the game's log, by way of
//!   the Road to 100 ([`crate::road::Road::take_runs`]): the log is read once
//!   for all of the Endgame tracker's tabs. The log goes back further than
//!   the app, so the list is there from the first start.
//! - **The experience** is GGG's number, which moves only now and then. What
//!   it moved by is shared over the maps played since ([`Run::gained`]), and
//!   left out when that was too many maps to say anything of one.
//! - **The waystone's mods** are nowhere in the log. The only sight of them
//!   is the player's own price check, so the last waystone checked in the
//!   hideout goes with the next map entered ([`Journal::told`]).
//!
//! The log has no line for a completed map either (see
//! [`crate::boss_times`]), so a run is a map *entered*. One left at once is
//! told apart by its length ([`Run::counts`]).

use serde::{Deserialize, Serialize};

use crate::boss_times::Kind;
use crate::client_log::LogTime;
use crate::item::ParsedItem;
use crate::waystone::{Check, template};

/// A run shorter than this (seconds) with no death was a look inside, a
/// wrong map or a trade in it: in an average it would only make the map look
/// fast.
const LEAST: i64 = 60;

/// Runs kept: a few leagues of heavy play. The oldest go first.
const KEPT: usize = 5000;

/// Measured play (seconds) under which a group has no experience an hour:
/// GGG's number comes in steps, and over one short map it says nothing.
const MEASURED_LEAST: i64 = 10 * 60;

/// Runs from which a group's averages mean something; fewer are shown
/// greyed out rather than hidden, so a map just run is found.
pub const ENOUGH: usize = 3;

/// A Tier 1 waystone's map is level 65, a Tier 15's level 79.
const TIER_LEVELS: u32 = 64;
/// What can raise a map's level above its tier's own, with one to spare.
const LEVELS_ADDED: u32 = 3;

/// The waystone a map was opened with, as its price check read it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Waystone {
    #[serde(default)]
    pub tier: Option<u32>,
    /// Each mod's lines, joined with " / ", as the waystone check has them.
    #[serde(default)]
    pub mods: Vec<String>,
}

impl Waystone {
    pub fn new(item: &ParsedItem, check: &Check) -> Waystone {
        Waystone {
            tier: item.properties.waystone_tier,
            mods: check.rows.iter().map(|r| r.text.clone()).collect(),
        }
    }

    /// Whether this one can have opened `run`: a pinnacle arena, an
    /// expedition or a map of another level was opened with something else.
    fn opens(&self, run: &Run) -> bool {
        run.area.starts_with("Map")
            && Kind::of(&run.area) == Kind::Map
            && self.tier.is_none_or(|tier| {
                let level = TIER_LEVELS + tier;
                (level..=level + LEVELS_ADDED).contains(&run.area_level)
            })
    }
}

/// One map, from the first time it was entered. Going back in through a
/// portal is still the same run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    /// When it was first entered (the log's local time).
    pub when: LogTime,
    /// The area's id, and the seed that tells this one from the next.
    pub area: String,
    #[serde(default)]
    pub seed: Option<u64>,
    /// Its name, once the log gave it.
    #[serde(default)]
    pub area_name: Option<String>,
    #[serde(default)]
    pub area_level: u32,
    /// Who ran it; empty until the log has named the character.
    #[serde(default)]
    pub character: String,
    /// Seconds spent in it, time away aside.
    #[serde(default)]
    pub secs: i64,
    #[serde(default)]
    pub deaths: u32,
    /// Its share of the experience gained while GGG's number could tell, and
    /// the seconds of it that covers. What deaths took is added back: a
    /// death is counted as a death, not as a slow map.
    #[serde(default)]
    pub gained: f64,
    #[serde(default)]
    pub measured: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waystone: Option<Waystone>,
    /// The player's own word that it shouldn't count (they stood in it
    /// talking for an hour).
    #[serde(default)]
    pub skipped: bool,
}

/// Which run it is. Not by the character, who may be named later.
pub type Key = (LogTime, String, Option<u64>);

impl Run {
    pub fn key(&self) -> Key {
        (self.when, self.area.clone(), self.seed)
    }

    fn is(&self, key: &Key) -> bool {
        (self.when, self.area.as_str(), self.seed) == (key.0, key.1.as_str(), key.2)
    }

    /// Where, as the list says it.
    pub fn place(&self) -> &str {
        self.area_name.as_deref().unwrap_or(&self.area)
    }

    /// Whether it goes into the averages. A pinnacle boss's arena doesn't:
    /// it is one fight, not a map, and has the boss times.
    pub fn counts(&self) -> bool {
        !self.skipped
            && (self.secs >= LEAST || self.deaths > 0)
            && Kind::of(&self.area) == Kind::Map
    }

    /// Experience an hour, when enough of it was measured.
    pub fn per_hour(&self) -> Option<f64> {
        per_hour(self.gained, self.measured)
    }
}

fn per_hour(gained: f64, measured: i64) -> Option<f64> {
    (measured >= MEASURED_LEAST).then_some(gained / measured as f64 * 3600.0)
}

/// Runs with something in common (the map, or a waystone mod), added up.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Group {
    pub name: String,
    pub runs: usize,
    /// The average run, in seconds.
    pub secs: f64,
    /// Deaths a run.
    pub deaths: f64,
    pub per_hour: Option<f64>,
}

impl Group {
    fn of<'a>(name: String, runs: impl IntoIterator<Item = &'a Run>) -> Group {
        let (mut n, mut secs, mut deaths) = (0usize, 0i64, 0u32);
        let (mut gained, mut measured) = (0.0, 0i64);
        for run in runs {
            n += 1;
            secs += run.secs;
            deaths += run.deaths;
            gained += run.gained;
            measured += run.measured;
        }
        let of = n.max(1) as f64;
        Group {
            name,
            runs: n,
            secs: secs as f64 / of,
            deaths: f64::from(deaths) / of,
            per_hour: per_hour(gained, measured),
        }
    }

    pub fn enough(&self) -> bool {
        self.runs >= ENOUGH
    }
}

/// What the groups are listed by, each with its best (or most) first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    Runs,
    Time,
    Deaths,
    Experience,
}

/// Puts groups in order. The ones with too few runs come last whatever the
/// order: one lucky map would otherwise top every list.
pub fn sort(groups: &mut [Group], by: Sort) {
    groups.sort_by(|a, b| {
        let first = match by {
            Sort::Runs => b.runs.cmp(&a.runs),
            Sort::Time => a.secs.total_cmp(&b.secs),
            Sort::Deaths => a.deaths.total_cmp(&b.deaths),
            Sort::Experience => {
                let of = |g: &Group| g.per_hour.unwrap_or(-1.0);
                of(b).total_cmp(&of(a))
            }
        };
        b.enough()
            .cmp(&a.enough())
            .then(first)
            .then(b.runs.cmp(&a.runs))
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// Every run known, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Journal {
    #[serde(default)]
    pub runs: Vec<Run>,
}

impl Journal {
    /// Puts a run in, or what the log has told of it since; whether it is a
    /// new one. What only the app or the player knew of it (the waystone,
    /// that it doesn't count) stays: the log's reader has neither.
    pub fn put(&mut self, mut run: Run) -> bool {
        let key = run.key();
        if let Some(old) = self.runs.iter_mut().rev().find(|r| r.is(&key)) {
            run.waystone = old.waystone.take();
            run.skipped = old.skipped;
            // Its experience was measured as it was played; a log read again
            // from its start has none to give.
            if run.measured < old.measured {
                (run.gained, run.measured) = (old.gained, old.measured);
            }
            *old = run;
            return false;
        }
        let at = self.runs.partition_point(|r| r.when <= run.when);
        self.runs.insert(at, run);
        let over = self.runs.len().saturating_sub(KEPT);
        self.runs.drain(..over);
        true
    }

    /// Takes runs as they are played. `checked` is the last waystone price
    /// checked in the hideout: the first new map takes it, and any new area
    /// at all uses it up, since what was checked before that one says
    /// nothing of the one after.
    pub fn told(&mut self, runs: Vec<Run>, checked: &mut Option<Waystone>) {
        for run in runs {
            let key = run.key();
            if self.put(run)
                && let Some(waystone) = checked.take()
                && let Some(new) = self.find(&key)
                && waystone.opens(new)
            {
                new.waystone = Some(waystone);
            }
        }
    }

    pub fn find(&mut self, key: &Key) -> Option<&mut Run> {
        self.runs.iter_mut().rev().find(|r| r.is(key))
    }

    /// A character's runs, newest first.
    pub fn of<'a>(&'a self, character: &'a str) -> impl Iterator<Item = &'a Run> {
        self.runs
            .iter()
            .rev()
            .filter(move |r| r.character == character)
    }

    /// The characters in it, the one who ran a map last first.
    pub fn characters(&self) -> Vec<&str> {
        let mut names: Vec<&str> = Vec::new();
        for r in self.runs.iter().rev() {
            if !r.character.is_empty() && !names.contains(&r.character.as_str()) {
                names.push(&r.character);
            }
        }
        names
    }

    /// The runs the averages are over: `character`'s that count, but for the
    /// one still being played (`playing`), which would pull its map's time
    /// down until it is done.
    fn counted<'a>(
        &'a self,
        character: &'a str,
        playing: Option<&'a Key>,
    ) -> impl Iterator<Item = &'a Run> {
        self.of(character)
            .filter(move |r| r.counts() && !playing.is_some_and(|k| r.is(k)))
    }

    /// All of them as one.
    pub fn whole(&self, character: &str, playing: Option<&Key>) -> Group {
        Group::of(String::new(), self.counted(character, playing))
    }

    /// By map, unsorted.
    pub fn by_map(&self, character: &str, playing: Option<&Key>) -> Vec<Group> {
        grouped(
            self.counted(character, playing)
                .map(|r| (r.place().to_owned(), r)),
        )
    }

    /// By waystone mod, its numbers as `#`; a run is in each of its mods'
    /// groups. Only runs whose waystone is known.
    pub fn by_mod(&self, character: &str, playing: Option<&Key>) -> Vec<Group> {
        grouped(self.counted(character, playing).flat_map(|r| {
            let mut mods: Vec<String> = r
                .waystone
                .iter()
                .flat_map(|w| w.mods.iter().map(|m| template(m)))
                .collect();
            mods.sort();
            mods.dedup();
            mods.into_iter().map(move |m| (m, r))
        }))
    }
}

fn grouped<'a>(named: impl Iterator<Item = (String, &'a Run)>) -> Vec<Group> {
    let mut groups = std::collections::BTreeMap::<String, Vec<&Run>>::new();
    for (name, run) in named {
        groups.entry(name).or_default().push(run);
    }
    groups
        .into_iter()
        .map(|(name, runs)| Group::of(name, runs))
        .collect()
}

/// A run's time: `45 s`, `6:20`, `1:02:05`.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m}:{s:02}"),
        (h, m, s) => format!("{h}:{m:02}:{s:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(minute: u8, area: &str, secs: i64, deaths: u32) -> Run {
        Run {
            when: LogTime {
                year: 2026,
                month: 12,
                day: 26,
                hour: 10,
                minute,
                second: 0,
            },
            area: format!("Map{area}"),
            seed: Some(u64::from(minute)),
            area_name: Some(area.to_owned()),
            area_level: 79,
            character: "Hero".into(),
            secs,
            deaths,
            gained: 0.0,
            measured: 0,
            waystone: None,
            skipped: false,
        }
    }

    fn waystone(tier: u32, mods: &[&str]) -> Waystone {
        Waystone {
            tier: Some(tier),
            mods: mods.iter().map(|m| (*m).to_owned()).collect(),
        }
    }

    #[test]
    fn a_checked_waystone_goes_with_the_next_map_only() {
        let mut j = Journal::default();
        let mut checked = Some(waystone(15, &["28% increased Monster Damage"]));
        j.told(vec![run(1, "Oasis", 5, 0)], &mut checked);
        assert_eq!(checked, None, "used up");
        // The same map's later news keeps it, and the next has none.
        j.told(
            vec![run(1, "Oasis", 300, 1), run(9, "Oasis", 5, 0)],
            &mut checked,
        );
        assert_eq!(j.runs.len(), 2);
        assert_eq!((j.runs[0].secs, j.runs[0].deaths), (300, 1));
        assert!(j.runs[0].waystone.is_some());
        assert_eq!(j.runs[1].waystone, None);
    }

    #[test]
    fn a_waystone_that_cant_have_opened_the_map_is_dropped() {
        for (area, tier, fits) in [
            ("Oasis", 15, true),
            // Corruption and the like raise a map's level.
            ("Oasis", 14, true),
            ("Oasis", 16, false),
            ("Oasis", 5, false),
            ("UberBoss_Monolith", 15, false),
        ] {
            let mut j = Journal::default();
            let mut checked = Some(waystone(tier, &[]));
            j.told(vec![run(1, area, 5, 0)], &mut checked);
            assert_eq!(j.runs[0].waystone.is_some(), fits, "{area} {tier}");
            assert_eq!(checked, None);
        }
    }

    #[test]
    fn the_averages_leave_out_what_wasnt_a_map_run() {
        let mut j = Journal::default();
        let mut skipped = run(5, "Oasis", 9000, 0);
        skipped.skipped = true;
        for r in [
            run(1, "Oasis", 300, 0),
            run(2, "Oasis", 500, 1),
            run(3, "Oasis", 20, 0),
            run(4, "UberBoss_Monolith", 100, 1),
            skipped,
            run(6, "Oasis", 90, 0),
        ] {
            j.put(r);
        }
        let playing = j.runs[5].key();
        let by_map = j.by_map("Hero", Some(&playing));
        assert_eq!(by_map.len(), 1);
        assert_eq!((by_map[0].runs, by_map[0].secs), (2, 400.0));
        assert_eq!(by_map[0].deaths, 0.5);
        assert_eq!(by_map[0].per_hour, None);
        assert_eq!(j.whole("Hero", None).runs, 3);
        assert_eq!(j.whole("Other", None).runs, 0);
    }

    #[test]
    fn mods_are_grouped_whatever_their_numbers() {
        let mut j = Journal::default();
        for (minute, mods) in [
            (1, &["28% increased Monster Damage"][..]),
            (2, &["30% increased Monster Damage", "Area has a Boss"]),
            (3, &[]),
        ] {
            let mut r = run(minute, "Oasis", 300, u32::from(minute == 2));
            r.waystone = Some(waystone(15, mods));
            j.put(r);
        }
        j.put(run(4, "Oasis", 300, 0));
        let mut by_mod = j.by_mod("Hero", None);
        sort(&mut by_mod, Sort::Runs);
        let shown: Vec<_> = by_mod.iter().map(|g| (g.name.as_str(), g.runs)).collect();
        assert_eq!(
            shown,
            [("#% increased Monster Damage", 2), ("Area has a Boss", 1)]
        );
        assert_eq!(by_mod[1].deaths, 1.0);
    }

    #[test]
    fn one_lucky_map_never_tops_a_list() {
        let group = |name: &str, runs, secs, per_hour| Group {
            name: name.into(),
            runs,
            secs,
            deaths: 0.0,
            per_hour,
        };
        let mut groups = [
            group("Lucky", 1, 60.0, Some(9e9)),
            group("Slow", 5, 600.0, None),
            group("Fast", 3, 200.0, Some(1e6)),
        ];
        for (by, first) in [
            (Sort::Runs, "Slow"),
            (Sort::Time, "Fast"),
            (Sort::Experience, "Fast"),
        ] {
            sort(&mut groups, by);
            assert_eq!(groups[0].name, first, "{by:?}");
            assert_eq!(groups[2].name, "Lucky", "{by:?}");
        }
    }

    #[test]
    fn a_log_read_again_keeps_the_players_word_and_the_experience() {
        let mut j = Journal::default();
        let mut r = run(1, "Oasis", 1200, 0);
        (r.gained, r.measured, r.skipped) = (6e6, 1200, true);
        r.waystone = Some(waystone(15, &[]));
        j.put(r.clone());
        assert!(!j.put(run(1, "Oasis", 1200, 0)));
        assert_eq!(j.runs, [r]);
        assert_eq!(j.runs[0].per_hour(), Some(1.8e7));
    }

    #[test]
    fn times_read_as_a_clock() {
        assert_eq!(clock(44.6), "45 s");
        assert_eq!(clock(380.0), "6:20");
        assert_eq!(clock(3725.0), "1:02:05");
    }
}
