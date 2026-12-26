//! The boss timer: how long the player's bosses take to die, by the
//! player's own presses (a key or the floating hourglass, at the fight's
//! start and at the kill), and the average of them that a boss rotation
//! can be worked out over ([`crate::rotation::Rotation::follow_timer`]).
//!
//! By hand unless asked. The game's log never says that a boss fight began,
//! that the boss died or that the map was completed (Ches's log of
//! 2026-12-22 to 25, 90 maps, looked through for any line that comes once a
//! map near its end). Some bosses speak, but many talk for ten seconds
//! before they can be hurt, which would pad the average with time no damage
//! could be done in (Ches, 2026-12-26). The time is from when the boss can
//! first be hurt to the kill.
//! The screen does show both ends, and with the player's leave the app
//! watches for them ([`crate::boss_watch`], off by default).
//! What the log does tell is where the fight was, and that the player died
//! or left, which ends a clock nobody stopped.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// The average is over this many of the newest kills. Not over all of them:
/// the damage grows through a league, and a boss that took 40 seconds three
/// weeks ago says nothing of the next one. Enough of them that one slow
/// boss doesn't swing it.
pub const AVERAGE_OVER: usize = 20;

/// Kills there must be before a rotation follows the average: one or two
/// could be anything (the first presses above all).
pub const ENOUGH: usize = 3;

/// Kills kept, the newest: years of play, and the file stays small.
const KEPT: usize = 2000;

/// Two presses closer than this are one (a key that bounced, a double
/// click): the second would otherwise throw the fight's start away.
const BOUNCE: Duration = Duration::from_millis(700);

/// A clock that ran this long was forgotten, not a fight.
pub const FORGOTTEN: Duration = Duration::from_secs(10 * 60);

/// An area entered, or a death, this soon after the start is from before
/// it: the log is looked at once a second, so the arena's own line can come
/// in after the press.
const LOG_LAG: Duration = Duration::from_secs(3);

/// How long a finished clock's time stays on the button.
pub const SHOWN_FOR: Duration = Duration::from_secs(10);

/// Which bosses a kill counts with. A pinnacle boss lives several times as
/// long as a map's, so one average of both would fit neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Map,
    Pinnacle,
}

/// Areas that are a pinnacle boss's own arena, by the start of their id:
/// those in Ches's log (2026-12-26), and the same family's others.
const PINNACLE: &[&str] = &[
    // The Burning Monolith, Kingsmarch's fallen star, the citadels...
    "MapUberBoss",
    "Abyss_Pinnacle",
    "Abyss_Boss",
    "RitualLeagueBoss",
    "BreachDomain",
    "Delirium_HungerBoss",
];

impl Kind {
    /// The bosses of the area with this id. One not known here counts as a
    /// map's; the list lets the player move a kill to the other kind.
    pub fn of(area: &str) -> Kind {
        if PINNACLE.iter().any(|p| area.starts_with(p)) {
            Kind::Pinnacle
        } else {
            Kind::Map
        }
    }

    pub fn other(self) -> Kind {
        match self {
            Kind::Map => Kind::Pinnacle,
            Kind::Pinnacle => Kind::Map,
        }
    }
}

/// One timed kill.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Kill {
    /// When it died (unix seconds).
    pub at: u64,
    pub seconds: f64,
    #[serde(default)]
    pub kind: Kind,
    /// The area's name, as the game shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    /// Who fought; none when the log hasn't named the character yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character: Option<String>,
}

/// The average time, and what it's of.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Average {
    pub seconds: f64,
    /// Kills it's over (at most [`AVERAGE_OVER`]).
    pub kills: usize,
    pub fastest: f64,
    pub slowest: f64,
}

impl Average {
    /// Whether a rotation may go by it ([`ENOUGH`]).
    pub fn enough(&self) -> bool {
        self.kills >= ENOUGH
    }
}

/// Both averages, for the rotations to follow.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Averages {
    pub map: Option<Average>,
    pub pinnacle: Option<Average>,
}

impl Averages {
    pub fn of(&self, kind: Kind) -> Option<Average> {
        match kind {
            Kind::Map => self.map,
            Kind::Pinnacle => self.pinnacle,
        }
    }
}

/// Every kill timed, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BossTimes {
    #[serde(default)]
    pub kills: Vec<Kill>,
}

impl BossTimes {
    pub fn add(&mut self, kill: Kill) {
        self.kills.push(kill);
        let over = self.kills.len().saturating_sub(KEPT);
        self.kills.drain(..over);
    }

    /// The kills of `character`, newest first, each with its place in
    /// [`BossTimes::kills`]. One timed before the log named anybody counts
    /// for whoever is asked about, and with nobody known all of them do.
    pub fn of<'a>(
        &'a self,
        character: Option<&'a str>,
    ) -> impl Iterator<Item = (usize, &'a Kill)> + 'a {
        self.kills
            .iter()
            .enumerate()
            .rev()
            .filter(move |(_, k)| match (character, &k.character) {
                (Some(asked), Some(fought)) => asked == fought,
                _ => true,
            })
    }

    /// `character`'s average over the newest [`AVERAGE_OVER`] kills of this
    /// kind; none without a kill.
    pub fn average(&self, character: Option<&str>, kind: Kind) -> Option<Average> {
        let times: Vec<f64> = self
            .of(character)
            .filter(|(_, k)| k.kind == kind)
            .map(|(_, k)| k.seconds)
            .take(AVERAGE_OVER)
            .collect();
        if times.is_empty() {
            return None;
        }
        Some(Average {
            seconds: times.iter().sum::<f64>() / times.len() as f64,
            kills: times.len(),
            fastest: times.iter().copied().fold(f64::INFINITY, f64::min),
            slowest: times.iter().copied().fold(0.0, f64::max),
        })
    }

    pub fn averages(&self, character: Option<&str>) -> Averages {
        Averages {
            map: self.average(character, Kind::Map),
            pinnacle: self.average(character, Kind::Pinnacle),
        }
    }
}

/// A time as the button and the list show it: `9.4 s`, `1:07.3`.
pub fn shown(seconds: f64) -> String {
    // In tenths first, so 59.97 is 1:00.0 and not 60.0 s.
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    let (minutes, left) = (tenths / 600, tenths % 600);
    if minutes == 0 {
        format!("{}.{} s", left / 10, left % 10)
    } else {
        format!("{minutes}:{:02}.{}", left / 10, left % 10)
    }
}

/// Why a clock was dropped with no kill noted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Dropped {
    Died,
    /// The area was left (or the game).
    Left,
    /// It ran for [`FORGOTTEN`].
    Forgotten,
    /// The player's own right click.
    Cancelled,
}

impl Dropped {
    pub fn words(self) -> &'static str {
        match self {
            Dropped::Died => "you died, not counted",
            Dropped::Left => "you left, not counted",
            Dropped::Forgotten => "ran 10 minutes, not counted",
            Dropped::Cancelled => "not counted",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Idle,
    Running { since: Instant },
    Done { seconds: f64, at: Instant },
    Dropped { why: Dropped, at: Instant },
}

/// What the button shows.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Showing {
    /// The hourglass alone.
    Idle,
    Running(f64),
    /// The last kill's time, for [`SHOWN_FOR`].
    Done(f64),
    Dropped(Dropped),
}

/// The clock itself. The times are handed in, so it can be tested without
/// waiting, and so a key's press counts from when it was pressed rather
/// than from the frame that saw it.
#[derive(Debug, Clone, Copy)]
pub struct Timer {
    state: State,
}

impl Default for Timer {
    fn default() -> Timer {
        Timer { state: State::Idle }
    }
}

impl Timer {
    /// A press at `at`: starts the clock, or stops it and gives the kill's
    /// seconds.
    pub fn press(&mut self, at: Instant) -> Option<f64> {
        match self.state {
            State::Running { since } => {
                let ran = at.saturating_duration_since(since);
                if ran < BOUNCE {
                    return None;
                }
                // Forgotten, and no frame has said so yet: this press is
                // the next boss, not that one's end.
                if ran >= FORGOTTEN {
                    self.state = State::Running { since: at };
                    return None;
                }
                let seconds = ran.as_secs_f64();
                self.state = State::Done { seconds, at };
                Some(seconds)
            }
            State::Done { at: ended, .. } if at.saturating_duration_since(ended) < BOUNCE => None,
            _ => {
                self.state = State::Running { since: at };
                None
            }
        }
    }

    pub fn running(&self) -> bool {
        matches!(self.state, State::Running { .. })
    }

    /// Stops a running clock at the kill, with no press: its seconds. No
    /// bounce to mind, so a boss that died at once counts too.
    pub fn finish(&mut self, at: Instant) -> Option<f64> {
        let State::Running { since } = self.state else {
            return None;
        };
        let seconds = at.saturating_duration_since(since).as_secs_f64();
        self.state = State::Done { seconds, at };
        Some(seconds)
    }

    /// A clock that started by itself was wrong to: gone, with nothing said
    /// (the player pressed nothing to be answered).
    pub fn forget(&mut self) {
        self.state = State::Idle;
    }

    /// Ends a running clock with no kill; whether one was.
    pub fn drop_it(&mut self, why: Dropped, now: Instant) -> bool {
        let State::Running { since } = self.state else {
            return false;
        };
        if why != Dropped::Cancelled && now.saturating_duration_since(since) < LOG_LAG {
            return false;
        }
        self.state = State::Dropped { why, at: now };
        true
    }

    /// What to show at `now`; a forgotten clock ends here.
    pub fn showing(&mut self, now: Instant) -> Showing {
        if let State::Running { since } = self.state
            && now.saturating_duration_since(since) >= FORGOTTEN
        {
            self.drop_it(Dropped::Forgotten, now);
        }
        match self.state {
            State::Idle => Showing::Idle,
            State::Running { since } => {
                Showing::Running(now.saturating_duration_since(since).as_secs_f64())
            }
            State::Done { at, .. } | State::Dropped { at, .. }
                if now.saturating_duration_since(at) >= SHOWN_FOR =>
            {
                self.state = State::Idle;
                Showing::Idle
            }
            State::Done { seconds, .. } => Showing::Done(seconds),
            State::Dropped { why, .. } => Showing::Dropped(why),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kill(seconds: f64, kind: Kind, character: Option<&str>) -> Kill {
        Kill {
            at: 0,
            seconds,
            kind,
            area: None,
            character: character.map(str::to_owned),
        }
    }

    fn after(from: Instant, seconds: f64) -> Instant {
        from + Duration::from_secs_f64(seconds)
    }

    #[test]
    fn two_presses_time_a_kill() {
        let t0 = Instant::now();
        let mut t = Timer::default();
        assert_eq!(t.showing(t0), Showing::Idle);
        assert_eq!(t.press(t0), None);
        assert_eq!(t.showing(after(t0, 4.0)), Showing::Running(4.0));
        assert_eq!(t.press(after(t0, 9.5)), Some(9.5));
        assert_eq!(t.showing(after(t0, 12.0)), Showing::Done(9.5));
        assert_eq!(t.showing(after(t0, 20.0)), Showing::Idle);
        // A press while the last time still shows starts the next.
        t.press(after(t0, 30.0));
        t.press(after(t0, 35.0));
        assert_eq!(t.press(after(t0, 37.0)), None);
        assert!(t.running());
    }

    #[test]
    fn a_clock_ends_without_a_press() {
        let t0 = Instant::now();
        let mut t = Timer::default();
        assert_eq!(t.finish(t0), None);
        t.press(t0);
        assert_eq!(t.finish(after(t0, 0.5)), Some(0.5), "no bounce here");
        assert_eq!(t.showing(after(t0, 1.0)), Showing::Done(0.5));
        t.press(after(t0, 5.0));
        t.forget();
        assert_eq!(t.showing(after(t0, 6.0)), Showing::Idle);
    }

    #[test]
    fn a_double_press_is_one() {
        let t0 = Instant::now();
        let mut t = Timer::default();
        t.press(t0);
        assert_eq!(t.press(after(t0, 0.2)), None);
        assert_eq!(t.press(after(t0, 8.0)), Some(8.0), "from the first press");
        t.press(after(t0, 8.2));
        assert!(!t.running(), "the kill's press bounced: no new clock");
    }

    #[test]
    fn a_clock_nobody_stops_counts_for_nothing() {
        let t0 = Instant::now();
        let mut t = Timer::default();
        assert!(!t.drop_it(Dropped::Left, t0), "nothing runs");
        t.press(t0);
        // The arena's own line, read just after the press.
        assert!(!t.drop_it(Dropped::Left, after(t0, 1.0)));
        assert!(t.drop_it(Dropped::Left, after(t0, 30.0)));
        assert_eq!(t.showing(after(t0, 31.0)), Showing::Dropped(Dropped::Left));
        t.press(after(t0, 60.0));
        assert!(t.drop_it(Dropped::Cancelled, after(t0, 61.0)), "at once");
        // Forgotten: said by the next look, or by the next press.
        t.press(after(t0, 100.0));
        assert_eq!(
            t.showing(after(t0, 701.0)),
            Showing::Dropped(Dropped::Forgotten)
        );
        t.press(after(t0, 1000.0));
        assert_eq!(t.press(after(t0, 1700.0)), None);
        assert_eq!(t.press(after(t0, 1710.0)), Some(10.0));
    }

    #[test]
    fn the_average_is_of_the_newest_and_its_own_kind() {
        let mut b = BossTimes::default();
        assert_eq!(b.average(None, Kind::Map), None);
        b.add(kill(500.0, Kind::Map, Some("Hero")));
        for _ in 0..AVERAGE_OVER {
            b.add(kill(10.0, Kind::Map, Some("Hero")));
        }
        b.add(kill(60.0, Kind::Pinnacle, Some("Hero")));
        b.add(kill(90.0, Kind::Map, Some("Alt")));
        let a = b.average(Some("Hero"), Kind::Map).unwrap();
        assert_eq!((a.seconds, a.kills), (10.0, AVERAGE_OVER));
        let p = b.average(Some("Hero"), Kind::Pinnacle).unwrap();
        assert_eq!((p.seconds, p.kills, p.enough()), (60.0, 1, false));
        assert_eq!(b.average(Some("Nobody"), Kind::Map), None);
        // Timed before the log named anybody: theirs too.
        b.add(kill(31.0, Kind::Map, None));
        let a = b.average(Some("Hero"), Kind::Map).unwrap();
        assert_eq!((a.slowest, a.fastest), (31.0, 10.0));
        assert_eq!(b.of(Some("Alt")).count(), 2);
    }

    #[test]
    fn an_arena_of_its_own_is_a_pinnacle_bosss() {
        for id in ["MapUberBoss_Monolith", "Abyss_Boss2", "RitualLeagueBoss"] {
            assert_eq!(Kind::of(id), Kind::Pinnacle, "{id}");
        }
        for id in ["MapRugosa", "ExpeditionSubArea_OlrothBoss", "G3_10", ""] {
            assert_eq!(Kind::of(id), Kind::Map, "{id}");
        }
    }

    #[test]
    fn times_read_as_a_clock() {
        assert_eq!(shown(9.44), "9.4 s");
        assert_eq!(shown(59.97), "1:00.0");
        assert_eq!(shown(67.3), "1:07.3");
        assert_eq!(shown(0.0), "0.0 s");
    }
}
