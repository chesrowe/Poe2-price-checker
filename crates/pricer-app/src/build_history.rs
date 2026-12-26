//! The build history's files and numbers: each character's builds as they
//! were imported (`pricer_core::build_history` says what counts as a
//! change), and Path of Building working out how strong each was.
//!
//! In the cache's `build-history`, a folder a character (by the hash PoB
//! names a character by, so it follows them when the build's file is
//! renamed): `history.json`, the entries and their numbers, and each
//! entry's build whole as `<unix seconds>.xml.gz`, about 10 KB. Nothing is
//! ever deleted: a season of daily changes is a few MB, and a build gone
//! can't be had again. The player's own build files are only read.
//!
//! The import only keeps the build, which takes no time. The numbers are
//! worked out by [`Worker`] while the History tab is open: a skill rotation
//! takes PoB ten seconds and more a build, and 1 GB beside the game.

// The overlay uses all of it, the command line some.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use pricer_core::Config;
use pricer_core::build_compare::{Row, rows};
use pricer_core::build_history::{
    Change, Entry, Facts, History, Measure, Ruler, changes, day_and_time, facts, gist,
    settings_text, with_settings_of,
};
use pricer_core::rotation::{Enemy, Rotation};

use crate::pob_calc::{Calc, files};

/// The app's own version, in the numbers' [`Ruler`].
const APP: &str = env!("CARGO_PKG_VERSION");

fn folder(cache_dir: &Path, character: &str) -> PathBuf {
    cache_dir.join("build-history").join(character)
}

fn text_file(dir: &Path, at: u64) -> PathBuf {
    dir.join(format!("{at}.xml.gz"))
}

/// One reader or writer at a time: an import can end while the numbers of
/// another entry are being written, and each writes the whole list.
fn lock() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An entry's build, as it was imported.
pub fn text(cache_dir: &Path, character: &str, at: u64) -> Result<String> {
    read_text(&folder(cache_dir, character), at)
}

fn read_text(dir: &Path, at: u64) -> Result<String> {
    let path = text_file(dir, at);
    let file = std::fs::File::open(&path).with_context(|| format!("reading {}", path.display()))?;
    let mut text = String::new();
    flate2::read::GzDecoder::new(file)
        .read_to_string(&mut text)
        .with_context(|| format!("reading {}", path.display()))?;
    Ok(text)
}

/// A character's history (empty: none yet).
pub fn load(cache_dir: &Path, character: &str) -> History {
    let _one = lock();
    read(&folder(cache_dir, character))
}

/// The list as kept, with any build it doesn't have added again: the builds
/// are what can't be had again, the list is made from them. So a damaged
/// list costs only the numbers, which are worked out anew.
fn read(dir: &Path) -> History {
    let list = dir.join("history.json");
    let mut history = match std::fs::read(&list) {
        Err(_) => History::default(),
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "the build history's list is damaged; made anew");
            let _ = files::set_aside(&list, "damaged");
            History::default()
        }),
    };
    let mut lost: Vec<u64> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| {
            f.file_name()
                .to_str()?
                .strip_suffix(".xml.gz")?
                .parse()
                .ok()
        })
        .filter(|at| !history.entries.iter().any(|e| e.at == *at))
        .collect();
    lost.sort_unstable();
    for at in lost {
        match read_text(dir, at).and_then(|t| Ok(facts(&t)?)) {
            Ok(f) => put_in(dir, &mut history, at, &f),
            Err(e) => tracing::warn!(error = format!("{e:#}"), at, "a kept build can't be read"),
        }
    }
    history
}

fn write(dir: &Path, history: &History) -> Result<()> {
    files::write_replacing(
        &dir.join("history.json"),
        &serde_json::to_string_pretty(history)?,
    )
}

/// Puts the build `f` of `at` in its place in the list, and says again what
/// changed in it and in the one after it.
fn put_in(dir: &Path, history: &mut History, at: u64, f: &Facts) {
    let place = history.entries.partition_point(|e| e.at < at);
    let told = |a: &Facts, b: &Facts| gist(&changes(a, b));
    let of = |e: &Entry| facts(&read_text(dir, e.at).ok()?).ok();
    let before = place.checked_sub(1).and_then(|i| of(&history.entries[i]));
    if let Some(next) = history.entries.get(place).and_then(of) {
        history.entries[place].changed = told(f, &next);
    }
    history.entries.insert(
        place,
        Entry {
            at,
            level: f.level,
            ascendancy: f.ascendancy.clone(),
            league: f.league.clone(),
            changed: before.map(|b| told(&b, f)).unwrap_or_default(),
            toughness: f.toughness,
            measures: BTreeMap::new(),
        },
    );
}

/// Keeps the build `xml` of the character `name` (empty: not known) as it
/// was at `at` (unix seconds), unless the character is the same as in the
/// entry before. True when it was kept.
pub fn record(cache_dir: &Path, name: &str, xml: &str, at: u64) -> Result<bool> {
    let f = facts(xml)?;
    let character = f
        .character
        .as_deref()
        .context("the build doesn't say whose it is")?;
    // It names a folder: only what a hash looks like.
    if character.is_empty() || !character.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("the build names its character oddly: {character:?}");
    }
    let dir = folder(cache_dir, character);
    let _one = lock();
    let mut history = read(&dir);
    let place = history.entries.partition_point(|e| e.at <= at);
    if let Some(before) = place.checked_sub(1).map(|i| history.entries[i].at) {
        // The same second is the same import; one that can't be read is
        // taken as another build, so that nothing is missed.
        let same = before == at
            || read_text(&dir, before)
                .ok()
                .and_then(|t| facts(&t).ok())
                .is_some_and(|b| b.same(&f));
        if same {
            return Ok(false);
        }
    }
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    packed.write_all(xml.as_bytes())?;
    crate::config_file::write_atomically(&text_file(&dir, at), &packed.finish()?)?;
    put_in(&dir, &mut history, at, &f);
    if !name.is_empty() {
        history.name = name.to_owned();
    }
    write(&dir, &history)?;
    Ok(true)
}

/// Keeps the numbers worked out for an entry; the list as it then is.
fn keep(cache_dir: &Path, character: &str, ruler: &Ruler, at: u64, m: Measure) -> Result<History> {
    let dir = folder(cache_dir, character);
    let _one = lock();
    let mut history = read(&dir);
    ruler.settle(&mut history, at, m);
    write(&dir, &history)?;
    Ok(history)
}

/// `at` by the player's clock (with that date's own summer time).
pub fn local(at: u64) -> i64 {
    let utc = i64::try_from(at).unwrap_or(0);
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows::Win32::System::Time::{
            FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
        };
        // Windows counts 100 ns from 1601.
        const TICKS: i64 = 10_000_000;
        const TO_1970: i64 = 11_644_473_600;
        let ticks = (utc + TO_1970) * TICKS;
        let file = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let (mut there, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        let mut out = FILETIME::default();
        // SAFETY: each is given a valid struct to read and one to write,
        // and keeps neither.
        let moved = unsafe {
            FileTimeToSystemTime(&raw const file, &raw mut there)
                .and_then(|()| {
                    SystemTimeToTzSpecificLocalTime(None, &raw const there, &raw mut here)
                })
                .and_then(|()| SystemTimeToFileTime(&raw const here, &raw mut out))
        };
        if moved.is_ok() {
            let ticks = i64::from(out.dwHighDateTime) << 32 | i64::from(out.dwLowDateTime);
            return ticks / TICKS - TO_1970;
        }
    }
    utc
}

fn day(at: u64) -> i64 {
    day_and_time(local(at)).0
}

/// Whose history to work on, and how its numbers are counted.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub cache_dir: PathBuf,
    /// The character, by PoB's hash.
    pub character: String,
    /// The build in use: its rotations and settings are today's.
    pub build: PathBuf,
    /// The skill PoB's numbers are for (`pob_skill`).
    pub skill: String,
    /// What the damage is of: a rotation's name, or [`MAIN_SKILL`]. None:
    /// the app picks ([`choose`]).
    pub damage_of: Option<String>,
    /// Numbers worked out are written (not in a trial run on the player's
    /// own files).
    pub keep: bool,
}

/// What the damage is of when it's no rotation's: the main skill alone.
/// (Not a name anyone gives a rotation; the config has it too.)
pub const MAIN_SKILL: &str = "main skill";

/// The rotation the damage is told by when none was picked: a boss fight's
/// before any other, and the one picked in the Skill rotation window before
/// the rest. Ches judges damage by bosses (2026-12-24: packs die in a second
/// as it is), and a mapping rotation's number says little of a build.
fn choose(rotations: &[Rotation]) -> Option<&Rotation> {
    rotations
        .iter()
        .find(|r| matches!(r.enemy, Some(Enemy::Boss | Enemy::Pinnacle)))
        .or(rotations.first())
}

/// What the numbers are worked out with now: the ruler, the rotation, and
/// the names to pick another by.
struct Now {
    ruler: Ruler,
    rotation: Option<Rotation>,
    /// The build in use, for its settings.
    build: String,
    names: Vec<String>,
}

fn now(ask: &Ask) -> Result<Now> {
    let kept = crate::rotation::read_kept(&crate::rotation::store(&ask.cache_dir));
    let rotations = kept.with_steps(&crate::rotation::build_key(&ask.build));
    let names: Vec<String> = rotations.iter().map(Rotation::shown_name).collect();
    let rotation = match ask.damage_of.as_deref() {
        Some(MAIN_SKILL) => None,
        // One renamed or removed since it was picked: as if none was.
        Some(name) => rotations
            .iter()
            .find(|r| r.shown_name() == name)
            .or_else(|| choose(&rotations)),
        None => choose(&rotations),
    }
    .cloned();
    let build = std::fs::read_to_string(&ask.build)
        .with_context(|| format!("reading {}", ask.build.display()))?;
    let pob = crate::pob_calc::resolve(&ask.cache_dir)?;
    let steps = serde_json::to_string(&rotation)?;
    // Everything the numbers hang on besides the build and the app. The
    // copy's folder is named by PoB's version.
    let mut by = sha1::Sha1::default();
    for part in [
        &pob.to_string_lossy(),
        crate::pob_calc::patches_off().as_str(),
        ask.skill.as_str(),
        settings_text(&build),
        steps.as_str(),
    ] {
        use sha1::Digest;
        by.update(part.as_bytes());
        by.update([0]);
    }
    let by: String = {
        use sha1::Digest;
        by.finalize().iter().map(|b| format!("{b:02x}")).collect()
    };
    Ok(Now {
        ruler: Ruler {
            damage_of: rotation
                .as_ref()
                .map_or_else(|| MAIN_SKILL.to_owned(), Rotation::shown_name),
            by,
            app: APP.to_owned(),
        },
        rotation,
        build,
        names,
    })
}

/// A PoB of this module's own: the windows' would lose the plan's undo
/// steps with another build loaded in it. At a low priority, as nobody
/// waits for a chart while playing.
fn start(ask: &Ask) -> Result<Calc> {
    let dir = crate::pob_calc::resolve(&ask.cache_dir)?;
    let mut calc = Calc::start_with(&dir, &ask.cache_dir.join("pob-calc"), true)?;
    calc.scratch();
    calc.copy_of(&ask.build);
    Ok(calc)
}

/// Loads an entry's build, under today's settings.
fn load_entry(
    calc: &mut Calc,
    ask: &Ask,
    now: &Now,
    at: u64,
) -> Result<pricer_core::pob::CalcBuild> {
    let xml = with_settings_of(&text(&ask.cache_dir, &ask.character, at)?, &now.build);
    let dir = tempfile::Builder::new()
        .prefix("poe2-pricer-history-")
        .tempdir()
        .context("making a scratch folder")?;
    let copy = dir.path().join("build.xml");
    std::fs::write(&copy, xml).with_context(|| format!("writing {}", copy.display()))?;
    calc.reload(&copy).cloned()
}

/// Works out one entry's numbers.
fn measure(calc: &mut Calc, ask: &Ask, now: &Now, at: u64) -> Result<Measure> {
    let build = load_entry(calc, ask, now, at)?;
    let main = build.skill_named(&ask.skill);
    let mut m = Measure {
        by: now.ruler.by.clone(),
        app: now.ruler.app.clone(),
        ..Measure::default()
    };
    let stats = calc.stat_values(main)?;
    m.toughness = stats
        .iter()
        .find(|s| s.key.starts_with("player|TotalEHP|"))
        .and_then(|s| s.value);
    match &now.rotation {
        Some(rotation) => {
            let worked = calc.work_rotation(&build, rotation, main)?;
            match worked.result {
                Some(r) => m.damage = Some(r.pack_dps),
                None => m.problem = Some(worked.problem.unwrap_or_else(|| "no result".into())),
            }
        }
        None => {
            // The build as loaded has its own main skill's.
            let (build, _) = calc.output(&[], false, main)?;
            m.damage = build.dps;
            if m.damage.is_none() {
                m.problem = Some("its main skill deals no damage".into());
            }
        }
    }
    Ok(m)
}

/// Two entries side by side.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Compared {
    pub from: u64,
    pub to: u64,
    pub changes: Vec<Change>,
    /// The passives' names, by id: `None` until Path of Building told them.
    pub names: Option<BTreeMap<u32, String>>,
    #[serde(skip)]
    pub stats: Option<Result<Stats, String>>,
}

/// Every stat of the character's sheet that differs.
#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    pub rows: Vec<Row>,
    pub unchanged: usize,
    /// The skill the damage among them is of, on each side.
    pub skills: [Option<String>; 2],
}

/// What changed, from the two builds alone: at once.
fn compare(ask: &Ask, from: u64, to: u64) -> Result<Compared> {
    let read = |at| anyhow::Ok(facts(&text(&ask.cache_dir, &ask.character, at)?)?);
    Ok(Compared {
        from,
        to,
        changes: changes(&read(from)?, &read(to)?),
        names: None,
        stats: None,
    })
}

/// The rest of it, by Path of Building: some seconds.
fn compare_stats(calc: &mut Calc, ask: &Ask, now: &Now, c: &mut Compared) -> Result<Stats> {
    let mut names = BTreeMap::new();
    let mut side = |calc: &mut Calc, at| -> Result<_> {
        let build = load_entry(calc, ask, now, at)?;
        let stats = calc.stat_values(build.skill_named(&ask.skill))?;
        // Both sides': a respec can leave an ascendancy the other build's
        // tree doesn't have.
        let tree = calc.tree()?;
        names.extend(tree.nodes.into_iter().map(|n| (n.id, n.name)));
        let skill = build
            .skill_named(&ask.skill)
            .map(|_| ask.skill.as_str())
            .or(build.main_name())
            .map(str::to_owned);
        Ok((stats, skill))
    };
    let (before, skill_before) = side(calc, c.from)?;
    let (after, skill_after) = side(calc, c.to)?;
    c.names = Some(names);
    let (rows, unchanged) = rows(&before, &after);
    Ok(Stats {
        rows,
        unchanged,
        skills: [skill_before, skill_after],
    })
}

/// The memory (MB) that must be left for another Path of Building: it takes
/// about 1 GB beside the game (as the rankings' helper wants).
const NEEDS_MB: u64 = 2560;

/// How long PoB is kept with nothing to do: starting it takes seconds, and
/// it holds its 1 GB.
const IDLE: Duration = Duration::from_secs(45);

/// How often the files are looked at again: an import, or a rotation
/// changed, while the tab is open.
const LOOK: Duration = Duration::from_secs(3);

/// How long after Path of Building failed to start it is tried again.
const RETRY: Duration = Duration::from_secs(120);

/// What the tab shows.
#[derive(Debug, Clone, Default)]
pub struct Shown {
    /// The ask it is of; another one's is not to be shown.
    pub of: Option<Ask>,
    pub history: History,
    pub ruler: Ruler,
    /// The build's rotations, to pick the damage by.
    pub rotations: Vec<String>,
    /// Entries whose numbers aren't today's yet.
    pub left: usize,
    /// Why no more are being worked out.
    pub waiting: Option<String>,
    pub compared: Option<Result<Compared, String>>,
}

#[derive(Default)]
struct State {
    ask: Option<Ask>,
    compare: Option<(u64, u64)>,
    /// The comparison `shown.compared` answers.
    compared: Option<(u64, u64)>,
    shown: Shown,
    stop: bool,
}

/// Works out the history on a thread of its own, while it is shown.
pub struct Worker {
    state: Arc<(Mutex<State>, Condvar)>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        locked(&self.state).stop = true;
        self.state.1.notify_all();
    }
}

fn locked(state: &(Mutex<State>, Condvar)) -> MutexGuard<'_, State> {
    state.0.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Worker {
    /// `wake`: called when there is something new to show.
    pub fn new(wake: impl Fn() + Send + 'static) -> Worker {
        let state = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let theirs = Arc::clone(&state);
        let spawned = std::thread::Builder::new()
            .name("build-history".into())
            .spawn(move || work(&theirs, &wake));
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "the build history didn't start");
        }
        Worker { state }
    }

    /// What to work on, and which two to compare; `None` while the tab
    /// isn't shown.
    pub fn follow(&self, ask: Option<Ask>, compare: Option<(u64, u64)>) {
        let mut s = locked(&self.state);
        if s.ask == ask && s.compare == compare {
            return;
        }
        (s.ask, s.compare) = (ask, compare);
        drop(s);
        self.state.1.notify_all();
    }

    pub fn shown(&self) -> Shown {
        locked(&self.state).shown.clone()
    }

    /// Everything asked is done, or can't be.
    pub fn settled(&self) -> bool {
        let s = locked(&self.state);
        s.ask.is_none()
            || s.shown.of == s.ask
                && (s.shown.left == 0 || s.shown.waiting.is_some())
                && (s.compare.is_none()
                    || s.compared == s.compare
                        && !matches!(&s.shown.compared, Some(Ok(c)) if c.stats.is_none()))
    }
}

/// The worker's thread.
fn work(state: &(Mutex<State>, Condvar), wake: &dyn Fn()) {
    let mut calc: Option<Calc> = None;
    let mut failed: Option<(Instant, String)> = None;
    let mut used = Instant::now();
    let mut died = None;
    loop {
        let (ask, compare_now) = {
            let s = locked(state);
            if s.stop {
                return;
            }
            let compare = s.compare.filter(|_| {
                s.compared != s.compare
                    || matches!(&s.shown.compared, Some(Ok(c)) if c.stats.is_none())
            });
            (s.ask.clone(), compare)
        };
        if calc.is_some() && used.elapsed() > IDLE {
            calc = None;
        }
        let worked = match &ask {
            Some(ask) => {
                let step = Step {
                    state,
                    wake,
                    ask,
                    compare: compare_now,
                };
                step.run(&mut calc, &mut failed, &mut died)
            }
            None => false,
        };
        if worked {
            used = Instant::now();
            continue;
        }
        let s = locked(state);
        // Asked meanwhile: no wait.
        if s.stop || s.ask != ask {
            continue;
        }
        let _ = state.1.wait_timeout(s, LOOK);
    }
}

/// One thing done for an ask.
struct Step<'a> {
    state: &'a (Mutex<State>, Condvar),
    wake: &'a dyn Fn(),
    ask: &'a Ask,
    compare: Option<(u64, u64)>,
}

impl Step<'_> {
    /// Changes what is shown, if this is still what is asked for.
    fn show(&self, change: impl FnOnce(&mut State)) {
        let mut s = locked(self.state);
        if s.ask.as_ref() == Some(self.ask) {
            change(&mut s);
            drop(s);
            (self.wake)();
        }
    }

    /// True when something was worked out, and there may be more. `died`:
    /// the entry PoB last ended on.
    fn run(
        &self,
        calc: &mut Option<Calc>,
        failed: &mut Option<(Instant, String)>,
        died: &mut Option<u64>,
    ) -> bool {
        let ask = self.ask;
        let now = match now(ask) {
            Ok(now) => now,
            Err(e) => {
                let history = load(&ask.cache_dir, &ask.character);
                self.show(|s| {
                    s.shown = Shown {
                        of: Some(ask.clone()),
                        left: history.entries.len(),
                        history,
                        waiting: Some(format!("{e:#}")),
                        ..Shown::default()
                    };
                });
                return false;
            }
        };
        // A trial run's numbers are only in what is shown.
        let history = {
            let s = locked(self.state);
            let ours = !ask.keep && s.shown.of.as_ref() == Some(ask);
            ours.then(|| s.shown.history.clone())
        }
        .unwrap_or_else(|| load(&ask.cache_dir, &ask.character));
        let next = now.ruler.next(&history, day);
        self.publish(&now, &history, None);
        if self.compare.is_none() && next.is_none() {
            return false;
        }
        // What changed is told before Path of Building starts.
        let mut compared = None;
        if let Some((from, to)) = self.compare {
            match compare(ask, from, to) {
                Ok(c) => {
                    compared = Some(c.clone());
                    self.compared((from, to), Ok(c));
                }
                Err(e) => {
                    self.compared((from, to), Err(format!("{e:#}")));
                    return true;
                }
            }
        }
        if calc.as_mut().is_none_or(|c| !c.alive()) {
            *calc = None;
            let started = match failed {
                Some((at, why)) if at.elapsed() < RETRY => Err(why.clone()),
                _ => self.start(calc),
            };
            if let Err(why) = started {
                if failed.as_ref().is_none_or(|(at, _)| at.elapsed() >= RETRY) {
                    *failed = Some((Instant::now(), why.clone()));
                }
                if let Some(mut c) = compared {
                    c.stats = Some(Err(why.clone()));
                    self.compared((c.from, c.to), Ok(c));
                }
                self.publish(&now, &history, Some(why));
                return false;
            }
            *failed = None;
        }
        let Some(calc) = calc.as_mut() else {
            return false;
        };
        // The comparison goes first: somebody is waiting for it.
        if let Some(mut c) = compared {
            let stats = compare_stats(calc, ask, &now, &mut c).map_err(|e| format!("{e:#}"));
            c.stats = Some(stats);
            self.compared((c.from, c.to), Ok(c));
            return true;
        }
        let Some(at) = next else { return true };
        let measured = measure(calc, ask, &now, at);
        // PoB gone in the middle of it is more likely the PC short of
        // memory than this build: tried once more, later.
        if let Err(e) = &measured
            && !calc.alive()
            && *died != Some(at)
        {
            *died = Some(at);
            let why = format!("{e:#}");
            *failed = Some((Instant::now(), why.clone()));
            self.publish(&now, &history, Some(why));
            return false;
        }
        let m = measured.unwrap_or_else(|e| {
            tracing::warn!(error = format!("{e:#}"), at, "a kept build's numbers");
            // Kept as its answer: tried again at every look, one build PoB
            // can't take would hold up all the others.
            Measure {
                by: now.ruler.by.clone(),
                app: now.ruler.app.clone(),
                problem: Some(format!("{e:#}")),
                ..Measure::default()
            }
        });
        let history = if ask.keep {
            match keep(&ask.cache_dir, &ask.character, &now.ruler, at, m) {
                Ok(h) => h,
                Err(e) => {
                    // Not worked out over and over with nowhere to go.
                    self.publish(&now, &history, Some(format!("{e:#}")));
                    return false;
                }
            }
        } else {
            let mut h = history;
            now.ruler.settle(&mut h, at, m);
            h
        };
        self.publish(&now, &history, None);
        true
    }

    fn start(&self, calc: &mut Option<Calc>) -> Result<(), String> {
        if crate::free_memory::left_mb().is_some_and(|mb| mb < NEEDS_MB) {
            return Err(
                "The PC is short of memory right now; it goes on when there is room.".into(),
            );
        }
        *calc = Some(start(self.ask).map_err(|e| format!("{e:#}"))?);
        Ok(())
    }

    fn publish(&self, now: &Now, history: &History, waiting: Option<String>) {
        let left = history
            .entries
            .iter()
            .filter(|e| !now.ruler.fits(e))
            .count();
        self.show(|s| {
            let compared = s.shown.compared.take();
            s.shown = Shown {
                of: Some(self.ask.clone()),
                history: history.clone(),
                ruler: now.ruler.clone(),
                rotations: now.names.clone(),
                left,
                waiting,
                compared,
            };
        });
    }

    fn compared(&self, of: (u64, u64), c: Result<Compared, String>) {
        self.show(|s| {
            // Another two were clicked meanwhile.
            if s.compare == Some(of) {
                s.compared = Some(of);
                s.shown.compared = Some(c);
            }
        });
    }
}

pub struct Request {
    pub config: Config,
    pub cache_dir: PathBuf,
    /// The build whose character's history it is.
    pub file: Option<PathBuf>,
    /// Keep this build file in its character's history first.
    pub add: Option<PathBuf>,
    /// When that build was the character's (none: when its file was saved).
    pub at: Option<u64>,
    /// What the damage is of ([`Ask::damage_of`]).
    pub rotation: Option<String>,
    /// Work out the numbers that aren't today's.
    pub work: bool,
    /// Two entries, by their time, to compare.
    pub compare: Option<(u64, u64)>,
}

/// `poe2-pricer build-history`: for agents, as JSON.
pub fn run(req: Request) -> Result<()> {
    let build = crate::trader::build_path(req.file.as_deref())?;
    if let Some(add) = &req.add {
        let xml =
            std::fs::read_to_string(add).with_context(|| format!("reading {}", add.display()))?;
        let at = match req.at {
            Some(at) => at,
            None => std::fs::metadata(add)?
                .modified()?
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs(),
        };
        let kept = record(&req.cache_dir, "", &xml, at)?;
        eprintln!(
            "{}",
            if kept {
                "added"
            } else {
                "the same as the entry before it: not added"
            }
        );
    }
    let character = crate::pob::load(&build)?
        .character_hash
        .context("this build was never imported from a character")?;
    let ask = Ask {
        cache_dir: req.cache_dir,
        character,
        build,
        skill: req.config.pob_skill.clone(),
        damage_of: req.rotation,
        keep: true,
    };
    let now = now(&ask)?;
    let mut history = load(&ask.cache_dir, &ask.character);
    if let Some((from, to)) = req.compare {
        let mut c = compare(&ask, from, to)?;
        let stats = compare_stats(&mut start(&ask)?, &ask, &now, &mut c)?;
        // Only the names it is about: the tree has thousands.
        let wanted: Vec<u32> = c
            .changes
            .iter()
            .flat_map(|c| match c {
                Change::Passives { taken, refunded } => [taken.as_slice(), refunded].concat(),
                _ => Vec::new(),
            })
            .collect();
        if let Some(names) = &mut c.names {
            names.retain(|id, _| wanted.contains(id));
        }
        let rows: Vec<_> = stats
            .rows
            .iter()
            .map(|r| {
                serde_json::json!({ "stat": r.label, "before": r.before, "after": r.after,
                    "change": r.change, "good": r.good })
            })
            .collect();
        let out = serde_json::json!({ "compared": c, "skills": stats.skills, "stats": rows });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    if req.work {
        let mut calc = start(&ask)?;
        while let Some(at) = now.ruler.next(&history, day) {
            let m = measure(&mut calc, &ask, &now, at)?;
            history = keep(&ask.cache_dir, &ask.character, &now.ruler, at, m)?;
        }
    }
    let entries: Vec<_> = history
        .entries
        .iter()
        .map(|e| {
            let m = e.measures.get(&now.ruler.damage_of);
            let (_, date, time) = day_and_time(local(e.at));
            serde_json::json!({
                "at": e.at, "date": format!("{date} {time}"), "level": e.level,
                "changed": e.changed, "damage": m.and_then(|m| m.damage),
                "toughness": m.and_then(|m| m.toughness).or(e.toughness),
                "problem": m.and_then(|m| m.problem.clone()),
                "todays": now.ruler.fits(e),
            })
        })
        .collect();
    let out = serde_json::json!({
        "character": history.name, "damage_of": now.ruler.damage_of,
        "rotations": now.names, "entries": entries,
    });
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "5fe31b26242a06e1c8bb51ec3dcf446354f0099f";

    /// The fixture build, imported from a character, with changes.
    fn build(changes: &[(&str, &str)]) -> String {
        let mut xml = include_str!("../../../fixtures/pob/build.xml").replace(
            "<Import exportParty=\"false\"/>",
            &format!("<Import exportParty=\"false\" lastCharacterHash=\"{HASH}\"/>"),
        );
        for (from, to) in changes {
            assert!(xml.contains(from), "{from}");
            xml = xml.replace(from, to);
        }
        xml
    }

    const LEVEL: (&str, &str) = ("level=\"90\"", "level=\"91\"");
    const LIFE: (&str, &str) = ("+60 to maximum Life", "+80 to maximum Life");

    #[test]
    fn an_import_is_kept_when_the_character_changed() {
        let cache = tempfile::tempdir().unwrap();
        let c = cache.path();
        assert!(load(c, HASH).entries.is_empty());
        assert!(record(c, "Hero", &build(&[]), 1000).unwrap());
        // Every fifteen minutes the same: once is enough.
        assert!(!record(c, "Hero", &build(&[]), 1900).unwrap());
        assert!(record(c, "Hero", &build(&[LEVEL]), 2800).unwrap());
        // One from before, put in where it belongs.
        assert!(record(c, "", &build(&[LIFE]), 2000).unwrap());
        let h = load(c, HASH);
        assert_eq!(h.name, "Hero");
        let told: Vec<_> = h
            .entries
            .iter()
            .map(|e| (e.at, e.changed.as_str()))
            .collect();
        assert_eq!(
            told,
            [
                (1000, ""),
                (2000, "Gloves improved or changed"),
                (2800, "Level 91, Gloves improved or changed")
            ]
        );
        assert_eq!(text(c, HASH, 2000).unwrap(), build(&[LIFE]));
        // A build of nobody's isn't anybody's history.
        let nobody = include_str!("../../../fixtures/pob/build.xml");
        assert!(record(c, "Hero", nobody, 3000).is_err());
    }

    /// The builds are what counts: a list lost or damaged is made again
    /// from them, and the damaged one kept to look at.
    #[test]
    fn a_damaged_list_is_made_again_from_the_builds() {
        let cache = tempfile::tempdir().unwrap();
        let c = cache.path();
        record(c, "Hero", &build(&[]), 1000).unwrap();
        record(c, "Hero", &build(&[LEVEL]), 2000).unwrap();
        let dir = folder(c, HASH);
        std::fs::write(dir.join("history.json"), "{ not").unwrap();
        let h = load(c, HASH);
        assert_eq!(h.entries.len(), 2);
        assert_eq!(h.entries[1].changed, "Level 91");
        assert!(
            std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .any(|f| { f.file_name().to_string_lossy().contains("damaged") })
        );
        assert!(!record(c, "Hero", &build(&[LEVEL]), 3000).unwrap());
    }

    #[test]
    fn a_boss_rotation_is_what_damage_is_told_by() {
        let rotation = |name: &str, enemy| Rotation {
            name: name.into(),
            enemy,
            ..Rotation::default()
        };
        let all = [
            rotation("Mapping", Some(Enemy::Normal)),
            rotation("Bossing", Some(Enemy::Boss)),
        ];
        assert_eq!(choose(&all).unwrap().name, "Bossing");
        assert_eq!(choose(&all[..1]).unwrap().name, "Mapping");
        assert!(choose(&[]).is_none());
    }

    /// The whole of it on a real PoB: numbers for each entry, a second look
    /// that has nothing left to do, and two entries compared.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_works_out_a_history() {
        let cache = tempfile::tempdir().unwrap();
        let c = cache.path();
        let path = c.join("Hero.xml");
        std::fs::write(&path, build(&[LEVEL, LIFE])).unwrap();
        record(c, "Hero", &build(&[]), 1000).unwrap();
        record(c, "Hero", &build(&[LEVEL, LIFE]), 90_000).unwrap();
        let ask = Ask {
            cache_dir: c.to_owned(),
            character: HASH.into(),
            build: path,
            skill: String::new(),
            damage_of: None,
            keep: true,
        };
        let worker = Worker::new(|| {});
        let done = |compare| {
            worker.follow(Some(ask.clone()), compare);
            let start = Instant::now();
            while !worker.settled() {
                assert!(start.elapsed() < Duration::from_secs(120), "stuck");
                std::thread::sleep(Duration::from_millis(50));
            }
            worker.shown()
        };
        let shown = done(None);
        assert_eq!(shown.waiting, None);
        assert_eq!(shown.left, 0);
        let numbers: Vec<_> = shown
            .history
            .entries
            .iter()
            .map(|e| e.measures[MAIN_SKILL].clone())
            .collect();
        assert!(
            numbers.iter().all(|m| m.damage.is_some_and(|d| d > 0.0)),
            "{numbers:?}"
        );
        assert!(numbers[1].toughness > numbers[0].toughness, "{numbers:?}");
        // Kept: nothing left to do the next time.
        assert_eq!(load(c, HASH), shown.history);
        let compared = done(Some((1000, 90_000))).compared.unwrap().unwrap();
        assert_eq!(compared.changes.len(), 2);
        assert!(compared.names.is_some_and(|n| n.len() > 1000));
        let stats = compared.stats.unwrap().unwrap();
        assert!(
            stats
                .rows
                .iter()
                .any(|r| r.label.contains("Life") && r.good),
            "{:?}",
            stats.rows
        );
    }
}
