//! `poe2-pricer optimize --long`: the build optimizer left running for
//! days, headless (Ches, 2026-12-19). The search itself is driver.lua's
//! `long_search` (see there for its stages); this runs it on a few PoB
//! helpers ("workers") at a low priority, keeps what they find in one file
//! per build and goal (`<cache>/pob-calc/long/<key>.json`, see
//! [`pricer_core::long_search::LongState`]), and resumes from that file
//! after a stop, a crash or a restart.
//!
//! Why the decisions here:
//! * Headless and its own process: Ches wants to leave it for days, the
//!   overlay closed or not. The optimizer window only reads the file (and
//!   starts or stops this program), so it can show where the search is at
//!   any time without owning it.
//! * Workers at "below normal" priority, paused while the game is in
//!   front: days of PoB's calculations must never cost the game frames.
//!   A worker pauses by holding back its answer to a tick; the helper
//!   waits on it, using no CPU.
//! * A stop is a file beside the state (`<key>.stop`), not the optimizer
//!   window's optimize.stop: the window's Stop is for its own search.
//! * The unique prices are fetched when it starts and every
//!   [`REFRESH_HOURS`]: the workers start again then (from their cursors),
//!   as the prices go to the helper with its request. Far below
//!   poe.ninja's hourly limit (rule 6).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use pricer_core::long_search::{Combo, LongAsk, LongState, Status, VERSION, WorkerState};
use pricer_core::optimize::{OptimizeRequest, RareSource};

use crate::optimize::{Prepared, Request};
use crate::pob_calc::{Calc, LongEvent};

/// Hours between fetches of the unique prices (each restarts the workers
/// from their cursors).
const REFRESH_HOURS: u64 = 12;
/// The state is written at most this often on ticks (a find or a pause is
/// written at once).
const SAVE_EVERY: Duration = Duration::from_secs(20);
/// How often a paused worker looks whether the game is still in front.
const PAUSE_LOOK: Duration = Duration::from_secs(5);

/// The long searches' folder.
pub fn dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join("pob-calc").join("long")
}

/// One long search's file: one per build and set-up (goal, slots and
/// budgets, what may change; see [`plain_ask`]). Another set-up is another
/// search, kept beside it: going back to a set-up goes on with its own
/// search, and trying another budget for a day loses nothing.
pub fn state_path(cache_dir: &Path, build: &Path, ask: &OptimizeRequest) -> PathBuf {
    let key = hash_text(&format!("{}\n{}", build.display(), plain_ask(ask)));
    dir(cache_dir).join(format!("{}.json", &key[..16]))
}

/// The file that asks a long search to stop.
pub fn stop_path(state: &Path) -> PathBuf {
    state.with_extension("stop")
}

pub fn hash_text(text: &str) -> String {
    use sha1::{Digest, Sha1};
    Sha1::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The build's hash: its file's text, and the plan kept for it (the
/// helper loads that with it). None: it can't be read. A change to either
/// means the finds are of another build.
pub fn build_hash(cache_dir: &Path, path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let plan = crate::pob_calc::plan_text(&cache_dir.join("pob-calc"), path).unwrap_or_default();
    Some(hash_text(&format!("{text}\n{plan}")))
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn read(path: &Path) -> Option<LongState> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write(path: &Path, state: &LongState) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let text = serde_json::to_string(state)?;
    crate::pob_calc::files::write_replacing(path, &text)
}

/// Every long search kept, newest heard from first.
pub fn states(cache_dir: &Path) -> Vec<(PathBuf, LongState)> {
    let mut list: Vec<(PathBuf, LongState)> = std::fs::read_dir(dir(cache_dir))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| read(&p).map(|s| (p, s)))
        .collect();
    list.sort_by_key(|b| std::cmp::Reverse(b.1.heartbeat));
    list
}

/// Asks a long search to stop (it stops within a tick of each worker:
/// some seconds).
pub fn ask_stop(state: &Path) -> Result<()> {
    crate::pob_calc::files::write_replacing(&stop_path(state), "stop")
}

/// A set-up as it names a search: all but what's fetched or filled in
/// afresh each run (the prices, the currency they're in, how a bought rare
/// would be searched) and the time limit. The rares' source too: a long
/// search always crafts.
fn plain_ask(ask: &OptimizeRequest) -> String {
    let mut r = ask.clone();
    r.prices.clear();
    r.seconds = 0;
    r.rares_from = RareSource::Craft;
    r.currency.clear();
    r.trade_status.clear();
    serde_json::to_string(&r).unwrap_or_default()
}

/// Two set-ups ask the same search.
fn same_ask(a: &OptimizeRequest, b: &OptimizeRequest) -> bool {
    plain_ask(a) == plain_ask(b)
}

/// How the long search is to run.
pub struct LongRun {
    /// Helpers searching at once (none: half the cores, at most 4).
    pub workers: Option<u32>,
    /// Stop after this many hours (none: when asked to).
    pub hours: Option<f64>,
    /// Start again from nothing, forgetting what was found.
    pub fresh: bool,
    /// Pause while the game is in front.
    pub pause: bool,
}

fn default_workers() -> u32 {
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    u32::try_from((cores / 2).clamp(1, 4)).unwrap_or(1)
}

/// What the workers share: the state, and when it was last written.
struct Shared {
    state: LongState,
    file: PathBuf,
    saved: Instant,
    /// The workers' calculations before this run (a worker's tick says its
    /// own count since it started).
    tried_before: BTreeMap<u32, u64>,
    /// When seconds were last added (only while not paused).
    counted: Instant,
    paused: u32,
}

impl Shared {
    fn save(&mut self, now: bool) {
        if now || self.saved.elapsed() >= SAVE_EVERY {
            self.saved = Instant::now();
            if let Err(e) = write(&self.file, &self.state) {
                tracing::warn!(error = format!("{e:#}"), "writing the long search's state");
            }
        }
    }

    fn count_time(&mut self) {
        let spent = self.counted.elapsed().as_secs_f64();
        self.counted = Instant::now();
        if self.paused == 0 {
            self.state.seconds += spent;
        }
    }

    fn set_status(&mut self) {
        self.state.status = if self.paused > 0 {
            Status::Paused
        } else {
            Status::Running
        };
    }
}

/// Whether the game is in front (the window titled exactly as configured,
/// rule 3's title).
#[cfg(windows)]
fn game_in_front(title: &str) -> bool {
    crate::gui::win::foreground().is_some_and(|(_, t)| t == title)
}

#[cfg(not(windows))]
fn game_in_front(_title: &str) -> bool {
    false
}

/// Why the workers end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// Asked to stop (the stop file, or the hours given).
    Stop,
    /// Time to fetch the prices again and go on.
    Refresh,
}

pub fn run(req: Request, long: LongRun) -> Result<()> {
    let Some(Prepared {
        path,
        pob,
        mut ask,
        priced,
        goal_label,
        before,
        calc,
        main,
    }) = crate::optimize::prepare(&req)?
    else {
        return Ok(());
    };
    // The workers each start their own helper.
    drop(calc);
    // Rares are crafted, never bought (the long search's rule; the driver
    // holds to it too).
    ask.rares_from = RareSource::Craft;
    ask.seconds = 0;
    ask.currency = priced
        .as_ref()
        .map(|p| p.currency.clone())
        .unwrap_or_else(|| req.config.display_currency.clone());
    let hash = build_hash(&req.cache_dir, &path).context("can't read the build")?;
    let file = state_path(&req.cache_dir, &path, &ask);
    let stop = stop_path(&file);
    let _ = std::fs::remove_file(&stop);
    let started_at = now();
    let workers = long.workers.unwrap_or_else(default_workers).max(1);
    let mut rescore: Vec<Combo> = Vec::new();
    let fresh = || {
        LongState::new(
            path.display().to_string(),
            hash.clone(),
            ask.clone(),
            started_at,
        )
    };
    let mut state = match read(&file) {
        Some(s) if !long.fresh && s.version == VERSION && same_ask(&s.ask, &ask) => {
            if s.alive(started_at) {
                bail!(
                    "this long search is running already{}; stop it first (poe2-pricer optimize --long --stop)",
                    s.pid.map(|p| format!(" (process {p})")).unwrap_or_default()
                );
            }
            let mut s = s;
            if s.build_hash != hash {
                rescore = s.build_changed(hash.clone(), started_at);
                eprintln!(
                    "the build changed since the last run: its {} finds are tried again on it",
                    rescore.len()
                );
            } else {
                eprintln!(
                    "going on from where it was ({} searched, {} calculations)",
                    clock(s.seconds as u64),
                    thousands(s.tried())
                );
            }
            // The stages are shared out by worker: another number of
            // workers starts the stages again (what was found stays).
            if !s.workers.is_empty() && s.workers.len() != workers as usize {
                let tried = s.tried();
                s.workers.clear();
                s.workers.insert(
                    0,
                    WorkerState {
                        cursor: serde_json::Value::Null,
                        tried,
                    },
                );
                eprintln!("a different number of workers: the stages start again (finds kept)");
            }
            s
        }
        Some(s) if !long.fresh && s.version != VERSION => {
            eprintln!("a long search kept by an older version: starting again");
            fresh()
        }
        _ => fresh(),
    };
    state.ask = ask.clone();
    state.goal_label = goal_label.clone();
    if before.is_some() {
        state.before = before;
    }
    state.status = Status::Running;
    state.error = None;
    state.pid = Some(std::process::id());
    state.heartbeat = started_at;
    write(&file, &state)?;
    eprintln!(
        "long search of {} for {goal_label}: {workers} worker{}, below normal priority{}; state in {}",
        path.display(),
        if workers == 1 { "" } else { "s" },
        if long.pause {
            ", paused while the game is in front"
        } else {
            ""
        },
        file.display()
    );
    eprintln!("stop it with: poe2-pricer optimize --long --stop (or the optimizer window)");
    let tried_before = state.workers.iter().map(|(w, s)| (*w, s.tried)).collect();
    let shared = Arc::new(Mutex::new(Shared {
        state,
        file: file.clone(),
        saved: Instant::now(),
        tried_before,
        counted: Instant::now(),
        paused: 0,
    }));
    let deadline = long
        .hours
        .map(|h| Instant::now() + Duration::from_secs_f64((h * 3600.0).max(0.0)));
    let calc_dir = req.cache_dir.join("pob-calc");
    let title = req.config.window_title.clone();
    let mut errors: Vec<String> = Vec::new();
    loop {
        let refresh_at = Instant::now() + Duration::from_secs(REFRESH_HOURS * 3600);
        let mut handles = Vec::new();
        for w in 0..workers {
            let resume = {
                let sh = shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                sh.state
                    .workers
                    .get(&w)
                    .map(|s| s.cursor.clone())
                    .filter(|c| !c.is_null())
            };
            let long_ask = LongAsk {
                worker: w,
                workers,
                resume,
                // Each worker tries again its share of the old finds.
                rescore: rescore
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i as u32 % workers == w)
                    .map(|(_, c)| c.clone())
                    .collect(),
                tick_seconds: None,
            };
            let shared = Arc::clone(&shared);
            let (pob, calc_dir, path, ask, stop, title) = (
                pob.clone(),
                calc_dir.clone(),
                path.clone(),
                ask.clone(),
                stop.clone(),
                title.clone(),
            );
            let pause = long.pause;
            let handle = std::thread::Builder::new()
                .name(format!("long-search-{w}"))
                .spawn(move || -> Result<Ending> {
                    let mut calc = Calc::start_with(&pob, &calc_dir, true)?;
                    calc.load(&path)?;
                    let mut ending = Ending::Stop;
                    let mut hook = |event: LongEvent| -> bool {
                        let mut sh = shared
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        let at = now();
                        sh.state.heartbeat = at;
                        match event {
                            LongEvent::Find(find) => {
                                let (stage, score) = (find.stage.clone(), find.score);
                                let items = find.items();
                                if sh.state.add_find(*find, at) {
                                    println!(
                                        "{}  new best ({stage}): {} {}{}",
                                        clock(sh.state.seconds as u64),
                                        sh.state.goal_label,
                                        pricer_core::pob::thousands(score),
                                        sh.state
                                            .gain_text(score)
                                            .map(|g| format!(" ({g} over the optimizer's answer)"))
                                            .unwrap_or_default(),
                                    );
                                    for item in items {
                                        println!("    {item}");
                                    }
                                } else if stage == "seed" {
                                    println!(
                                        "{}  the optimizer's answer: {} {}",
                                        clock(sh.state.seconds as u64),
                                        sh.state.goal_label,
                                        pricer_core::pob::thousands(score)
                                    );
                                }
                                sh.save(true);
                                true
                            }
                            LongEvent::Tick { cursor, tried } => {
                                sh.count_time();
                                let before = sh.tried_before.get(&w).copied().unwrap_or(0);
                                let entry = sh.state.workers.entry(w).or_default();
                                entry.cursor = cursor;
                                entry.tried = before + tried;
                                sh.save(false);
                                let asked_stop = |deadline: Option<Instant>| {
                                    stop.exists() || deadline.is_some_and(|d| Instant::now() >= d)
                                };
                                if asked_stop(deadline) {
                                    ending = Ending::Stop;
                                    return false;
                                }
                                if Instant::now() >= refresh_at {
                                    ending = Ending::Refresh;
                                    return false;
                                }
                                if pause && game_in_front(&title) {
                                    sh.paused += 1;
                                    sh.set_status();
                                    sh.save(true);
                                    drop(sh);
                                    let mut stopping = false;
                                    loop {
                                        std::thread::sleep(PAUSE_LOOK);
                                        if asked_stop(deadline) {
                                            stopping = true;
                                            break;
                                        }
                                        // The heartbeat goes on while paused:
                                        // the window tells paused from ended.
                                        {
                                            let mut sh = shared
                                                .lock()
                                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                                            sh.state.heartbeat = now();
                                            sh.save(false);
                                        }
                                        if !game_in_front(&title) {
                                            break;
                                        }
                                    }
                                    let mut sh = shared
                                        .lock()
                                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                                    sh.count_time();
                                    sh.paused = sh.paused.saturating_sub(1);
                                    sh.set_status();
                                    sh.save(true);
                                    if stopping {
                                        ending = Ending::Stop;
                                        return false;
                                    }
                                }
                                true
                            }
                        }
                    };
                    calc.optimize_long(&ask, main, &long_ask, &mut |_| {}, &mut hook)?;
                    Ok(ending)
                })
                .context("starting a long search worker")?;
            handles.push(handle);
        }
        let mut refresh = false;
        for h in handles {
            match h.join() {
                Ok(Ok(Ending::Refresh)) => refresh = true,
                Ok(Ok(Ending::Stop)) => {}
                Ok(Err(e)) => errors.push(format!("{e:#}")),
                Err(_) => errors.push("a worker panicked".into()),
            }
        }
        // Each run's counts start again from what's kept.
        {
            let mut sh = shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            sh.tried_before = sh
                .state
                .workers
                .iter()
                .map(|(w, s)| (*w, s.tried))
                .collect();
        }
        rescore.clear();
        let stopped = stop.exists() || deadline.is_some_and(|d| Instant::now() >= d);
        if !refresh || stopped || errors.len() as u32 >= workers {
            break;
        }
        // Fresh prices, then on from the cursors.
        if ask.tries_uniques()
            && let Ok(Some(p)) = crate::optimize::unique_prices(&req)
        {
            ask.prices = p.prices;
        }
        errors.clear();
    }
    let _ = std::fs::remove_file(&stop);
    let mut sh = shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    sh.count_time();
    sh.state.pid = None;
    sh.state.heartbeat = now();
    if errors.len() as u32 >= workers {
        sh.state.status = Status::Failed;
        sh.state.error = errors.first().cloned();
    } else {
        sh.state.status = Status::Stopped;
    }
    sh.save(true);
    let state = sh.state.clone();
    drop(sh);
    println!();
    print_state(&state, now());
    if let Some(e) = errors.first() {
        bail!("the long search: {e}");
    }
    Ok(())
}

/// `--status`: every long search kept.
pub fn status(cache_dir: &Path) {
    let list = states(cache_dir);
    if list.is_empty() {
        println!("no long search yet (start one with: poe2-pricer optimize --long)");
    }
    let at = now();
    for (i, (_, state)) in list.iter().enumerate() {
        if i > 0 {
            println!();
        }
        print_state(state, at);
    }
}

/// `--stop`: every long search running asked to stop.
pub fn stop_all(cache_dir: &Path) -> Result<()> {
    let at = now();
    let mut asked = 0;
    for (file, state) in states(cache_dir) {
        if state.alive(at) {
            ask_stop(&file)?;
            asked += 1;
            println!("asked to stop: {} ({})", state.build, state.goal_label);
        }
    }
    if asked == 0 {
        println!("no long search is running");
    }
    Ok(())
}

/// Seconds as "3d 4h", "2h 05m", "12m 30s".
pub fn clock(seconds: u64) -> String {
    let (d, h, m, s) = (
        seconds / 86_400,
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60,
    );
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m:02}m")
    } else {
        format!("{m}m {s:02}s")
    }
}

/// How long ago a time was, for showing ("5m ago").
pub fn ago(at: u64, now: u64) -> String {
    format!("{} ago", clock(now.saturating_sub(at)))
}

fn thousands(n: u64) -> String {
    pricer_core::pob::thousands(n as f64)
}

/// What a stage is called, for people.
pub fn stage_label(stage: &str) -> &str {
    match stage {
        "seed" => "the optimizer's own search",
        "rescore" => "trying the old finds again",
        "jewelry" => "every jewelry combination",
        "pairs" => "every two uniques",
        "triples" => "every three uniques",
        "explore" => "exploring at random",
        other => other,
    }
}

fn print_state(state: &LongState, at: u64) {
    let status = if state.alive(at) {
        match state.status {
            Status::Paused => "paused (the game is in front)".to_owned(),
            _ => "running".to_owned(),
        }
    } else {
        match state.status {
            Status::Failed => format!("failed: {}", state.error.as_deref().unwrap_or("an error")),
            _ => format!("not running (last heard {})", ago(state.heartbeat, at)),
        }
    };
    println!("{}  {}: {status}", state.build, state.goal_label);
    println!(
        "  searched {}, {} calculations",
        clock(state.seconds as u64),
        thousands(state.tried())
    );
    for (w, s) in &state.workers {
        let progress = s
            .progress()
            .map(|(done, total)| format!(" ({} of {})", thousands(done), thousands(total)))
            .unwrap_or_default();
        println!("  worker {w}: {}{progress}", stage_label(s.doing()));
    }
    if let Some(seed) = &state.seed {
        println!(
            "  the optimizer's answer: {}",
            pricer_core::pob::thousands(seed.score)
        );
    }
    for (i, f) in state.top.iter().enumerate() {
        println!(
            "  {:>2}. {}{}  ({})",
            i + 1,
            pricer_core::pob::thousands(f.score),
            state
                .gain_text(f.score)
                .map(|g| format!(" {g}"))
                .unwrap_or_default(),
            stage_label(&f.stage)
        );
        for item in f.items() {
            println!("        {item}");
        }
    }
    if !state.tally.is_empty() {
        println!("  each new best:");
        for t in &state.tally {
            match &t.note {
                Some(note) => println!("    {}  {note}", ago(t.at, at)),
                None => println!(
                    "    {}  {}  {}{}",
                    ago(t.at, at),
                    pricer_core::pob::thousands(t.score),
                    stage_label(&t.stage),
                    if t.items.is_empty() {
                        String::new()
                    } else {
                        format!(": {}", t.items.join(", "))
                    }
                ),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One file per build and set-up: the prices (fetched each run) don't
    /// make another; a goal or a budget does.
    #[test]
    fn a_search_is_one_file_per_build_and_set_up() {
        let cache = Path::new("/c");
        let ask = |goal: &str| OptimizeRequest {
            goal: goal.into(),
            ..OptimizeRequest::default()
        };
        let a = state_path(cache, Path::new("/b/x.xml"), &ask("PoisonDPS"));
        let mut priced = ask("PoisonDPS");
        priced.prices.insert("Andvarius".into(), 3.0);
        priced.currency = "exalted".into();
        assert_eq!(a, state_path(cache, Path::new("/b/x.xml"), &priced));
        assert_ne!(a, state_path(cache, Path::new("/b/x.xml"), &ask("damage")));
        assert_ne!(
            a,
            state_path(cache, Path::new("/b/y.xml"), &ask("PoisonDPS"))
        );
        let mut budget = ask("PoisonDPS");
        budget.slot_budgets.insert("Helmet".into(), 10.0);
        assert_ne!(a, state_path(cache, Path::new("/b/x.xml"), &budget));
        assert!(a.starts_with(dir(cache)));
        assert_eq!(stop_path(&a).extension().unwrap(), "stop");
    }

    /// The prices (fetched each run) and the rares' source don't make
    /// another search; a budget does.
    #[test]
    fn prices_dont_make_another_search() {
        let a = OptimizeRequest::default();
        let mut b = a.clone();
        b.prices.insert("Andvarius".into(), 3.0);
        b.rares_from = RareSource::Trade;
        assert!(same_ask(&a, &b));
        b.slot_budgets.insert("Helmet".into(), 10.0);
        assert!(!same_ask(&a, &b));
    }

    #[test]
    fn clocks_read() {
        assert_eq!(clock(75), "1m 15s");
        assert_eq!(clock(3 * 3600 + 5 * 60), "3h 05m");
        assert_eq!(clock(2 * 86_400 + 3 * 3600), "2d 3h");
    }

    /// The state kept on disk reads back.
    #[test]
    fn the_state_is_kept_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let file = state_path(dir.path(), Path::new("b.xml"), &OptimizeRequest::default());
        let s = LongState::new("b.xml".into(), "h".into(), OptimizeRequest::default(), 5);
        write(&file, &s).unwrap();
        assert_eq!(read(&file), Some(s));
        assert_eq!(states(dir.path()).len(), 1);
        ask_stop(&file).unwrap();
        assert!(stop_path(&file).exists());
    }
}
