//! The Road to 100: how fast a character gains experience, how many maps
//! the next level takes, and what a death costs in minutes of play.
//!
//! Two sources are joined here, neither enough alone:
//!
//! - **The game's log** (`Client.txt`) says when an area was entered, when
//!   the character died, levelled, or used up an Omen of Amelioration. It
//!   never says how much experience anything gave.
//! - **GGG's character answer** has the character's experience in total,
//!   but only as of the moment GGG saved it.
//!
//! So the log's time, maps and deaths pile up in a [`Span`] until GGG's
//! number moves, and the two together make one [`Leg`]. An answer that
//! hasn't moved closes nothing: the time simply counts towards the leg the
//! next one ends. That way a late answer moves experience between two legs
//! but never loses any, and the pace over a few hours comes out right.
//!
//! A level-up in the log is a sure reading too (the experience is then
//! exactly where the level starts), so there is a pace, a rough one, even
//! without a GGG sign-in.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::client_log::{Event, Line, LogTime};
use crate::death::Death;
use crate::maps::Run;

/// The last level.
pub const MAX_LEVEL: u32 = 100;

/// The experience at which each level starts (`LEVELS[0]` is level 1).
/// The game's own table (`experiencelevels`), as poedb.tw shows it and
/// exiledb.com read it from 1.0.0's files (both read 2026-12-26). Kept
/// here, not read from the game: it is the same since PoE1's release, and
/// the window then works with no game files found.
pub const LEVELS: [u64; MAX_LEVEL as usize] = [
    0,
    525,
    1_760,
    3_781,
    7_184,
    12_186,
    19_324,
    29_377,
    43_181,
    61_693,
    85_990,
    117_506,
    157_384,
    207_736,
    269_997,
    346_462,
    439_268,
    551_295,
    685_171,
    843_709,
    1_030_734,
    1_249_629,
    1_504_995,
    1_800_847,
    2_142_652,
    2_535_122,
    2_984_677,
    3_496_798,
    4_080_655,
    4_742_836,
    5_490_247,
    6_334_393,
    7_283_446,
    8_348_398,
    9_541_110,
    10_874_351,
    12_361_842,
    14_018_289,
    15_859_432,
    17_905_634,
    20_171_471,
    22_679_999,
    25_456_123,
    28_517_857,
    31_897_771,
    35_621_447,
    39_721_017,
    44_225_461,
    49_176_560,
    54_607_467,
    60_565_335,
    67_094_245,
    74_247_659,
    82_075_627,
    90_631_041,
    99_984_974,
    110_197_515,
    121_340_161,
    133_497_202,
    146_749_362,
    161_191_120,
    176_922_628,
    194_049_893,
    212_684_946,
    232_956_711,
    255_001_620,
    278_952_403,
    304_972_236,
    333_233_648,
    363_906_163,
    397_194_041,
    433_312_945,
    472_476_370,
    514_937_180,
    560_961_898,
    610_815_862,
    664_824_416,
    723_298_169,
    786_612_664,
    855_129_128,
    929_261_318,
    1_009_443_795,
    1_096_169_525,
    1_189_918_242,
    1_291_270_350,
    1_400_795_257,
    1_519_130_326,
    1_646_943_474,
    1_784_977_296,
    1_934_009_687,
    2_094_900_291,
    2_268_549_086,
    2_455_921_256,
    2_658_074_992,
    2_876_116_901,
    3_111_280_300,
    3_364_828_162,
    3_638_186_694,
    3_932_818_530,
    4_250_334_444,
];

/// The experience `level` starts at.
pub fn level_start(level: u32) -> u64 {
    LEVELS[level.clamp(1, MAX_LEVEL) as usize - 1]
}

/// How much experience `level` takes from its start to its end (0 at 100).
pub fn level_size(level: u32) -> u64 {
    level_start(level + 1) - level_start(level)
}

/// From this area level a death costs experience (the endgame; the
/// campaign costs none).
pub const ENDGAME: u32 = 65;

/// What a death takes of the level's whole experience, in percent. From
/// player guides (raiddex.com and exiledb.com, for 1.0): GGG doesn't
/// publish it.
pub const DEATH_PERCENT: f64 = 10.0;
/// The share of that loss an Omen of Amelioration leaves: it "prevents 75%
/// of the experience loss".
pub const OMEN_LEAVES: f64 = 0.25;

/// The omen's name, as the log and poe.ninja have it.
pub const OMEN: &str = "Omen of Amelioration";

/// What a death at `level` takes, before the level's start stops it (a
/// death never takes a level away).
pub fn death_loss(level: u32, omen: bool) -> u64 {
    let full = level_size(level) as f64 * DEATH_PERCENT / 100.0;
    (full * if omen { OMEN_LEAVES } else { 1.0 }) as u64
}

/// About how much of a monster's experience a character of `player` level
/// gets in an area of `area` level, 0 to 1. Players' measurements
/// (exiledb.com, 2026-12: PoE1's formula, with the exponent measured in
/// PoE2), not GGG's word, so the window calls it "about".
pub fn experience_share(player: u32, area: u32) -> f64 {
    let safe = 3 + player / 16;
    let over = f64::from(player.abs_diff(area).saturating_sub(safe));
    if over == 0.0 {
        return 1.0;
    }
    let base = f64::from(player + 5);
    (base / (base + over.powf(2.5))).powf(1.3).max(0.01)
}

/// A town or a hideout: nothing to gain there.
pub fn is_rest(area: &str) -> bool {
    area.starts_with("Hideout") || area.to_ascii_lowercase().ends_with("town")
}

/// Time in a town or hideout counts for this long a visit (seconds):
/// selling and setting up a map is part of the pace, an evening of crafting
/// or trading isn't.
const REST_COUNTS: i64 = 5 * 60;

/// Areas remembered to tell a map gone back into from a new one.
const RECENT_MAPS: usize = 12;

/// A leg over more maps than this says nothing of any one of them: sharing
/// it out would give them all the same pace, whatever each was like. Level-ups
/// alone (no GGG sign-in) make such legs, dozens of maps long.
const SHARED_OVER: u32 = 3;

/// Legs kept for each character.
const LEGS: usize = 300;

/// The pace goes over this much play (seconds): enough maps to even out a
/// lucky one, short enough to follow a change of build or map tier.
pub const PACE_OVER: i64 = 2 * 3600;
/// Under this much play there is no pace yet.
pub const PACE_LEAST: i64 = 10 * 60;

/// A break in play this long starts a new session.
const SESSION_BREAK: i64 = 60 * 60;

/// A line this much older than the last is one read before (seconds).
const REREAD: i64 = 2 * 60 * 60;

/// Play the log told of, not yet matched with experience.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Span {
    /// Seconds played (see [`REST_COUNTS`]; none while away).
    pub secs: i64,
    /// New maps entered.
    pub maps: u32,
    pub deaths: u32,
    /// The experience those deaths took.
    pub lost: u64,
}

impl Span {
    fn add(&mut self, other: &Span) {
        self.secs += other.secs;
        self.maps += other.maps;
        self.deaths += other.deaths;
        self.lost += other.lost;
    }
}

/// Play between two readings of the experience.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Leg {
    pub span: Span,
    /// The experience gained in it, with what deaths took added back.
    pub gained: u64,
}

/// The experience at a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reading {
    pub level: u32,
    /// In total, from level 1.
    pub experience: u64,
    /// When GGG was asked (unix seconds); none for a level-up in the log,
    /// after which the experience grows unseen.
    #[serde(default)]
    pub asked: Option<u64>,
}

/// What is known of the character's Omen of Amelioration. The log says
/// when one is used up, never when one is put in the inventory or turned
/// on, so only the player can say that one is ready.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Omen {
    #[default]
    Unknown,
    /// The player says one is active; no death since.
    Ready,
    /// The last death used it up.
    Used,
    /// The last death had none.
    Missed,
}

/// One character's road.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Walker {
    #[serde(default)]
    pub reading: Option<Reading>,
    /// Played since the last leg closed.
    #[serde(default)]
    pub pending: Span,
    /// Oldest first.
    #[serde(default)]
    pub legs: Vec<Leg>,
    #[serde(default)]
    pub omen: Omen,
}

/// The pace of the last hours played.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Pace {
    pub secs: i64,
    pub maps: u32,
    /// Experience an hour, deaths aside: what a death costs is told apart,
    /// so that one bad map doesn't look like slow ones.
    pub per_hour: f64,
    /// Experience a map, when any was run.
    pub per_map: Option<f64>,
}

impl Pace {
    /// How long `experience` takes at this pace, in seconds.
    pub fn seconds_for(&self, experience: u64) -> f64 {
        experience as f64 / self.per_hour * 3600.0
    }

    /// How many maps `experience` takes, rounded up.
    pub fn maps_for(&self, experience: u64) -> Option<u64> {
        let per_map = self.per_map?;
        Some((experience as f64 / per_map).ceil() as u64)
    }
}

impl Walker {
    /// The pace over the newest legs, [`PACE_OVER`] of play or a little
    /// more; none before [`PACE_LEAST`] of it, or with nothing gained.
    pub fn pace(&self) -> Option<Pace> {
        let mut span = Span::default();
        let mut gained = 0u64;
        for leg in self.legs.iter().rev() {
            span.add(&leg.span);
            gained += leg.gained;
            if span.secs >= PACE_OVER {
                break;
            }
        }
        (span.secs >= PACE_LEAST && gained > 0).then(|| Pace {
            secs: span.secs,
            maps: span.maps,
            per_hour: gained as f64 / span.secs as f64 * 3600.0,
            per_map: (span.maps > 0).then(|| gained as f64 / f64::from(span.maps)),
        })
    }

    /// Takes a new reading, closing the leg up to it when it moved.
    fn read(&mut self, new: Reading) -> Read {
        let Some(old) = self.reading else {
            // The first: nothing before it to measure from.
            self.reading = Some(new);
            self.pending = Span::default();
            return Read::Afresh;
        };
        // GGG's answer can be older than a level-up the log told of.
        if new.level < old.level {
            return Read::Unmoved;
        }
        if new.experience == old.experience {
            // Not saved again yet, or nothing gained. Only when it was
            // asked moves.
            if new.asked.is_some() {
                self.reading = Some(new);
            }
            return Read::Unmoved;
        }
        // A death stops at the level's start, so one that left the
        // character right there took no more than there was.
        let mut lost = self.pending.lost;
        if new.experience == level_start(new.level) && new.level == old.level {
            lost = lost.min(old.experience.saturating_sub(level_start(old.level)));
        }
        // Less than before with no death to explain it: something was
        // missed (played on another PC). Measured afresh from here.
        let mut read = Read::Afresh;
        if let Some(gained) = (new.experience + lost).checked_sub(old.experience) {
            let span = Span {
                lost,
                ..std::mem::take(&mut self.pending)
            };
            self.legs.push(Leg { span, gained });
            let over = self.legs.len().saturating_sub(LEGS);
            self.legs.drain(..over);
            read = Read::Leg(gained);
        }
        self.pending = Span::default();
        self.reading = Some(new);
        read
    }
}

/// What a reading of the experience did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Read {
    /// Nothing: the play since the last one waits for the next.
    Unmoved,
    /// Measuring starts here; nothing can be said of the play before.
    Afresh,
    /// It closed a leg, with this gained in it.
    Leg(u64),
}

/// A map being played, or one just left that may be gone back into.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct LiveRun {
    run: Run,
    /// Its seconds no reading of the experience has covered yet.
    #[serde(default)]
    unread: i64,
    /// The map tracker hasn't had it as it is now.
    #[serde(skip)]
    news: bool,
}

/// The area the player is in, as the clock needs it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Place {
    id: String,
    level: u32,
    /// Its name, once the log gave it (for the death journal).
    #[serde(default)]
    name: Option<String>,
    /// How much of this visit's rest has counted already.
    #[serde(default)]
    rested: i64,
    /// This is the newest of [`Road::runs`], or a part of it with an area of
    /// its own.
    #[serde(default)]
    in_run: bool,
}

/// Since the player last sat down to play.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub span: Span,
    /// The deaths an omen softened.
    #[serde(default)]
    pub softened: u32,
}

/// What to remind the player of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reminder {
    /// Playing the endgame since a login, and no omen known to be active.
    Start,
    /// A death just used the omen up.
    Used,
    /// A death just cost the whole loss.
    Missed,
}

/// Every character's road, and where the player is on it. Fed the log one
/// line at a time ([`Road::apply`]) and GGG's answers ([`Road::account`]).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Road {
    #[serde(default)]
    pub walkers: BTreeMap<String, Walker>,
    #[serde(default)]
    pub session: Session,
    #[serde(default)]
    place: Option<Place>,
    /// The time of the last line (the log's own clock, in seconds).
    #[serde(default)]
    clock: Option<i64>,
    #[serde(default)]
    away: bool,
    /// The last maps entered, the newest last: to tell one gone back into
    /// from a new one, and to go on counting its time.
    #[serde(default)]
    runs: Vec<LiveRun>,
    /// Older ones, not taken by the map tracker yet. Only a long log read in
    /// one go has any.
    #[serde(skip)]
    runs_done: Vec<Run>,
    /// When the log said an omen was used up: the line right before the
    /// death that used it.
    #[serde(default)]
    omen_used: Option<i64>,
    /// Reminded since the last login.
    #[serde(default)]
    reminded: bool,
    #[serde(skip)]
    reminder: Option<Reminder>,
    /// Deaths the death journal hasn't taken yet. Told from here, since
    /// this already knows who is playing, where, and what a death costs:
    /// the log is read once for both.
    #[serde(skip)]
    deaths: Vec<Death>,
    /// Another area was entered (or the game left) since the last death.
    #[serde(skip)]
    moved_on: bool,
    /// Counts up whenever an area is entered or the game left: the boss
    /// timer's sign that a fight is over ([`Road::moves`]).
    #[serde(skip)]
    moves: u64,
}

impl Road {
    /// One line of the log. `playing`: the character being played, as far
    /// as the campaign tracker knows (it reads the same line first).
    pub fn apply(&mut self, line: &Line, playing: Option<&str>) {
        if let Some(time) = line.time {
            let now = time.seconds();
            // A log read again from its start (another install's, or the
            // tracker's reading changed): these lines are counted already.
            // The hours spared are for the clock put back in autumn.
            if self.clock.is_some_and(|c| now < c - REREAD) {
                return;
            }
            self.pass_time(now, playing);
        }
        match &line.event {
            // Between a login and the first area nothing is played, and
            // the time since the last line was spent out of the game.
            Event::GameStarted | Event::LoggedIn | Event::Disconnected { .. } => {
                self.place = None;
                self.away = false;
                self.reminded = false;
                self.moved_on = true;
                self.moves += 1;
            }
            Event::Afk { on } => self.away = *on,
            Event::AreaGenerated { id, level, seed } => {
                self.enter(id, *level, *seed, line.time, playing);
            }
            Event::AreaNamed { name } => {
                // The first after an area's line is the area's own; the
                // loading screen's line repeats it.
                if let Some(place) = self.place.as_mut().filter(|p| p.name.is_none()) {
                    place.name = Some(name.clone());
                    let id = place.id.clone();
                    // Not a part of the map: that has a name of its own.
                    if let Some(live) = self.live_run().filter(|l| l.run.area == id) {
                        live.run.area_name = Some(name.clone());
                        live.news = true;
                    }
                }
            }
            Event::LevelUp { name, level, .. } if Some(name.as_str()) == playing => {
                self.read(
                    name,
                    Reading {
                        level: *level,
                        experience: level_start(*level),
                        asked: None,
                    },
                );
            }
            Event::Notice { text } if is_omen_used(text) => self.omen_used = self.clock,
            Event::Slain { name } if Some(name.as_str()) == playing => {
                self.death(name, line.time);
            }
            _ => {}
        }
    }

    /// GGG's answer for the character `name`: its level and total
    /// experience, asked at `asked` (unix seconds).
    pub fn account(&mut self, name: &str, level: u32, experience: u64, asked: u64) {
        // An answer out of its own level's range isn't what is meant here
        // (experience within the level, say): better none than a wild pace.
        let end = level_start(level + 1).max(level_start(level) + 1);
        if level == 0 || !(level_start(level)..end).contains(&experience) {
            return;
        }
        self.read(
            name,
            Reading {
                level,
                experience,
                asked: Some(asked),
            },
        );
    }

    /// Takes a reading, and gives the maps played since the last one their
    /// share of what it moved by.
    fn read(&mut self, name: &str, new: Reading) {
        let walker = self.walker(name);
        // Before it is read: that takes the play it covers.
        let maps = walker.pending.maps;
        let gained = match walker.read(new) {
            Read::Unmoved => return,
            Read::Leg(gained) if maps <= SHARED_OVER => Some(gained as f64),
            Read::Leg(_) | Read::Afresh => None,
        };
        let theirs = |l: &&mut LiveRun| l.run.character == name && l.unread > 0;
        let whole: i64 = self.runs.iter_mut().filter(theirs).map(|l| l.unread).sum();
        for live in self.runs.iter_mut().filter(theirs) {
            // By time: which of them gave more, GGG's one number can't say.
            if let Some(gained) = gained {
                live.run.gained += gained * live.unread as f64 / whole as f64;
                live.run.measured += live.unread;
                live.news = true;
            }
            live.unread = 0;
        }
    }

    /// The player says an omen is active, or takes it back.
    pub fn set_omen(&mut self, name: &str, ready: bool) {
        self.walker(name).omen = if ready { Omen::Ready } else { Omen::Unknown };
    }

    /// What there is to remind the player of, once.
    pub fn take_reminder(&mut self) -> Option<Reminder> {
        self.reminder.take()
    }

    /// The deaths since last asked, for the death journal.
    pub fn take_deaths(&mut self) -> Vec<Death> {
        std::mem::take(&mut self.deaths)
    }

    /// The maps with anything new since last asked, oldest first, for the
    /// map tracker: each whole, as it now stands.
    pub fn take_runs(&mut self) -> Vec<Run> {
        let mut told = std::mem::take(&mut self.runs_done);
        for live in &mut self.runs {
            if std::mem::take(&mut live.news) {
                told.push(live.run.clone());
            }
        }
        told
    }

    /// The map the player is in, if in one.
    pub fn run(&self) -> Option<&Run> {
        let inside = self.place.as_ref().is_some_and(|p| p.in_run);
        self.runs.last().filter(|_| inside).map(|l| &l.run)
    }

    fn live_run(&mut self) -> Option<&mut LiveRun> {
        let inside = self.place.as_ref().is_some_and(|p| p.in_run);
        self.runs.last_mut().filter(|_| inside)
    }

    /// Whether the player has left the area of the last death.
    pub fn moved_on(&self) -> bool {
        self.moved_on
    }

    /// Whether the player is in a town or hideout; `None` before any area.
    pub fn resting(&self) -> Option<bool> {
        self.place.as_ref().map(|p| is_rest(&p.id))
    }

    /// How many times an area was entered or the game left, since the app
    /// started. A number rather than the place itself: the same map gone
    /// back into is a move too.
    pub fn moves(&self) -> u64 {
        self.moves
    }

    /// The area the player is in: its id, and its name once the log gave
    /// it.
    pub fn place(&self) -> Option<(&str, Option<&str>)> {
        self.place
            .as_ref()
            .map(|p| (p.id.as_str(), p.name.as_deref()))
    }

    /// The level of the endgame area the player is in, if in one.
    pub fn area_level(&self) -> Option<u32> {
        self.place
            .as_ref()
            .filter(|p| !is_rest(&p.id) && p.level >= ENDGAME)
            .map(|p| p.level)
    }

    fn walker(&mut self, name: &str) -> &mut Walker {
        // Looked up first: this runs on every line, and an entry needs a
        // name of its own each time.
        if !self.walkers.contains_key(name) {
            self.walkers.insert(name.to_owned(), Walker::default());
        }
        self.walkers.get_mut(name).expect("just put there")
    }

    /// Counts the time since the last line, by where it was spent.
    fn pass_time(&mut self, now: i64, playing: Option<&str>) {
        let Some(before) = self.clock.replace(now) else {
            return;
        };
        // The clock put back (winter time): no time passed.
        let passed = (now - before).max(0);
        if passed >= SESSION_BREAK {
            self.session = Session::default();
        }
        let Some(place) = &mut self.place else {
            return;
        };
        if self.away {
            return;
        }
        let counted = if is_rest(&place.id) {
            let left = (REST_COUNTS - place.rested).max(0);
            let counted = passed.min(left);
            place.rested += counted;
            counted
        } else if passed >= SESSION_BREAK {
            // Not a word from the game in an hour of a map: it was left
            // (the PC asleep), not played.
            0
        } else {
            passed
        };
        self.add(playing, |span| span.secs += counted);
        if let Some(live) = self.live_run() {
            // The log names the character late now and then.
            if let Some(name) = playing.filter(|_| live.run.character.is_empty()) {
                live.run.character = name.to_owned();
            }
            live.run.secs += counted;
            live.unread += counted;
            live.news = true;
        }
    }

    /// Adds to the session, and to the character's play not yet matched.
    fn add(&mut self, playing: Option<&str>, change: impl Fn(&mut Span)) {
        change(&mut self.session.span);
        if let Some(name) = playing {
            change(&mut self.walker(name).pending);
        }
    }

    fn enter(
        &mut self,
        id: &str,
        level: u32,
        seed: Option<u64>,
        when: Option<LogTime>,
        playing: Option<&str>,
    ) {
        let map = level >= ENDGAME && !is_rest(id);
        // A part of a map with its own area (an expedition's boss) isn't
        // another map: its time is the map's.
        let part = map && id.contains("SubArea");
        self.place = Some(Place {
            id: id.to_owned(),
            level,
            name: None,
            rested: 0,
            in_run: map && (!part || !self.runs.is_empty()),
        });
        self.moved_on = true;
        self.moves += 1;
        if !map && !is_rest(id) {
            return;
        }
        if map && !part {
            self.enter_map(id, level, seed, when, playing);
        }
        // Once a login, on the first area of a character that has reached
        // the endgame: in the hideout, that is, where one can be put in.
        if let Some(walker) = playing.and_then(|n| self.walkers.get(n))
            && let Some(reading) = walker.reading
            && (ENDGAME..MAX_LEVEL).contains(&reading.level)
            && !std::mem::replace(&mut self.reminded, true)
            && walker.omen != Omen::Ready
        {
            self.reminder = Some(Reminder::Start);
        }
    }

    /// Makes this map the newest of [`Road::runs`]: a new one, or, with the
    /// same area and seed, one gone back into.
    fn enter_map(
        &mut self,
        id: &str,
        level: u32,
        seed: Option<u64>,
        when: Option<LogTime>,
        playing: Option<&str>,
    ) {
        let same = |l: &LiveRun| l.run.area == id && l.run.seed == seed;
        if let Some(at) = self.runs.iter().position(same) {
            let back = self.runs.remove(at);
            self.runs.push(back);
            return;
        }
        self.add(playing, |span| span.maps += 1);
        self.runs.push(LiveRun {
            run: Run {
                // Every line of the log has its time; one without is no
                // line of the game's.
                when: when.unwrap_or_default(),
                area: id.to_owned(),
                seed,
                area_name: None,
                area_level: level,
                character: playing.unwrap_or_default().to_owned(),
                secs: 0,
                deaths: 0,
                gained: 0.0,
                measured: 0,
                waystone: None,
                skipped: false,
            },
            unread: 0,
            news: true,
        });
        while self.runs.len() > RECENT_MAPS {
            let old = self.runs.remove(0);
            if old.news {
                self.runs_done.push(old.run);
            }
        }
    }

    fn death(&mut self, name: &str, when: Option<LogTime>) {
        // The log writes the omen's line right before the death's, in the
        // same instant (all 11 in Ches's log, 2026-12-26).
        let omen = self
            .omen_used
            .take()
            .zip(self.clock)
            .is_some_and(|(used, now)| (0..=2).contains(&(now - used)));
        let walker = self.walker(name);
        let level = walker.reading.map(|r| r.level);
        // The campaign's deaths cost nothing.
        let costs = self
            .place
            .as_ref()
            .is_some_and(|p| p.level >= ENDGAME && !is_rest(&p.id));
        let lost = match level {
            Some(level) if costs => death_loss(level, omen),
            _ => 0,
        };
        self.moved_on = false;
        if let Some(live) = self.live_run() {
            live.run.deaths += 1;
            live.news = true;
        }
        if let Some(when) = when {
            let place = self.place.as_ref();
            self.deaths.push(Death {
                when,
                character: name.to_owned(),
                level,
                area: place.map_or_else(String::new, |p| p.id.clone()),
                area_name: place.and_then(|p| p.name.clone()),
                area_level: place.map_or(0, |p| p.level),
                omen,
                lost,
                recap: None,
                picture: None,
            });
        }
        self.add(Some(name), |span| {
            span.deaths += 1;
            span.lost += lost;
        });
        if omen {
            self.session.softened += 1;
        }
        if !costs && !omen {
            return;
        }
        let walker = self.walker(name);
        (walker.omen, self.reminder) = if omen {
            (Omen::Used, Some(Reminder::Used))
        } else {
            (Omen::Missed, Some(Reminder::Missed))
        };
        // This was the reminder for this login.
        self.reminded = true;
    }
}

/// What the window shows for a character, worked out.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct View {
    pub name: String,
    pub level: u32,
    /// How far into the level; none when only the log's level-up is known.
    pub percent: Option<f64>,
    /// When GGG was asked for that (unix seconds).
    pub asked: Option<u64>,
    /// Into the level, and what the level takes.
    pub into: u64,
    pub size: u64,
    /// The share of all the experience level 100 takes that is had.
    pub road_percent: f64,
    pub pace: Option<Pace>,
    /// To the next level, at that pace.
    pub maps_left: Option<u64>,
    pub seconds_left: Option<f64>,
    pub seconds_to_100: Option<f64>,
    /// What a death costs in play at that pace: bare, and with an omen.
    /// None below the endgame.
    pub death_seconds: Option<[f64; 2]>,
    pub omen: Omen,
    pub session: Session,
    /// The endgame area the player is in: its level, about how much of the
    /// experience it gives, and the area level that gives all of it.
    pub area: Option<(u32, f64, u32)>,
}

impl Road {
    /// The road of the character `name`; none before its level is known.
    pub fn view(&self, name: &str) -> Option<View> {
        let walker = self.walkers.get(name)?;
        let reading = walker.reading?;
        let level = reading.level;
        let size = level_size(level);
        let into = reading.experience - level_start(level);
        let left = size - into;
        // At 100 there is nothing left to pace.
        let pace = walker.pace().filter(|_| level < MAX_LEVEL);
        let seconds = |experience: u64| pace.map(|p| p.seconds_for(experience));
        Some(View {
            name: name.to_owned(),
            level,
            percent: (reading.asked.is_some() && size > 0)
                .then_some(into as f64 / size as f64 * 100.0),
            asked: reading.asked,
            into,
            size,
            road_percent: reading.experience as f64 / level_start(MAX_LEVEL) as f64 * 100.0,
            pace,
            maps_left: pace.and_then(|p| p.maps_for(left)),
            seconds_left: seconds(left),
            seconds_to_100: seconds(level_start(MAX_LEVEL) - reading.experience),
            death_seconds: pace
                .filter(|_| level >= ENDGAME)
                .map(|p| [false, true].map(|omen| p.seconds_for(death_loss(level, omen)))),
            omen: walker.omen,
            session: self.session.clone(),
            area: self.area_level().map(|area| {
                let full = level - (3 + level / 16).min(level);
                (area, experience_share(level, area), full)
            }),
        })
    }
}

/// The log's `Omen of Amelioration in your inventory has been consumed`.
fn is_omen_used(text: &str) -> bool {
    text.strip_prefix(OMEN)
        .is_some_and(|rest| rest.contains("has been consumed"))
}

/// A length of time in words: `45 s`, `12 min`, `2 h 5 min`, `38 h`.
pub fn duration(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round() as u64;
    match minutes {
        0 => format!("{} s", seconds.max(0.0).round()),
        1..60 => format!("{minutes} min"),
        // From ten hours on the minutes say nothing.
        600.. => format!("{} h", (seconds / 3600.0).round()),
        _ if minutes.is_multiple_of(60) => format!("{} h", minutes / 60),
        _ => format!("{} h {} min", minutes / 60, minutes % 60),
    }
}

/// Experience in short: `950`, `12.3k`, `4.6M`, `1.93B`.
pub fn short(experience: f64) -> String {
    match experience {
        x if x >= 1e9 => format!("{:.2}B", x / 1e9),
        x if x >= 1e6 => format!("{:.1}M", x / 1e6),
        x if x >= 1e3 => format!("{:.1}k", x / 1e3),
        x => format!("{x:.0}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client_log::parse_line;

    /// Feeds lines of `HH:MM:SS message`; area lines get the game's DEBUG.
    fn feed(road: &mut Road, lines: &[&str]) {
        for text in lines {
            let (time, message) = text.split_once(' ').unwrap();
            let line = format!("2026/12/25 {time} 1 a [INFO Client 1] {message}");
            let line = parse_line(&line).unwrap_or_else(|| panic!("not read: {line}"));
            road.apply(&line, Some("Hero"));
        }
    }

    /// Hero at level 92, `into` percent of the way.
    fn at(percent: u64) -> u64 {
        level_start(92) + level_size(92) * percent / 100
    }

    fn hero(road: &Road) -> &Walker {
        &road.walkers["Hero"]
    }

    #[test]
    fn the_table_grows_level_by_level() {
        assert!(LEVELS.windows(2).all(|w| w[0] < w[1]));
        // What a level takes grows as well: a digit mistyped would show.
        let sizes: Vec<u64> = (1..MAX_LEVEL).map(level_size).collect();
        assert!(sizes.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(level_size(99), 317_515_914);
        assert_eq!(level_size(100), 0);
        assert_eq!(level_start(100), 4_250_334_444);
    }

    #[test]
    fn a_death_is_told_with_its_place_and_cost() {
        let mut road = Road::default();
        feed(
            &mut road,
            &[
                "10:00:00 : Hero (Assassin) is now level 92",
                "10:00:10 Generating level 79 area \"MapOasis\" with seed 5",
                "10:00:12 [SCENE] Set Source [Oasis]",
                "10:00:13 [SCENE] Set Source [Something Else]",
                "10:05:00 : Pal has been slain.",
                "10:06:00 : <colour:ancestralblue>{Omen of Amelioration in your inventory has been consumed}",
                "10:06:00 : Hero has been slain.",
            ],
        );
        assert!(!road.moved_on(), "still on the ground");
        let deaths = road.take_deaths();
        assert_eq!(deaths.len(), 1, "a party member's isn't ours");
        let d = &deaths[0];
        assert_eq!((d.place(), d.area_level, d.level), ("Oasis", 79, Some(92)));
        assert_eq!((d.omen, d.lost), (true, death_loss(92, true)));
        assert_eq!(d.when.to_string(), "2026-12-25 10:06:00");
        assert!(road.take_deaths().is_empty(), "told once");
        feed(
            &mut road,
            &["10:07:00 Generating level 65 area \"HideoutFelled\" with seed 1"],
        );
        assert!(road.moved_on());
    }

    #[test]
    fn maps_time_and_experience_make_a_pace() {
        let mut road = Road::default();
        road.account("Hero", 92, at(10), 1);
        feed(
            &mut road,
            &[
                "10:00:00 Generating level 79 area \"MapOasis\" with seed 5",
                "10:10:00 Generating level 65 area \"HideoutFelled\" with seed 1",
                // Back into the same map: not another one.
                "10:12:00 Generating level 79 area \"MapOasis\" with seed 5",
                "10:14:00 Generating level 65 area \"HideoutFelled\" with seed 1",
                "10:16:00 Generating level 80 area \"MapOasis\" with seed 6",
                "10:30:00 Generating level 65 area \"HideoutFelled\" with seed 1",
            ],
        );
        road.account("Hero", 92, at(20), 2);
        let pace = hero(&road).pace().unwrap();
        assert_eq!((pace.secs, pace.maps), (1800, 2));
        let level = level_size(92) as f64;
        assert!((pace.per_hour / level - 0.2).abs() < 1e-6, "{pace:?}");
        assert_eq!(pace.maps_for(level_size(92) * 8 / 10), Some(16));
        // A death takes a tenth of the level: half an hour here.
        assert_eq!(duration(pace.seconds_for(death_loss(92, false))), "30 min");
        let softened = pace.seconds_for(death_loss(92, true));
        assert!((softened - 450.0).abs() < 1.0, "{softened}");
    }

    #[test]
    fn an_answer_that_hasnt_moved_loses_no_time() {
        let mut road = Road::default();
        road.account("Hero", 92, at(10), 1);
        feed(
            &mut road,
            &[
                "10:00:00 Generating level 79 area \"MapOasis\" with seed 5",
                "10:15:00 Generating level 79 area \"MapOasis\" with seed 6",
            ],
        );
        // GGG hasn't saved the character since.
        road.account("Hero", 92, at(10), 2);
        assert!(hero(&road).legs.is_empty());
        assert_eq!(hero(&road).reading.unwrap().asked, Some(2));
        feed(
            &mut road,
            &["10:30:00 Generating level 65 area \"HideoutFelled\" with seed 1"],
        );
        road.account("Hero", 92, at(16), 3);
        assert_eq!(hero(&road).legs[0].span.secs, 1800);
        assert_eq!(hero(&road).legs[0].span.maps, 2);
    }

    #[test]
    fn a_long_stay_in_the_hideout_or_away_isnt_play() {
        let mut road = Road::default();
        road.account("Hero", 92, at(10), 1);
        feed(
            &mut road,
            &[
                "10:00:00 Generating level 65 area \"HideoutFelled\" with seed 1",
                "10:20:00 : Trade accepted.",
                "10:40:00 Generating level 79 area \"MapOasis\" with seed 5",
                "10:45:00 : AFK mode is now ON. Autoreply \"x\"",
                "11:15:00 : AFK mode is now OFF.",
                "11:20:00 Generating level 65 area \"HideoutFelled\" with seed 1",
                // Out of the game until the next login.
                "11:21:00 Abnormal disconnect: Disconnected from server.",
                "11:50:00 Connected to dal.login.pathofexile2.com in 47ms.",
            ],
        );
        // 5 of the hideout's 40 minutes, 5 + 5 in the map, 1 after it.
        assert_eq!(hero(&road).pending.secs, 16 * 60);
    }

    #[test]
    fn a_death_is_added_back_and_told_apart_by_the_omen() {
        let mut road = Road::default();
        road.account("Hero", 92, at(50), 1);
        // As Ches's log had it on 2026-12-25: the omen's line, then the
        // death's, in the same second.
        feed(
            &mut road,
            &[
                "20:20:00 Generating level 80 area \"MapOasis\" with seed 5",
                "20:36:43 : <colour:ancestralblue>{Omen of Amelioration in your inventory has been consumed}",
                "20:36:43 : Hero has been slain.",
            ],
        );
        assert_eq!(road.take_reminder(), Some(Reminder::Used));
        assert_eq!(road.take_reminder(), None, "once");
        assert_eq!(hero(&road).omen, Omen::Used);
        assert_eq!(hero(&road).pending.lost, death_loss(92, true));
        assert_eq!(road.session.softened, 1);

        feed(&mut road, &["20:50:00 : Hero has been slain."]);
        assert_eq!(road.take_reminder(), Some(Reminder::Missed));
        assert_eq!(hero(&road).omen, Omen::Missed);
        let lost = death_loss(92, true) + death_loss(92, false);
        assert_eq!(hero(&road).pending.lost, lost);

        // 12.5% lost and 4% up on where it was: 16.5% gained.
        road.account("Hero", 92, at(54), 2);
        let leg = &hero(&road).legs[0];
        let gained = leg.gained as f64 / level_size(92) as f64;
        assert!((gained - 0.165).abs() < 1e-6, "{gained}");
    }

    #[test]
    fn a_death_never_takes_more_than_the_level_has() {
        let mut road = Road::default();
        road.account("Hero", 92, at(3), 1);
        feed(
            &mut road,
            &[
                "10:00:00 Generating level 80 area \"MapOasis\" with seed 5",
                "10:10:00 : Hero has been slain.",
            ],
        );
        road.account("Hero", 92, level_start(92), 2);
        let leg = &hero(&road).legs[0];
        assert_eq!(leg.span.lost, at(3) - level_start(92));
        assert_eq!(leg.gained, 0);
    }

    #[test]
    fn other_players_and_the_campaign_cost_nothing() {
        let mut road = Road::default();
        road.account("Hero", 92, at(50), 1);
        feed(
            &mut road,
            &[
                "10:00:00 Generating level 80 area \"MapOasis\" with seed 5",
                "10:01:00 : Pal has been slain.",
                "10:02:00 Generating level 38 area \"G3_10_Airlock\" with seed 7",
                "10:03:00 : Hero has been slain.",
            ],
        );
        assert_eq!(hero(&road).pending.lost, 0);
        assert_eq!(hero(&road).pending.deaths, 1);
        // The start's reminder was the only one.
        assert_eq!(road.take_reminder(), Some(Reminder::Start));
    }

    #[test]
    fn the_start_reminds_once_a_login_unless_one_is_ready() {
        let mut road = Road::default();
        road.account("Hero", 92, at(50), 1);
        let hideout = "Generating level 65 area \"HideoutFelled\" with seed 1";
        let login = "Connected to dal.login.pathofexile2.com in 47ms.";
        feed(&mut road, &[&format!("10:00:00 {hideout}")]);
        assert_eq!(road.take_reminder(), Some(Reminder::Start));
        feed(&mut road, &[&format!("10:05:00 {hideout}")]);
        assert_eq!(road.take_reminder(), None);
        road.set_omen("Hero", true);
        feed(
            &mut road,
            &[&format!("10:06:00 {login}"), &format!("10:07:00 {hideout}")],
        );
        assert_eq!(road.take_reminder(), None, "one is ready");
        // Below the endgame there is nothing to lose.
        let mut road = Road::default();
        road.account("Hero", 40, level_start(40), 1);
        feed(&mut road, &[&format!("10:00:00 {hideout}")]);
        assert_eq!(road.take_reminder(), None);
    }

    #[test]
    fn level_ups_alone_give_a_pace() {
        let mut road = Road::default();
        feed(
            &mut road,
            &[
                "10:00:00 Generating level 79 area \"MapOasis\" with seed 5",
                "10:01:00 : Hero (Assassin) is now level 90",
                "10:21:00 Generating level 79 area \"MapOasis\" with seed 6",
                "10:41:00 : Hero (Assassin) is now level 91",
            ],
        );
        let pace = hero(&road).pace().unwrap();
        assert_eq!(pace.secs, 40 * 60);
        assert!((pace.per_hour - level_size(90) as f64 * 1.5).abs() < 1.0);
        // GGG's answer from before the level-up changes nothing.
        road.account("Hero", 90, level_start(90) + 5, 9);
        assert_eq!(hero(&road).reading.unwrap().level, 91);
        assert_eq!(hero(&road).legs.len(), 1);
    }

    #[test]
    fn an_answer_that_makes_no_sense_is_dropped() {
        let mut road = Road::default();
        // The fixture's character: level 91 with 1 experience.
        road.account("Hero", 91, 1, 1);
        road.account("Hero", 0, 0, 1);
        assert!(road.walkers.is_empty());
        road.account("Hero", 100, level_start(100), 1);
        assert_eq!(hero(&road).reading.unwrap().level, 100);
    }

    #[test]
    fn a_fall_without_a_death_starts_afresh() {
        let mut road = Road::default();
        road.account("Hero", 92, at(50), 1);
        road.account("Hero", 92, at(40), 2);
        assert!(hero(&road).legs.is_empty());
        assert_eq!(hero(&road).reading.unwrap().experience, at(40));
    }

    #[test]
    fn a_map_is_one_run_through_its_portals_and_parts() {
        let mut road = Road::default();
        feed(
            &mut road,
            &[
                "10:00:00 Generating level 79 area \"MapOasis\" with seed 5",
                "10:00:02 [SCENE] Set Source [Oasis]",
                "10:03:00 Generating level 65 area \"HideoutFelled\" with seed 1",
                "10:04:00 Generating level 79 area \"MapOasis\" with seed 5",
                "10:05:00 : Hero has been slain.",
                "10:05:10 Generating level 79 area \"ExpeditionSubArea_Boss\" with seed 9",
                "10:05:12 [SCENE] Set Source [Below]",
                "10:06:10 Generating level 65 area \"HideoutFelled\" with seed 1",
            ],
        );
        assert_eq!(road.run(), None, "in the hideout");
        let runs = road.take_runs();
        assert_eq!(runs.len(), 1);
        let run = &runs[0];
        assert_eq!((run.place(), run.secs, run.deaths), ("Oasis", 310, 1));
        assert_eq!(run.when.to_string(), "2026-12-25 10:00:00");
        assert_eq!(run.character, "Hero");
        assert!(road.take_runs().is_empty(), "nothing new");
        // Another of the same map.
        feed(
            &mut road,
            &["10:10:00 Generating level 79 area \"MapOasis\" with seed 6"],
        );
        assert_eq!(road.run().unwrap().seed, Some(6));
        assert_eq!(road.take_runs().len(), 1);
    }

    #[test]
    fn a_long_log_loses_no_run() {
        let mut road = Road::default();
        let lines: Vec<String> = (0..40)
            .map(|n| format!("10:{n:02}:00 Generating level 79 area \"MapOasis\" with seed {n}"))
            .collect();
        feed(
            &mut road,
            &lines.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        let runs = road.take_runs();
        assert_eq!(runs.len(), 40);
        assert!(runs[..39].iter().all(|r| r.secs == 60));
        assert!(runs.windows(2).all(|w| w[0].when < w[1].when));
    }

    #[test]
    fn experience_is_shared_by_time_and_only_over_a_few_maps() {
        let mut road = Road::default();
        road.account("Hero", 92, at(10), 1);
        feed(
            &mut road,
            &[
                "10:00:00 Generating level 79 area \"MapOasis\" with seed 5",
                "10:10:00 Generating level 79 area \"MapBog\" with seed 6",
                "10:15:00 Generating level 65 area \"HideoutFelled\" with seed 1",
            ],
        );
        // Not moved yet: what it covers waits for one that has.
        road.account("Hero", 92, at(10), 2);
        assert!(road.take_runs().iter().all(|r| r.measured == 0));
        road.account("Hero", 92, at(16), 3);
        let shares: Vec<(i64, i64)> = road
            .take_runs()
            .iter()
            .map(|r| {
                let percent = r.gained / level_size(92) as f64 * 100.0;
                (r.measured, percent.round() as i64)
            })
            .collect();
        assert_eq!(shares, [(600, 4), (300, 2)]);

        // Four more maps before the next: none of them is told apart.
        let lines: Vec<String> = (0..5)
            .map(|n| format!("11:{n}0:00 Generating level 79 area \"MapOasis\" with seed 1{n}"))
            .collect();
        feed(
            &mut road,
            &lines.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        road.account("Hero", 92, at(30), 4);
        assert!(road.take_runs().iter().skip(2).all(|r| r.measured == 0));
        // And their time isn't held against the leg after.
        feed(
            &mut road,
            &["11:50:00 Generating level 65 area \"HideoutFelled\" with seed 1"],
        );
        road.account("Hero", 92, at(32), 5);
        let runs = road.take_runs();
        assert_eq!((runs.len(), runs[0].measured), (1, 600));
    }

    #[test]
    fn a_log_read_again_counts_nothing_twice() {
        let lines = [
            "10:00:00 Generating level 79 area \"MapOasis\" with seed 5",
            "10:30:00 : Hero has been slain.",
            "13:00:00 Generating level 79 area \"MapOasis\" with seed 6",
        ];
        let mut road = Road::default();
        road.account("Hero", 92, at(50), 1);
        feed(&mut road, &lines);
        let once = road.clone();
        feed(&mut road, &lines);
        // An area's line read again is a move like any (the last line has
        // the clock's own time): it counts nothing.
        road.moves = once.moves;
        assert_eq!(road, once);
    }

    #[test]
    fn the_view_has_what_the_window_shows() {
        let mut road = Road::default();
        assert_eq!(road.view("Hero"), None);
        road.account("Hero", 92, at(10), 1);
        assert_eq!(road.view("Hero").unwrap().pace, None);
        feed(
            &mut road,
            &[
                "10:00:00 Generating level 79 area \"MapOasis\" with seed 5",
                "10:30:00 Generating level 79 area \"MapOasis\" with seed 6",
            ],
        );
        road.account("Hero", 92, at(20), 77);
        let v = road.view("Hero").unwrap();
        assert_eq!((v.level, v.asked, v.maps_left), (92, Some(77), Some(16)));
        assert!((v.percent.unwrap() - 20.0).abs() < 1e-3);
        assert!((v.seconds_left.unwrap() - 4.0 * 3600.0).abs() < 1.0);
        let [bare, softened] = v.death_seconds.unwrap();
        assert!((bare - 1800.0).abs() < 1.0 && (softened - 450.0).abs() < 1.0);
        let (area, share, full) = v.area.unwrap();
        assert_eq!((area, full), (79, 84));
        assert!((0.5..0.8).contains(&share), "{share}");
        // Arrived.
        road.account("Hero", 100, level_start(100), 78);
        let v = road.view("Hero").unwrap();
        assert_eq!((v.percent, v.pace, v.road_percent), (None, None, 100.0));
    }

    #[test]
    fn a_level_too_low_gives_little() {
        assert_eq!(experience_share(92, 84), 1.0);
        let low = experience_share(95, 79);
        assert!((0.2..0.35).contains(&low), "{low}");
        assert!(experience_share(95, 82) > low);
    }

    #[test]
    fn times_and_numbers_read_short() {
        assert_eq!(duration(20.0), "20 s");
        assert_eq!(duration(45.0 * 60.0), "45 min");
        assert_eq!(duration(7200.0), "2 h");
        assert_eq!(duration(7500.0), "2 h 5 min");
        assert_eq!(duration(38.2 * 3600.0), "38 h");
        assert_eq!(short(187_372_170.0), "187.4M");
        assert_eq!(short(4_250_334_444.0), "4.25B");
    }
}
