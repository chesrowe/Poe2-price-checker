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
//!   waits on it, using no CPU. Whoever would rather have the search go
//!   on ticks "Keep searching while I play" (Ches asked, 2026-12-23):
//!   `long_search_while_playing` in the config, read again from its file
//!   as it runs ([`plays_on`]), so the tick works on a search days old.
//! * A stop is a file beside the state (`<key>.stop`), not the optimizer
//!   window's optimize.stop: the window's Stop is for its own search.
//! * The unique prices are fetched when it starts and every
//!   [`REFRESH_HOURS`]: the workers start again then (from their cursors),
//!   as the prices go to the helper with its request. Far below
//!   poe.ninja's hourly limit (rule 6).
//! * It follows the build while it runs (Ches asked: he levels, unlocks
//!   sockets and takes passives over the week it runs, and the app imports
//!   the character every 15 minutes). The workers look at the build's
//!   hash every [`LOOK_BUILD`]; a change that stays [`SETTLE`] ends them,
//!   the build is prepared again (PoB's numbers, points, prices) and they
//!   start again from their cursors with the finds to try again. Not at
//!   once: a find tried in the plan and dropped, or a run of saves while
//!   passives are taken, would each cost a new seed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use pricer_core::long_search::{Combo, LongAsk, LongSeed, LongState, Status, VERSION, WorkerState};
use pricer_core::optimize::{OptimizeRequest, RareSource};

use crate::optimize::{Prepared, Request};
use crate::pob_calc::{Calc, LongEvent};

/// Hours between fetches of the unique prices (each restarts the workers
/// from their cursors).
const REFRESH_HOURS: u64 = 12;
/// The state is written at most this often on ticks (a find or a pause is
/// written at once).
const SAVE_EVERY: Duration = Duration::from_secs(20);
/// How often the other workers look whether the first one's seed is in.
const SEED_LOOK: Duration = Duration::from_secs(2);
/// How often a paused worker looks whether the game is still in front.
const PAUSE_LOOK: Duration = Duration::from_secs(5);
/// How often the workers look whether the build changed (Ches levels up
/// and takes passives while it runs; the app imports the character every
/// 15 minutes by default).
pub const LOOK_BUILD: Duration = Duration::from_secs(60);
/// How long a changed build must stay as it is before the search moves to
/// it: a find tried in the plan for a few minutes, or a string of saves
/// while passives are being taken, shouldn't each start the seed again
/// (the seed, the greedy optimizer, is the costliest part of a restart).
pub const SETTLE: Duration = Duration::from_secs(10 * 60);

/// The long searches' folder.
pub fn dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join("pob-calc").join("long")
}

/// One long search's file: one per build and set-up (goal, slots and
/// budgets, what may change; see [`plain_ask`]). Another set-up is another
/// search, kept beside it: going back to a set-up goes on with its own
/// search, and trying another budget for a day loses nothing.
///
/// A search kept from before set-ups named their skill has its file named
/// without one. It keeps that file: it's this set-up's while it says no
/// skill (the one that goes on with it next is written in it) or says this
/// one.
pub fn state_path(cache_dir: &Path, build: &Path, ask: &OptimizeRequest) -> PathBuf {
    if ask.skill.is_some() {
        let old = old_path(cache_dir, build, ask);
        if read(&old).is_some_and(|s| skills_agree(&s.ask, ask)) {
            return old;
        }
    }
    named_path(cache_dir, build, ask)
}

/// Where a set-up's search was kept before set-ups named their skill.
fn old_path(cache_dir: &Path, build: &Path, ask: &OptimizeRequest) -> PathBuf {
    let mut ask = ask.clone();
    ask.skill = None;
    named_path(cache_dir, build, &ask)
}

/// Not two different skills' (one that names none may be either's).
fn skills_agree(a: &OptimizeRequest, b: &OptimizeRequest) -> bool {
    a.skill.is_none() || b.skill.is_none() || a.skill == b.skill
}

/// Whether the search kept in `file` is the one this set-up would go on
/// with: [`state_path`]'s answer for a search already read, so the window
/// needn't read files each frame. Weapon set 2's skill is filled in by the
/// search itself, so the file of a set-up with one can't be told from
/// here: its set-up is compared instead (the window offered to start what
/// was already running).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn is_search(
    file: &Path,
    kept: &OptimizeRequest,
    cache_dir: &Path,
    build: &Path,
    ask: &OptimizeRequest,
) -> bool {
    file == named_path(cache_dir, build, ask)
        || (skills_agree(kept, ask) && file == old_path(cache_dir, build, ask))
        || (ask.weapon_sets.is_some() && same_setup(kept, ask))
}

fn named_path(cache_dir: &Path, build: &Path, ask: &OptimizeRequest) -> PathBuf {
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

/// The build's hash: its file's text (only what says which build it is:
/// [`pricer_core::long_search::build_fingerprint`], so a save or an import
/// that changes nothing of the character isn't a new build), and the plan
/// kept for it (the helper loads that with it). None: it can't be read. A
/// change to either means the finds are of another build.
pub fn build_hash(cache_dir: &Path, path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let plan = crate::pob_calc::plan_text(&cache_dir.join("pob-calc"), path).unwrap_or_default();
    Some(hash_with_plan(&text, &plan))
}

/// [`build_hash`] of the build's file alone, whatever plan is open on it.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn saved_hash(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(hash_with_plan(&text, ""))
}

fn hash_with_plan(text: &str, plan: &str) -> String {
    hash_text(&format!(
        "{}\n{plan}",
        pricer_core::long_search::build_fingerprint(text)
    ))
}

/// The build a search's finds are changes to, as text: the build's file, or
/// the plan open on it, whichever the search (`hash`, its
/// [`LongState::build_hash`]) ran on. None: the build has changed since.
///
/// Both are looked at because a plan alone doesn't make the finds old:
/// putting a find in the plan gives the build another hash, and the tab
/// then said the build had changed and held back the find just put in.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn found_on(cache_dir: &Path, path: &Path, hash: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    if hash_with_plan(&text, "") == hash {
        return Some(text);
    }
    let plan = crate::pob_calc::plan_text(&cache_dir.join("pob-calc"), path)?;
    (hash_with_plan(&text, &plan) == hash).then_some(plan)
}

/// A find of the search that ran on the build `hash`, to send to the
/// in-game planner: all of its changes on the build it was found on. When
/// that build is gone (levelled, other gear), only its passives, on the
/// build as it is now: they are what the tree shows, while its gem and item
/// changes name places in the old build and could land on the wrong ones.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn find_to_send(
    cache_dir: &Path,
    path: &Path,
    hash: &str,
    find: &pricer_core::long_search::Find,
) -> Result<crate::pob_calc::PlannerBuild> {
    let name = crate::pob_calc::optimizer_planner_name(Some(path));
    if let Some(xml) = found_on(cache_dir, path, hash) {
        return Ok(crate::pob_calc::PlannerBuild {
            name,
            xml,
            changes: find.info().changes(),
            note: None,
        });
    }
    anyhow::ensure!(
        !find.tree_alloc.is_empty(),
        "your build changed since this was found, and it has no passives to send"
    );
    Ok(crate::pob_calc::PlannerBuild {
        name,
        xml: crate::pob_calc::build_text(&cache_dir.join("pob-calc"), path)?,
        changes: vec![pricer_core::pob::Change::SetTree {
            nodes: find.tree_alloc.clone(),
            chosen: find.tree_chosen.clone(),
            weapon_sets: find.tree_weapon_sets.clone(),
        }],
        note: Some(
            "Only its passives: your build changed since this was found, so the gear and \
             skills are the ones you have now."
                .into(),
        ),
    })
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

/// What the stop file says when the search is to be forgotten as well.
const CLEAR: &str = "clear";

/// Whether a search was asked to end and be forgotten ([`clear`]), rather
/// than only to stop. A stop file that's missing or can't be read says no:
/// what was found is only ever deleted when that was asked for.
fn asked_to_clear(stop: &Path) -> bool {
    std::fs::read_to_string(stop).is_ok_and(|t| t.trim() == CLEAR)
}

/// Forgets a long search and all it found (Ches, 2026-12-23: "How do I
/// clear the long searches and start fresh?"). True when it's gone now;
/// false when it's still running, and goes once it has stopped (some
/// seconds, as a stop).
///
/// Why a running one is asked rather than deleted under itself: its
/// program holds the whole state in memory and writes the file again every
/// few seconds, so a deleted file would come straight back. The stop file
/// says "clear" instead, and the search deletes its own files as it ends.
/// That also works when the window is closed meanwhile.
// Only the window (Windows) calls it.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn clear(state: &Path) -> Result<bool> {
    let kept = read(state);
    if kept.as_ref().is_some_and(|s| s.alive(now())) {
        crate::pob_calc::files::write_replacing(&stop_path(state), CLEAR)?;
        return Ok(false);
    }
    // "Running" but not heard from: nearly always a program that ended
    // without a word (the PC restarted), but one deep in a slow
    // calculation looks the same. The note is left for that one, so it
    // can't bring the search back. With no such program the note does
    // nothing: a search removes it as it starts.
    let may_run = kept.is_some_and(|s| matches!(s.status, Status::Running | Status::Paused));
    if may_run {
        crate::pob_calc::files::write_replacing(&stop_path(state), CLEAR)?;
    }
    remove_files(state)?;
    if !may_run {
        let _ = std::fs::remove_file(stop_path(state));
    }
    Ok(true)
}

/// Deletes a search's state, and the set-up and log the window keeps
/// beside it. Only the state must go (it alone is the search); the others
/// are leftovers, and Windows may refuse the log while its program still
/// has it open. They're overwritten when that set-up is searched again.
fn remove_files(state: &Path) -> Result<()> {
    match std::fs::remove_file(state) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(e).with_context(|| format!("deleting {}", state.display()));
        }
        _ => {}
    }
    for beside in ["ask.json", "log"] {
        let _ = std::fs::remove_file(state.with_extension(beside));
    }
    Ok(())
}

/// A set-up as it names a search: all but what's fetched or filled in
/// afresh each run (the prices, the currency they're in, how a bought rare
/// would be searched) and the time limit. The rares' source does name it
/// (since 2026-12-20, when buying became an option for the long search):
/// finds with crafted rares and finds with bought ones don't compare.
fn plain_ask(ask: &OptimizeRequest) -> String {
    let mut r = ask.clone();
    r.prices.clear();
    r.seconds = 0;
    r.currency.clear();
    r.trade_status.clear();
    // The points to spend and to swap follow the character as it levels
    // (see `follow_points`): a set-up asked again after a level up is the
    // same search, not a new one beside it.
    r.points = 0;
    r.respec = 0;
    serde_json::to_string(&r).unwrap_or_default()
}

/// Two set-ups ask the same search (one that names no skill, kept from
/// before they did, may be any skill's).
fn same_ask(a: &OptimizeRequest, b: &OptimizeRequest) -> bool {
    let plain = |ask: &OptimizeRequest| {
        let mut ask = ask.clone();
        ask.skill = None;
        plain_ask(&ask)
    };
    skills_agree(a, b) && plain(a) == plain(b)
}

/// Whether a kept search's set-up is the window's, weapon set 2's skill
/// told by name alone: the search fills in where that skill sits in the
/// build, which the window doesn't, so [`same_ask`] and the file's name
/// never matched and the window offered to start what was already running.
/// Only for telling them apart in the window: the files' names stay as
/// they are, or searches already kept would be lost.
#[cfg_attr(not(windows), allow(dead_code))]
fn same_setup(a: &OptimizeRequest, b: &OptimizeRequest) -> bool {
    let named = |ask: &OptimizeRequest| {
        let mut ask = ask.clone();
        if let Some(ws) = ask.weapon_sets.as_mut() {
            ws.main = None;
        }
        ask
    };
    same_ask(&named(a), &named(b))
}

/// How the long search is to run.
pub struct LongRun {
    /// Helpers searching at once (none: half the cores, at most 4).
    pub workers: Option<u32>,
    /// Stop after this many hours (none: when asked to).
    pub hours: Option<f64>,
    /// Start again from nothing, forgetting what was found.
    pub fresh: bool,
    /// Pause while the game is in front (unless the config says to go on:
    /// `config_file`). False (`--no-pause`): never.
    pub pause: bool,
    /// The config's file, looked at for `long_search_while_playing` (none:
    /// it isn't looked at).
    pub config_file: Option<PathBuf>,
    /// How often the build is looked at, and how long a change must stay
    /// (the defaults: [`LOOK_BUILD`], [`SETTLE`]; a test makes them short).
    pub look: Duration,
    pub settle: Duration,
    /// CPU seconds between a helper's ticks (none: driver.lua's 10).
    pub tick_seconds: Option<f64>,
}

impl Default for LongRun {
    fn default() -> LongRun {
        LongRun {
            workers: None,
            hours: None,
            fresh: false,
            pause: true,
            config_file: None,
            look: LOOK_BUILD,
            settle: SETTLE,
            tick_seconds: None,
        }
    }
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
    /// When the build was last looked at, the changed hash seen and since
    /// when (it must stay [`SETTLE`]), the hash the workers are ending
    /// for, and one that couldn't be loaded (not tried again).
    looked: Instant,
    seen: Option<(String, Instant)>,
    rebuild: Option<String>,
    refused: Option<String>,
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

/// Whether the config says long searches go on while the game is in front.
/// Read from its file each time: the search is a program of its own, and
/// the tick must reach one that's running without stopping it. The file is
/// small and only read with the game in front, every few seconds. One that
/// can't be read says no: a pause costs some search time, a search nobody
/// asked for costs the game frames.
fn plays_on(config_file: Option<&Path>) -> bool {
    config_file
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|text| pricer_core::Config::from_toml(&text).ok())
        .is_some_and(|c| c.config.long_search_while_playing)
}

/// Why the workers end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// Asked to stop (the stop file, or the hours given).
    Stop,
    /// Time to fetch the prices again and go on.
    Refresh,
    /// The build changed (and stayed changed): load it, try the finds
    /// again on it, and go on.
    Rebuild,
}

/// The points to spend and to swap after the build changed: ones asked as
/// "all of them" (as many as the build had, or more) follow the build's
/// new count; a smaller number set by hand stays.
fn follow_points(asked: u32, had: Option<u32>, now: Option<u32>) -> u32 {
    match (had, now) {
        (Some(had), Some(now)) if asked >= had => now,
        _ => asked,
    }
}

pub fn run(mut req: Request, long: LongRun) -> Result<()> {
    let Some(Prepared {
        path,
        mut pob,
        mut ask,
        priced,
        mut goal_label,
        before,
        calc,
        mut main,
        mut spare_points,
        mut used_points,
    }) = crate::optimize::prepare(&req)?
    else {
        return Ok(());
    };
    // The same build file from now on, whatever character is played: the
    // search follows changes to this build, never another one.
    req.file = Some(path.clone());
    // The workers each start their own helper.
    drop(calc);
    // Rares are crafted or bought, as the set-up asks. Crafting was the
    // only way until 2026-12-20, when Ches found an ideal crafted dagger
    // carried every build so no unique pairing could win, and asked for
    // buying within each slot's budget as an option.
    ask.seconds = 0;
    ask.currency = priced
        .as_ref()
        .map(|p| p.currency.clone())
        .unwrap_or_else(|| req.config.display_currency.clone());
    // Bought rares, as the optimizer's (optimize.rs: the app's Pricer, its
    // limiter shared with all it sends, rule 4): one shop for every
    // worker, so their searches queue behind one another rather than go
    // out at once. The driver asks once a slot per run; a search the
    // limiter holds back is asked again later (driver.lua listings_for).
    ask.trade_status = crate::trader::status_of(req.config.listing_status).to_owned();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let shop: Option<Arc<std::sync::Mutex<crate::optimize::RareShop>>> =
        if ask.rares && ask.rares_from == RareSource::Trade {
            let pricer = pricer_net::pricer::Pricer::new(
                &req.config,
                &req.cache_dir,
                &crate::check::endpoints(),
            )?;
            Some(Arc::new(std::sync::Mutex::new(crate::optimize::RareShop {
                pricer: Arc::new(pricer),
                handle: runtime.handle().clone(),
                cache_dir: req.cache_dir.clone(),
                contact: req.config.contact_email.clone(),
                want: req.config.trader_listings as usize,
                currency: ask.currency.clone(),
            })))
        } else {
            None
        };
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
                // Points asked as "all of them" follow the build's new
                // count (it levelled while stopped).
                if let Some([had_spare, had_used]) = s.points {
                    ask.points = follow_points(ask.points, Some(had_spare), spare_points);
                    ask.respec = follow_points(ask.respec, Some(had_used), used_points);
                }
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
    state.points = spare_points.zip(used_points).map(|(a, b)| [a, b]);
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
        if long.pause && !plays_on(long.config_file.as_deref()) {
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
        looked: Instant::now(),
        seen: None,
        rebuild: None,
        refused: None,
    }));
    let deadline = long
        .hours
        .map(|h| Instant::now() + Duration::from_secs_f64((h * 3600.0).max(0.0)));
    let calc_dir = req.cache_dir.join("pob-calc");
    let title = req.config.window_title.clone();
    let mut errors: Vec<String> = Vec::new();
    loop {
        let refresh_at = Instant::now() + Duration::from_secs(REFRESH_HOURS * 3600);
        // One worker, started with what it's to do (and the seed, when
        // one is known).
        let spawn = |w: u32,
                     seed: Option<LongSeed>|
         -> Result<std::thread::JoinHandle<Result<Ending>>> {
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
                tick_seconds: long.tick_seconds,
                seed,
            };
            let shared = Arc::clone(&shared);
            let (pob, calc_dir, path, ask, stop, title, cache_dir) = (
                pob.clone(),
                calc_dir.clone(),
                path.clone(),
                ask.clone(),
                stop.clone(),
                title.clone(),
                req.cache_dir.clone(),
            );
            let (pause, look, settle) = (long.pause, long.look, long.settle);
            let config_file = long.config_file.clone();
            let shop = shop.clone();
            let handle = std::thread::Builder::new()
                .name(format!("long-search-{w}"))
                .spawn(move || -> Result<Ending> {
                    let mut calc = Calc::start_with(&pob, &calc_dir, true)?;
                    calc.load(&path)?;
                    let mut ending = Ending::Stop;
                    let must_pause =
                        || pause && game_in_front(&title) && !plays_on(config_file.as_deref());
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
                                            .zip(sh.state.measure())
                                            .map(|(g, m)| format!(" ({g} over {})", m.name()))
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
                                // Another worker saw the build change: all end.
                                if sh.rebuild.is_some() {
                                    ending = Ending::Rebuild;
                                    return false;
                                }
                                if sh.looked.elapsed() >= look {
                                    sh.looked = Instant::now();
                                    match build_hash(&cache_dir, &path) {
                                        Some(h)
                                            if h != sh.state.build_hash
                                                && sh.refused.as_ref() != Some(&h) =>
                                        {
                                            let settled =
                                                sh.seen.as_ref().is_some_and(|(s, at)| {
                                                    *s == h && at.elapsed() >= settle
                                                });
                                            if settled {
                                                sh.rebuild = Some(h);
                                                ending = Ending::Rebuild;
                                                return false;
                                            }
                                            if sh.seen.as_ref().is_none_or(|(s, _)| *s != h) {
                                                sh.seen = Some((h, Instant::now()));
                                            }
                                        }
                                        // Back as it was (a plan tried and
                                        // dropped), or unreadable mid-save.
                                        _ => sh.seen = None,
                                    }
                                }
                                if must_pause() {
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
                                        // The game left, or the tick to
                                        // search while playing was set.
                                        if !must_pause() {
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
                    let mut search = |query: &serde_json::Value, budget: Option<f64>| match &shop {
                        Some(shop) => shop
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .search(query, budget),
                        None => Err(crate::pob_calc::RareSearchError {
                            message: "not asked to buy rares".into(),
                            again: false,
                        }),
                    };
                    calc.optimize_long(
                        &ask,
                        main,
                        &long_ask,
                        &mut |_| {},
                        &mut hook,
                        Some(&mut search),
                    )?;
                    Ok(ending)
                })
                .context("starting a long search worker")?;
            Ok(handle)
        };
        // The seed found already on this build (none after a change: the
        // build's first worker works it out again).
        let seed_now = || {
            let sh = shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            sh.state.seed.as_ref().and_then(LongSeed::of)
        };
        let mut handles = Vec::new();
        let known = seed_now();
        // Without a seed, the first worker works it out and the others
        // wait for it, then put it in (rather than each work out the same
        // answer: an hour on Ches's build).
        let first = if known.is_some() { workers } else { 1 };
        for w in 0..first {
            handles.push(spawn(w, known.clone())?);
        }
        if first < workers {
            loop {
                std::thread::sleep(SEED_LOOK);
                if let Some(seed) = seed_now() {
                    for w in first..workers {
                        handles.push(spawn(w, Some(seed.clone()))?);
                    }
                    break;
                }
                // The first one ended before its seed (stopped, failed):
                // the others aren't started; the loop below sees why.
                if handles.iter().all(|h| h.is_finished()) {
                    break;
                }
            }
        }
        let (mut refresh, mut rebuild) = (false, false);
        for h in handles {
            match h.join() {
                Ok(Ok(Ending::Refresh)) => refresh = true,
                Ok(Ok(Ending::Rebuild)) => rebuild = true,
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
        if !(refresh || rebuild) || stopped || errors.len() as u32 >= workers {
            break;
        }
        if rebuild {
            // The build as it is now: PoB's numbers, the points it has,
            // the main skill's place (a socket unlocked can move it), and
            // the prices (fetched again with it). The finds are tried
            // again on it; the workers go on from their places.
            let target = {
                let mut sh = shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                sh.seen = None;
                sh.rebuild.take()
            };
            match crate::optimize::prepare(&req) {
                Ok(Some(p)) => {
                    drop(p.calc);
                    let hash = build_hash(&req.cache_dir, &path).or(target);
                    let mut new_ask = p.ask;
                    new_ask.rares_from = ask.rares_from;
                    new_ask.seconds = 0;
                    new_ask.currency = ask.currency.clone();
                    new_ask.points = follow_points(ask.points, spare_points, p.spare_points);
                    new_ask.respec = follow_points(ask.respec, used_points, p.used_points);
                    if !new_ask.needs_prices() || p.priced.is_none() {
                        new_ask.prices = std::mem::take(&mut ask.prices);
                    }
                    ask = new_ask;
                    (pob, main, goal_label) = (p.pob, p.main, p.goal_label);
                    (spare_points, used_points) = (p.spare_points, p.used_points);
                    let mut sh = shared
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if let Some(hash) = hash {
                        rescore = sh.state.build_changed(hash, now());
                    }
                    sh.state.ask = ask.clone();
                    sh.state.goal_label = goal_label.clone();
                    sh.state.points = spare_points.zip(used_points).map(|(a, b)| [a, b]);
                    if p.before.is_some() {
                        sh.state.before = p.before;
                    }
                    sh.save(true);
                    println!(
                        "{}  the build changed: on with it ({} points to spend, {} to swap); its {} finds tried again",
                        clock(sh.state.seconds as u64),
                        ask.points,
                        ask.respec,
                        rescore.len()
                    );
                }
                // Only passives listed: can't happen here (no
                // --find-passive with --long); go on as it was.
                Ok(None) => {}
                Err(e) => {
                    // The build as saved can't be searched (PoB refused
                    // it, its main skill is gone...): the search goes on
                    // with the build it had, and doesn't try this one
                    // again until it changes once more.
                    eprintln!(
                        "the build changed but can't be searched now ({e:#}); going on with the one before"
                    );
                    let mut sh = shared
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    sh.refused = build_hash(&req.cache_dir, &path);
                }
            }
        }
        // PoB's copy as the app has it now: the overlay updates its copy
        // of PoB while a search runs for days, and may delete the folder
        // the search started on (it keeps only the copy in use and the one
        // before). A rebuild found it again already, in prepare.
        if refresh
            && !rebuild
            && let Ok(dir) = crate::pob_calc::resolve(&req.cache_dir)
        {
            pob = dir;
        }
        // Fresh prices, then on from the cursors (a rebuild fetched them).
        if refresh
            && !rebuild
            && ask.needs_prices()
            && let Ok(Some(p)) = crate::optimize::unique_prices(&req)
        {
            ask.prices = p.prices;
        }
        errors.clear();
    }
    // Read before the stop file goes: it says whether to keep what was
    // found.
    let clear = asked_to_clear(&stop);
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
    if clear {
        // The workers have ended, so nothing writes the file after this.
        remove_files(&file)?;
        println!("the long search was cleared");
        return Ok(());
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
        "trees" => "whole passive trees",
        // A cursor from before the smarter stages (2026-12-20).
        "jewelry" => "every jewelry combination",
        "singles" => "every unique on its own",
        "pairs" => "every two uniques (noting which work together)",
        "triples" => "threes from the best and the pairs that work together",
        "quads" => "fours from the best and the pairs that work together",
        "explore" => "exploring, led by what scored well",
        other => other,
    }
}

/// How far a worker searching whole passive trees is, after its stage's
/// name (nothing at another stage): a share of the way can't be told, as
/// each better tree found adds its own neighbours to search.
pub fn trees_text(worker: &pricer_core::long_search::WorkerState) -> String {
    match worker.trees() {
        Some((weighed, worked)) if weighed > 0 => format!(
            ": {} weighed, the best {} worked out in full",
            thousands(weighed),
            thousands(worked)
        ),
        _ => String::new(),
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
        println!(
            "  worker {w}: {}{progress}{}",
            stage_label(s.doing()),
            trees_text(s)
        );
    }
    if let Some(seed) = &state.seed {
        println!(
            "  the optimizer's answer: {}",
            pricer_core::pob::thousands(seed.score)
        );
    } else if let Some(m) = state.measure() {
        println!(
            "  {}: {} (the optimizer's answer isn't in yet)",
            m.name(),
            pricer_core::pob::thousands(m.score())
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

    /// Points asked as "all of them" follow the build as it levels; a
    /// smaller number set by hand stays; and neither makes another search.
    #[test]
    fn points_follow_the_character() {
        assert_eq!(follow_points(3, Some(3), Some(5)), 5);
        assert_eq!(follow_points(9, Some(3), Some(5)), 5);
        assert_eq!(follow_points(2, Some(3), Some(5)), 2);
        assert_eq!(follow_points(2, None, Some(5)), 2);
        let a = OptimizeRequest::default();
        let mut b = a.clone();
        b.points = 7;
        b.respec = 40;
        assert!(same_ask(&a, &b));
    }

    /// A running long search follows its build: changed (a level, a
    /// passive) and left so, the search moves to it, tries its finds
    /// again, and keeps going. Run by hand against a clone of PoB's
    /// source: `cargo build -p pricer-app && POE2_PRICER_POB_DIR=<clone>
    /// cargo test -p pricer-app --bin poe2-pricer
    /// a_running_long_search_follows_its_build -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_running_long_search_follows_its_build() {
        // `resolve` reads it: the config names no PoB.
        std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let cache = tempfile::tempdir().unwrap();
        let build = cache.path().join("build.xml");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let text = std::fs::read_to_string(&fixture).unwrap();
        std::fs::write(&build, &text).unwrap();
        let config = pricer_core::config::Config::default();
        // Quick: no passives, no rares (they make a polish slow).
        let ask = OptimizeRequest {
            passives: false,
            rares: false,
            ..OptimizeRequest::default()
        };
        let req = Request {
            config,
            cache_dir: cache.path().to_owned(),
            file: Some(build.clone()),
            ask: ask.clone(),
            prices: None,
            save_prices: None,
            always: Vec::new(),
            find_passive: None,
            rotation: None,
            pack: None,
            layout: None,
            ask_file: None,
            json: false,
        };
        // The only search there: its file is named by the skill too, which
        // the search finds in the build.
        let the_search = || states(cache.path()).into_iter().next();
        let first = build_hash(cache.path(), &build).unwrap();
        let runner = std::thread::spawn(move || {
            run(
                req,
                LongRun {
                    workers: Some(1),
                    fresh: true,
                    pause: false,
                    look: Duration::from_secs(1),
                    settle: Duration::from_secs(3),
                    tick_seconds: Some(1.0),
                    ..LongRun::default()
                },
            )
        });
        let wait = |what: &str, f: &dyn Fn(&LongState) -> bool| {
            let started = Instant::now();
            loop {
                if let Some((_, s)) = the_search()
                    && f(&s)
                {
                    return s;
                }
                assert!(started.elapsed() < Duration::from_secs(600), "{what}");
                std::thread::sleep(Duration::from_millis(500));
            }
        };
        let s = wait("a find past the seed", &|s| {
            s.top.iter().any(|f| f.stage != "seed")
        });
        assert_eq!(s.build_hash, first);
        // A save that changes nothing of the character isn't a change.
        std::fs::write(&build, text.replace("value=\"2450\"", "value=\"2451\"")).unwrap();
        assert_eq!(build_hash(cache.path(), &build).unwrap(), first);
        // A level up is.
        std::fs::write(&build, text.replace("level=\"90\"", "level=\"91\"")).unwrap();
        let second = build_hash(cache.path(), &build).unwrap();
        assert_ne!(second, first);
        let s = wait("the search moved to the new build", &|s| {
            s.build_hash == second
        });
        assert!(
            s.tally.iter().any(|t| t.note.is_some()),
            "the tally says so: {:?}",
            s.tally
        );
        // It goes on: a seed again on the new build, still running.
        let s = wait("a seed on the new build", &|s| s.seed.is_some());
        assert!(s.alive(now()));
        let (file, _) = the_search().unwrap();
        ask_stop(&file).unwrap();
        runner.join().unwrap().unwrap();
        let s = read(&file).unwrap();
        assert_eq!(s.status, Status::Stopped);
        assert_eq!(s.build_hash, second);
    }

    /// A find is sent whole from the build it was found on, whether it's
    /// in the plan by now or not; once that build is gone, its passives
    /// alone, on today's.
    #[test]
    fn a_find_is_sent_from_the_build_it_was_found_on() {
        use pricer_core::{long_search::Find, pob::Change};
        let cache = tempfile::tempdir().unwrap();
        let build = cache.path().join("A.xml");
        let saved = include_str!("../../../fixtures/pob/build.xml");
        std::fs::write(&build, saved).unwrap();
        let find: Find = serde_json::from_str(
            r#"{"combo":{},"stage":"jewelry","score":12.5,"worker":0,"after":{"score":12.5},
                "moves":[{"kind":"passive","text":"Allocate X","change":{"kind":"alloc","node":2},
                          "gain":"","score_after":1},
                         {"kind":"item","text":"No gloves",
                          "change":{"kind":"unequip","slot":"Gloves"},"gain":"","score_after":2}],
                "tried":40,"tree_alloc":[1,2],"tree_chosen":{}}"#,
        )
        .unwrap();
        let hash = build_hash(cache.path(), &build).unwrap();
        let whole = find_to_send(cache.path(), &build, &hash, &find).unwrap();
        assert_eq!(whole.name, "A (optimizer)");
        assert_eq!(whole.xml, saved);
        assert_eq!(whole.changes, find.info().changes());
        assert_eq!(whole.note, None);

        // Put in the plan: another hash, but the same find to send, from
        // the build under the plan (else its changes would go in twice).
        let plan = crate::pob_calc::plan_file(&cache.path().join("pob-calc"), &build);
        std::fs::create_dir_all(plan.parent().unwrap()).unwrap();
        std::fs::write(&plan, "the plan").unwrap();
        let planned = build_hash(cache.path(), &build).unwrap();
        assert_ne!(planned, hash);
        let again = find_to_send(cache.path(), &build, &hash, &find).unwrap();
        assert_eq!(again, whole);
        // One the search found on the plan stands on the plan.
        let on_plan = find_to_send(cache.path(), &build, &planned, &find).unwrap();
        assert_eq!((on_plan.xml.as_str(), on_plan.note), ("the plan", None));

        // The build changed: its passives only, on the build as it is.
        std::fs::remove_file(&plan).unwrap();
        let levelled = saved.replace("level=\"90\"", "level=\"91\"");
        std::fs::write(&build, &levelled).unwrap();
        let old = find_to_send(cache.path(), &build, &hash, &find).unwrap();
        assert_eq!(old.xml, levelled);
        assert!(matches!(&old.changes[..], [Change::SetTree { nodes, .. }] if *nodes == [1, 2]));
        assert!(old.note.unwrap().starts_with("Only its passives"));
        let bare = Find {
            tree_alloc: Vec::new(),
            ..find
        };
        assert!(find_to_send(cache.path(), &build, &hash, &bare).is_err());
    }

    /// The prices (fetched each run) don't make another search; a budget
    /// does, and so does the rares' source (crafted and bought finds
    /// don't compare).
    #[test]
    fn prices_dont_make_another_search() {
        let a = OptimizeRequest {
            rares_from: RareSource::Craft,
            ..OptimizeRequest::default()
        };
        let mut b = a.clone();
        b.prices.insert("Andvarius".into(), 3.0);
        assert!(same_ask(&a, &b));
        let mut bought = b.clone();
        bought.rares_from = RareSource::Trade;
        assert!(!same_ask(&a, &bought));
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
        assert!(!asked_to_clear(&stop_path(&file)));
    }

    /// Clearing: a stopped search goes at once with its files and leaves
    /// the others; a running one is asked to, its file left to its own
    /// program; one that only says it's running goes, with the note left
    /// in case its program is alive after all.
    #[test]
    fn a_search_is_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let search = |goal: &str, status: Status, heartbeat: u64| {
            let ask = OptimizeRequest {
                goal: goal.into(),
                ..OptimizeRequest::default()
            };
            let file = state_path(dir.path(), Path::new("b.xml"), &ask);
            let mut s = LongState::new("b.xml".into(), "h".into(), ask, 5);
            (s.status, s.heartbeat) = (status, heartbeat);
            write(&file, &s).unwrap();
            for beside in ["ask.json", "log"] {
                std::fs::write(file.with_extension(beside), "x").unwrap();
            }
            file
        };
        let stopped = search("stopped", Status::Stopped, now());
        let running = search("running", Status::Running, now());
        let silent = search("silent", Status::Running, 5);

        assert!(clear(&stopped).unwrap());
        for left in ["json", "ask.json", "log", "stop"] {
            assert!(!stopped.with_extension(left).exists(), "{left}");
        }
        assert!(!clear(&running).unwrap());
        assert!(running.exists());
        assert!(asked_to_clear(&stop_path(&running)));
        assert!(clear(&silent).unwrap());
        assert!(!silent.exists());
        assert!(asked_to_clear(&stop_path(&silent)));
        assert_eq!(states(dir.path()).len(), 1, "only the running one is left");
        // Gone already (cleared twice): nothing to do, no error.
        assert!(clear(&stopped).unwrap());
    }

    /// The tick to search while playing is read from the config's file as
    /// it is now; with no file, or one that can't be read, it's off.
    #[test]
    fn the_tick_to_search_while_playing_is_read_as_it_runs() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        assert!(!plays_on(None));
        assert!(!plays_on(Some(&file)), "no file");
        let mut config = pricer_core::Config::default();
        crate::config_file::save(&file, &config).unwrap();
        assert!(!plays_on(Some(&file)), "off by default");
        config.long_search_while_playing = true;
        crate::config_file::save(&file, &config).unwrap();
        assert!(plays_on(Some(&file)));
        std::fs::write(&file, "long_search_while_playing = [").unwrap();
        assert!(!plays_on(Some(&file)), "a broken file");
    }

    /// Weapon set 2's skill as the search found it in the build is still
    /// the window's set-up; another skill, or slider place, isn't.
    #[test]
    fn a_weapon_set_search_is_told_as_the_windows_set_up() {
        use pricer_core::optimize::WeaponSets;
        let window = OptimizeRequest {
            weapon_sets: Some(WeaponSets {
                skill: "Poison Trap".into(),
                ..WeaponSets::default()
            }),
            balance: Some(0.75),
            ..OptimizeRequest::default()
        };
        let mut kept = window.clone();
        kept.weapon_sets.as_mut().unwrap().main = Some(pricer_core::pob::SkillAt {
            group: 2,
            active: 1,
        });
        assert!(!same_ask(&window, &kept));
        assert!(same_setup(&window, &kept));
        kept.balance = Some(0.5);
        assert!(!same_setup(&window, &kept));
        kept.balance = window.balance;
        kept.weapon_sets.as_mut().unwrap().skill = "Viper Strike".into();
        assert!(!same_setup(&window, &kept));
    }

    /// The same goal for two skills is two searches: they shared one file,
    /// so Continue mixed one's finds with the other's. A search kept from
    /// before it said its skill keeps its file, and is the skill's that
    /// goes on with it next.
    #[test]
    fn each_skill_has_its_own_search() {
        let dir = tempfile::tempdir().unwrap();
        let build = Path::new("b.xml");
        let of = |skill: Option<&str>| OptimizeRequest {
            skill: skill.map(str::to_owned),
            ..OptimizeRequest::default()
        };
        let path = |ask: &OptimizeRequest| state_path(dir.path(), build, ask);
        let (viper, trap) = (of(Some("Viper Strike")), of(Some("Poison Trap")));
        assert_ne!(path(&viper), path(&trap));
        assert!(!same_ask(&viper, &trap));
        // One kept from before: found by whichever skill asks first...
        let old = path(&of(None));
        let mut kept = LongState::new("b.xml".into(), "h".into(), of(None), 5);
        write(&old, &kept).unwrap();
        assert_eq!(path(&viper), old);
        assert_eq!(path(&trap), old);
        assert!(same_ask(&kept.ask, &viper));
        // ...and that skill's from then on.
        kept.ask = viper.clone();
        write(&old, &kept).unwrap();
        assert_eq!(path(&viper), old);
        assert_ne!(path(&trap), old);
        // The window tells the same without reading the file.
        let is = |file: &Path, kept: &OptimizeRequest, ask: &OptimizeRequest| {
            is_search(file, kept, dir.path(), build, ask)
        };
        assert!(is(&old, &of(None), &trap));
        assert!(is(&old, &viper, &viper));
        assert!(!is(&old, &viper, &trap));
        assert!(is(&path(&trap), &trap, &trap));
    }
}
