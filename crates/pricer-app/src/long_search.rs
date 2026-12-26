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
//! * A worker whose PoB ended by itself starts again from its cursor, the
//!   others going on meanwhile: one helper refused memory used to end the
//!   whole search (Ches, 2026-12-24, the game holding 15 GB). Short of
//!   memory it waits until there is some, for as long as that takes, so a
//!   PC with room for one worker runs one. Anything else that keeps
//!   ending it is a fault to be told, after [`TRIES`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use pricer_core::long_search::{Combo, LongAsk, LongState, Status, VERSION, WorkerState};
use pricer_core::optimize::OptimizeRequest;

use crate::optimize::{Prepared, Request};
use crate::pob_calc::stopped::{helper_stopped, out_of_memory};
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

/// Megabytes the PC must be able to give before a worker that ended for
/// want of them starts again: the about 1 GB a helper grows to, and as
/// much again left for the game.
const ROOM_TO_START: u64 = 2048;
/// With less than this left, a worker gives its helper's memory back
/// before anything is refused any: the next one refused could be the game.
/// Well under [`ROOM_TO_START`] with a helper's 1 GB added, or it would
/// start again on the memory it had just given back, over and over.
const TOO_LITTLE: u64 = 512;
/// After this long short of [`ROOM_TO_START`], [`LEAST_ROOM`] will do:
/// Windows makes its page file bigger only once a program asks for more
/// than there is, so waiting alone may never show enough.
const LONG_SHORT: Duration = Duration::from_secs(10 * 60);
const LEAST_ROOM: u64 = 1536;
/// How long a worker waits to start again: the first time, and the most it
/// grows to, doubling each time in a row.
const FIRST_WAIT: Duration = Duration::from_secs(30);
const LONGEST_WAIT: Duration = Duration::from_secs(5 * 60);
/// Stops in a row, not for want of memory, before a worker gives up.
const TRIES: u32 = 4;
/// A worker that ran this long was well: a stop after it is a first one.
const STEADY: Duration = Duration::from_secs(30 * 60);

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

/// The file that says which kind of change a running long search is to keep
/// to (steps.rs's groups, or "auto"). A worker takes it at its next tick
/// and the search deletes it, so while it's there it isn't answered yet.
pub fn focus_path(state: &Path) -> PathBuf {
    state.with_extension("focus")
}

/// The file that holds a running long search until it's gone (Ches,
/// 2026-12-26: to pause and resume a search from anywhere). A file as the
/// stop is, and not a word in the state: the search writes the state over
/// every few seconds. A pause keeps the workers, and so their memory (about
/// 1 GB each); a stop gives that back.
pub fn pause_path(state: &Path) -> PathBuf {
    state.with_extension("pause")
}

/// Asks a running long search to hold until [`resume`]d. Each worker takes
/// it up at its next tick.
pub fn ask_pause(state: &Path) -> Result<()> {
    crate::pob_calc::files::write_replacing(&pause_path(state), "pause")
}

/// Lets a search asked to pause go on (within [`PAUSE_LOOK`]).
pub fn resume(state: &Path) -> Result<()> {
    match std::fs::remove_file(pause_path(state)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("deleting {}", pause_path(state).display()))
        }
        _ => Ok(()),
    }
}

/// Asks a running long search to keep to one kind of change (none: every
/// kind).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn ask_focus(state: &Path, group: Option<pricer_core::steps::Group>) -> Result<()> {
    crate::pob_calc::files::write_replacing(&focus_path(state), group.map_or("auto", |g| g.name()))
}

/// What the focus file asks for, if it's there and is a change from `now`:
/// some kind, or every one (the inner none).
fn focus_asked(state: &Path, now: Option<&str>) -> Option<Option<&'static str>> {
    let text = std::fs::read_to_string(focus_path(state)).ok()?;
    let to = pricer_core::steps::Group::from_name(text.trim()).map(|g| g.name());
    if to == now {
        // Nothing to change (pressed twice, or pressed back in time).
        let _ = std::fs::remove_file(focus_path(state));
        return None;
    }
    Some(to)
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

/// Whether a search is running: heard from lately, and its program is
/// there. [`LongState::alive`] alone goes on saying so for five minutes
/// after a program that was ended without a word, and whoever wants to
/// start a dead search again shouldn't have to wait them out.
pub fn runs(state: &LongState, now: u64) -> bool {
    state.alive(now) && state.pid.is_none_or(crate::long_start::process_there)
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
        // A search's set-up, kept beside it, isn't a search.
        .filter(|p| !p.to_string_lossy().ends_with(".ask.json"))
        .filter_map(|p| read(&p).map(|s| (p, s)))
        .collect();
    list.sort_by_key(|b| std::cmp::Reverse(b.1.heartbeat));
    list
}

/// "Keep searching from here": lays down the long search of `ask` with the
/// quick answer `best` already in it, so that when it's started it goes on
/// from that answer instead of working it out again (an hour on Ches's full
/// set-up). It's written as a stopped search that got that far, which
/// [`run`] goes on with as it does any: nothing there has to know where the
/// answer came from. `xml` is the build's text `best` is changes to,
/// `label` the goal in words until the search names it itself.
///
/// False, and nothing written, when it wouldn't be right to: the set-up has
/// a search already (its finds are never written over), the build isn't
/// what the answer was found on, or the set-up names a second weapon set
/// (the search fills in where that skill sits, which changes the file's
/// name: this one would be left lying beside it).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn begin_from(
    cache_dir: &Path,
    build: &Path,
    ask: &OptimizeRequest,
    xml: &str,
    best: &pricer_core::optimize::OptimizeInfo,
    label: &str,
) -> Result<bool> {
    let file = state_path(cache_dir, build, ask);
    let Some(last) = best.moves.last() else {
        return Ok(false);
    };
    let hash = build_hash(cache_dir, build).context("can't read the build")?;
    // (A file that's there but can't be read is an older or newer version's:
    // left alone too.)
    if ask.weapon_sets.is_some() || file.exists() || hash_with_plan(xml, "") != hash {
        return Ok(false);
    }
    let now = now();
    let mut state = LongState::new(build.display().to_string(), hash, ask.clone(), now);
    state.goal_label = label.to_owned();
    state.before = best.before.clone();
    state.status = Status::Stopped;
    state.add_find(
        pricer_core::long_search::Find {
            combo: Combo::default(),
            stage: "seed".into(),
            score: last.score_after,
            worker: 0,
            before: None,
            tried: best.tried,
            found_at: now,
            after: best.after.clone(),
            moves: best.moves.clone(),
            tree_alloc: best.tree_alloc.clone(),
            tree_chosen: best.tree_chosen.clone(),
            tree_weapon_sets: best.tree_weapon_sets.clone(),
            start: best.goal_start.or(best.before.as_ref().map(|b| b.score)),
        },
        now,
    );
    write(&file, &state)?;
    Ok(true)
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
    for beside in ["ask.json", "log", "old.log", "focus", "pause"] {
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
    // Where the fight's length came from changes nothing about the search.
    if let Some(rotation) = &mut r.rotation {
        rotation.fight_timed = false;
    }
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
    /// The memory left, in MB ([`crate::free_memory::left_mb`]; a test
    /// says its own), and how long the first wait to start again is.
    pub memory_left: fn() -> Option<u64>,
    pub first_wait: Duration,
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
            memory_left: crate::free_memory::left_mb,
            first_wait: FIRST_WAIT,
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
    /// How many workers there are, and those whose helper ended: waiting to
    /// start again (true: for memory), or given up on.
    all: u32,
    waiting: BTreeMap<u32, bool>,
    gave_up: u32,
    /// When the build was last looked at, the changed hash seen and since
    /// when (it must stay [`SETTLE`]), the hash the workers are ending
    /// for, and one that couldn't be loaded (not tried again).
    looked: Instant,
    seen: Option<(String, Instant)>,
    rebuild: Option<String>,
    refused: Option<String>,
    /// The kind of change to keep to from here on (the inner none: every
    /// kind), which the workers are ending for, and whether that's because
    /// the one it was at ran out of things to try.
    refocus: Option<(Option<&'static str>, bool)>,
}

/// Says every few seconds that the search lives, until dropped. The
/// workers say so only between steps, and one step over whole passive
/// trees can take minutes: the window then called a running search ended,
/// took its Stop away and offered to start it a second time (Ches's PC,
/// 2026-12-24).
struct Beat {
    end: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Beat {
    fn start(shared: &Arc<Mutex<Shared>>, every: Duration) -> Result<Beat> {
        let end = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (ended, shared) = (Arc::clone(&end), Arc::clone(shared));
        let thread = std::thread::Builder::new()
            .name("long-search-beat".into())
            .spawn(move || {
                loop {
                    // Parked, not asleep: Drop wakes it at once.
                    std::thread::park_timeout(every);
                    if ended.load(std::sync::atomic::Ordering::Acquire) {
                        return;
                    }
                    let mut sh = shared
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    sh.state.heartbeat = now();
                    sh.save(false);
                }
            })
            .context("starting the long search's heartbeat")?;
        Ok(Beat {
            end,
            thread: Some(thread),
        })
    }
}

impl Drop for Beat {
    fn drop(&mut self) {
        self.end.store(true, std::sync::atomic::Ordering::Release);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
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
        if self.paused == 0 && self.at_work() > 0 {
            self.state.seconds += spent;
        }
    }

    fn at_work(&self) -> u32 {
        let away = u32::try_from(self.waiting.len()).unwrap_or(u32::MAX);
        self.all.saturating_sub(self.gave_up.saturating_add(away))
    }

    /// A worker ends for good; the others go on without it.
    fn give_up(&mut self) {
        self.count_time();
        self.gave_up += 1;
        self.set_trouble();
        self.save(true);
    }

    /// Says in the state what holds the workers up (see [`trouble_text`]).
    fn set_trouble(&mut self) {
        let for_memory = self.waiting.values().any(|m| *m);
        self.state.trouble = if self.waiting.is_empty() && self.gave_up == 0 {
            None
        } else {
            Some(trouble_text(
                self.all,
                self.at_work(),
                !self.waiting.is_empty(),
                for_memory,
            ))
        };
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
    /// Another kind of change to keep to: every worker starts again from
    /// the best build any of them found.
    Refocus,
    /// The PC is nearly out of memory: this worker gives its own back, and
    /// waits (never the answer of a worker's thread: it starts again).
    Memory,
}

/// How long to wait before starting a worker's helper again after it ended
/// by itself for the `in_a_row`th time. None: give up. Never for want of
/// memory: the game closes at the end of the evening, and a search left
/// for days should be going again when it does.
fn wait_after(for_memory: bool, in_a_row: u32, first: Duration) -> Option<Duration> {
    if !for_memory && in_a_row >= TRIES {
        return None;
    }
    let doubled = first.saturating_mul(1 << in_a_row.saturating_sub(1).min(10));
    Some(doubled.min(LONGEST_WAIT))
}

/// What holds the search up, for its card: `at_work` of its `all` workers
/// searching, others waiting to start again (`for_memory`, or after a
/// fault) or given up on.
fn trouble_text(all: u32, at_work: u32, waiting: bool, for_memory: bool) -> String {
    let mut text = if for_memory {
        "Your PC is short of free memory.".to_owned()
    } else {
        "Path of Building stopped unexpectedly.".to_owned()
    };
    if at_work > 0 {
        text += &format!(" {at_work} of {all} workers still searching");
        text += if waiting {
            "; the rest start again by themselves."
        } else {
            "."
        };
    } else if for_memory {
        text += " The search goes on by itself once there is enough; nothing found is lost.";
    } else {
        text += " It's being started again; nothing found is lost.";
    }
    text
}

/// Holds a worker until its helper may start again: `wait` long, then
/// (`memory_left`) until the PC has room for it. Some: the search ends or
/// starts over meanwhile, and the worker with it.
fn hold(
    shared: &Mutex<Shared>,
    wait: Duration,
    memory_left: Option<fn() -> Option<u64>>,
    ends: &dyn Fn() -> Option<Ending>,
) -> Option<Ending> {
    let from = Instant::now();
    loop {
        if let Some(ending) = ends() {
            return Some(ending);
        }
        {
            // Still alive, for the window.
            let mut sh = shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            sh.state.heartbeat = now();
            sh.count_time();
            sh.save(false);
            if sh.rebuild.is_some() {
                return Some(Ending::Rebuild);
            }
            if sh.refocus.is_some() {
                return Some(Ending::Refocus);
            }
        }
        // (Memory that can't be told is tried for.)
        let needs = if from.elapsed() >= LONG_SHORT {
            LEAST_ROOM
        } else {
            ROOM_TO_START
        };
        let room = memory_left.is_none_or(|left| left().is_none_or(|mb| mb >= needs));
        if from.elapsed() >= wait && room {
            return None;
        }
        std::thread::sleep(SEED_LOOK.min(wait));
    }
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
    // Bought rares, as the optimizer's (optimize.rs: the app's Pricer, its
    // limiter shared with all it sends, rule 4): one shop for every
    // worker, so their searches queue behind one another rather than go
    // out at once. The driver asks once a slot per run; a search the
    // limiter holds back is asked again later (driver.lua listings_for).
    crate::optimize::trade_as_set(&mut ask, priced.as_ref(), &req.config);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let shop: Option<Arc<std::sync::Mutex<crate::optimize::RareShop>>> =
        if ask.asks_the_trade_site() {
            let pricer = pricer_net::pricer::Pricer::new(
                &req.config,
                &req.cache_dir,
                &crate::check::endpoints(),
            );
            // Only buying rares can't do without it (no contact email set):
            // a unique whose copies differ just goes unpriced.
            let pricer = match pricer {
                Err(e) if ask.buys_rares() => return Err(e.into()),
                other => other.ok(),
            };
            pricer.map(|pricer| {
                Arc::new(std::sync::Mutex::new(crate::optimize::RareShop {
                    pricer: Arc::new(pricer),
                    handle: runtime.handle().clone(),
                    cache_dir: req.cache_dir.clone(),
                    contact: req.config.contact_email.clone(),
                    want: req.config.trader_listings as usize,
                    currency: ask.currency.clone(),
                    copies: crate::optimize::copies_kept(),
                }))
            })
        } else {
            None
        };
    let hash = build_hash(&req.cache_dir, &path).context("can't read the build")?;
    let file = state_path(&req.cache_dir, &path, &ask);
    let stop = stop_path(&file);
    let _ = std::fs::remove_file(&stop);
    let _ = std::fs::remove_file(focus_path(&file));
    // Starting it says go, whatever was asked of its last run.
    resume(&file)?;
    let started_at = now();
    let workers = long.workers.unwrap_or_else(default_workers).max(1);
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
            if runs(&s, started_at) {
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
                let again = s.build_changed(hash.clone(), started_at);
                eprintln!(
                    "the build changed since the last run: its {} finds are tried again on it",
                    again.len()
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
            // (Counted by `workers` for a search kept from before the number
            // was: one stopped in its first hour then lost that hour, as
            // only its first worker had said anything.)
            let had = s.worker_count.map_or(s.workers.len(), |n| n as usize);
            if !s.workers.is_empty() && had != workers as usize {
                let tried = s.tried();
                s.workers.clear();
                s.workers.insert(
                    0,
                    WorkerState {
                        tried,
                        ..WorkerState::default()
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
    // Finds of a version that knew less of what the game allows.
    let again = state.check_rules(started_at);
    if again > 0 {
        eprintln!("{again} finds of an older version are tried again by this one's rules");
    }
    state.ask = ask.clone();
    state.goal_label = goal_label.clone();
    state.points = spare_points.zip(used_points).map(|(a, b)| [a, b]);
    if before.is_some() {
        state.before = before;
    }
    // A kind it was kept to when it stopped is gone on with, unless the
    // set-up it has now leaves nothing of it to change.
    if let Some(f) = &state.focus
        && !pricer_core::steps::Group::from_name(f).is_some_and(|g| g.asked(&ask))
    {
        state.refocus(None, false);
    }
    state.takes_focus = true;
    state.takes_pause = true;
    state.on_hold = false;
    state.worker_count = Some(workers);
    state.never_pauses = !long.pause;
    state.status = Status::Running;
    state.error = None;
    state.trouble = None;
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
        all: workers,
        waiting: BTreeMap::new(),
        gave_up: 0,
        looked: Instant::now(),
        seen: None,
        rebuild: None,
        refused: None,
        refocus: None,
    }));
    let beat = Beat::start(&shared, Duration::from_secs(10))?;
    let deadline = long
        .hours
        .map(|h| Instant::now() + Duration::from_secs_f64((h * 3600.0).max(0.0)));
    let calc_dir = req.cache_dir.join("pob-calc");
    let title = req.config.window_title.clone();
    let mut errors: Vec<String> = Vec::new();
    loop {
        let refresh_at = Instant::now() + Duration::from_secs(REFRESH_HOURS * 3600);
        // The old finds not tried on this build yet, from this change or
        // left by a run that ended first.
        let (rescore, focus) = {
            let mut sh = shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            sh.waiting.clear();
            sh.gave_up = 0;
            // Kept to a kind that's over in minutes, every worker would do
            // the same work: one does it.
            let kept_to = sh.state.focus.as_deref();
            let kept_to = kept_to.and_then(pricer_core::steps::Group::from_name);
            sh.all = match kept_to {
                Some(g) if !g.endless(&ask) => 1,
                _ => workers,
            };
            sh.state.workers.values_mut().for_each(WorkerState::away);
            sh.set_trouble();
            (sh.state.to_retry(), sh.state.focus.clone())
        };
        let at_once = match &focus {
            Some(_) => {
                shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .all
            }
            None => workers,
        };
        // One worker, started with what it's to do (from the state as it is
        // then: the seed, when one is known, or the find it goes on from).
        let spawn = |w: u32| -> Result<std::thread::JoinHandle<Result<Ending>>> {
            // Each worker tries again its share of the old finds.
            let share: Vec<Combo> = rescore
                .iter()
                .enumerate()
                .filter(|(i, _)| *i as u32 % at_once == w)
                .map(|(_, c)| c.clone())
                .collect();
            let tick_seconds = long.tick_seconds;
            let (memory_left, first_wait) = (long.memory_left, long.first_wait);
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
            let (file, focus) = (file.clone(), focus.clone());
            let handle = std::thread::Builder::new()
                .name(format!("long-search-{w}"))
                .spawn(move || -> Result<Ending> {
                    let lock = || {
                        shared
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                    };
                    // Times in a row its helper ended by itself.
                    let mut in_a_row = 0;
                    loop {
                        let began = Instant::now();
                        // How it ends when nothing ends it: the whole search
                        // stops there; one kept to a kind of change has
                        // nothing left of it to try.
                        let mut ending = match focus {
                            Some(_) => Ending::Refocus,
                            None => Ending::Stop,
                        };
                        // From where this worker is by now, and with what's
                        // still to be tried again: the same for the first
                        // start and any after.
                        let long_ask = {
                            let sh = lock();
                            let waiting = sh.state.to_retry();
                            LongAsk {
                                workers: at_once,
                                rescore: share
                                    .iter()
                                    .filter(|c| waiting.contains(c))
                                    .cloned()
                                    .collect(),
                                tick_seconds,
                                ..sh.state.ask_of(w)
                            }
                        };
                        let ran = (|| -> Result<()> {
                            let mut calc = Calc::start_with(&pob, &calc_dir, true)?;
                            calc.load(&path)?;
                            let held = pause_path(&file);
                            let must_pause = || {
                                held.exists()
                                    || pause
                                        && game_in_front(&title)
                                        && !plays_on(config_file.as_deref())
                            };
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
                                                    .map(|g| format!(" ({g} over your build)"))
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
                                    LongEvent::TriedAgain(combo) => {
                                        sh.state.tried_again(&combo);
                                        sh.save(true);
                                        true
                                    }
                                    LongEvent::Tick { cursor, tried } => {
                                        sh.count_time();
                                        let before = sh.tried_before.get(&w).copied().unwrap_or(0);
                                        let entry = sh.state.workers.entry(w).or_default();
                                        // A step just begun is told at once,
                                        // for the window to name it.
                                        let was = entry.step().map(str::to_owned);
                                        entry.at(focus.as_deref(), cursor);
                                        entry.tried = before + tried;
                                        let moved = entry.step().map(str::to_owned) != was;
                                        sh.save(moved);
                                        let asked_stop = |deadline: Option<Instant>| {
                                            stop.exists()
                                                || deadline.is_some_and(|d| Instant::now() >= d)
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
                                        // Another kind of change asked for
                                        // (or this one over): all end too.
                                        if sh.refocus.is_none()
                                            && let Some(to) = focus_asked(&file, focus.as_deref())
                                        {
                                            sh.refocus = Some((to, false));
                                        }
                                        if sh.refocus.is_some() {
                                            ending = Ending::Refocus;
                                            return false;
                                        }
                                        if memory_left().is_some_and(|mb| mb < TOO_LITTLE) {
                                            ending = Ending::Memory;
                                            sh.save(true);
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
                                                    if sh.seen.as_ref().is_none_or(|(s, _)| *s != h)
                                                    {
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
                                            sh.state.on_hold = held.exists();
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
                                                    let mut sh = shared.lock().unwrap_or_else(
                                                        std::sync::PoisonError::into_inner,
                                                    );
                                                    sh.state.heartbeat = now();
                                                    // Asked while the game had
                                                    // paused it, or resumed with
                                                    // the game in front.
                                                    let on_hold = held.exists();
                                                    let changed = sh.state.on_hold != on_hold;
                                                    sh.state.on_hold = on_hold;
                                                    sh.save(changed);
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
                                            sh.state.on_hold = sh.paused > 0 && held.exists();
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
                            let mut search =
                                |query: &serde_json::Value, budget: Option<f64>| match &shop {
                                    Some(shop) => shop
                                        .lock()
                                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                                        .search(query, budget),
                                    None => Err(crate::pob_calc::RareSearchError {
                                        message: "the trade site is not at hand".into(),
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
                            Ok(())
                        })();
                        let for_memory = match &ran {
                            Ok(()) if ending != Ending::Memory => {
                                if ending == Ending::Refocus {
                                    // (Ended by itself: over, back to all.)
                                    lock().refocus.get_or_insert((None, true));
                                }
                                return Ok(ending);
                            }
                            Ok(()) => true,
                            // PoB's own no (the build has no such skill) would
                            // be the same again.
                            Err(e) if !helper_stopped(e) => {
                                lock().give_up();
                                return ran.map(|()| ending);
                            }
                            Err(e) => out_of_memory(e),
                        };
                        if began.elapsed() >= STEADY {
                            in_a_row = 0;
                        }
                        in_a_row += 1;
                        let Some(wait) = wait_after(for_memory, in_a_row, first_wait) else {
                            lock().give_up();
                            return ran.map(|()| ending);
                        };
                        {
                            let mut sh = lock();
                            eprintln!(
                                "{}  worker {} stopped ({}); starting it again in {}{}",
                                clock(sh.state.seconds as u64),
                                w + 1,
                                ran.as_ref().map_or_else(
                                    |e| format!("{e:#}"),
                                    |()| "the PC is nearly out of memory".into()
                                ),
                                clock(wait.as_secs()),
                                if for_memory {
                                    ", once there is memory for it"
                                } else {
                                    ""
                                },
                            );
                            // Its helper counts its calculations from nothing.
                            let tried = sh.state.workers.get(&w).map_or(0, |s| s.tried);
                            if let Some(s) = sh.state.workers.get_mut(&w) {
                                s.away();
                            }
                            sh.tried_before.insert(w, tried);
                            sh.count_time();
                            sh.waiting.insert(w, for_memory);
                            sh.set_trouble();
                            sh.save(true);
                        }
                        let ended = hold(&shared, wait, for_memory.then_some(memory_left), &|| {
                            if stop.exists() || deadline.is_some_and(|d| Instant::now() >= d) {
                                Some(Ending::Stop)
                            } else {
                                (Instant::now() >= refresh_at).then_some(Ending::Refresh)
                            }
                        });
                        let mut sh = lock();
                        sh.count_time();
                        sh.waiting.remove(&w);
                        sh.set_trouble();
                        sh.save(true);
                        if let Some(ending) = ended {
                            return Ok(ending);
                        }
                    }
                })
                .context("starting a long search worker")?;
            Ok(handle)
        };
        // The seed found already on this build (none after a change: the
        // build's first worker works it out again).
        let seed_known = || {
            let sh = shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            sh.state.seed.is_some()
        };
        let mut handles = Vec::new();
        // Without a seed, the first worker works it out and the others
        // wait for it, then put it in (rather than each work out the same
        // answer: an hour on Ches's build). Kept to one kind of change, none
        // is needed: that starts from the best there is.
        let first = if focus.is_some() || seed_known() {
            at_once
        } else {
            1
        };
        for w in 0..first {
            handles.push(spawn(w)?);
        }
        if first < at_once {
            loop {
                std::thread::sleep(SEED_LOOK);
                if seed_known() {
                    for w in first..at_once {
                        handles.push(spawn(w)?);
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
                Ok(Ok(Ending::Stop | Ending::Memory | Ending::Refocus)) => {}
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
        let stopped = stop.exists() || deadline.is_some_and(|d| Instant::now() >= d);
        let refocused = {
            let mut sh = shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut to = sh.refocus.take();
            let mut failed = false;
            // A find it couldn't start from (an edit PoB no longer takes)
            // would end the search each time it was continued. The whole
            // search can still start from the optimizer's own answer.
            if to.is_none()
                && !stopped
                && errors.len() as u32 >= at_once
                && (focus.is_some() || sh.state.base.is_some())
            {
                eprintln!(
                    "couldn't go on from the best find ({}); on with the whole search",
                    errors.join("; ")
                );
                to = Some((None, false));
                failed = true;
                errors.clear();
            }
            if let Some((to, over)) = to {
                sh.state.refocus(to, over);
                if failed {
                    sh.state.base = None;
                }
                println!(
                    "{}  on with {}",
                    clock(sh.state.seconds as u64),
                    to.unwrap_or("every kind of change")
                );
                sh.save(true);
                // After it's written: the window takes the file going as
                // the sign that what it asked for shows in the state.
                let _ = std::fs::remove_file(focus_path(&file));
                true
            } else {
                false
            }
        };
        if !(refresh || rebuild || refocused) || stopped || errors.len() as u32 >= workers {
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
            match crate::optimize::prepare_with(&req, Some(&ask.prices)) {
                Ok(Some(p)) => {
                    drop(p.calc);
                    let hash = build_hash(&req.cache_dir, &path).or(target);
                    let mut new_ask = p.ask;
                    new_ask.rares_from = ask.rares_from;
                    new_ask.seconds = 0;
                    // As the shop was opened (it prices listings in it).
                    new_ask.currency = ask.currency.clone();
                    // Lost with the first change of the build until
                    // 2026-12-24: listings were then searched for as
                    // "securable", whatever the settings say.
                    new_ask.trade_status = ask.trade_status.clone();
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
                        sh.state.build_changed(hash, now());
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
                        sh.state.retry.len()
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
                    // (For want of memory, it's tried again: nothing is
                    // wrong with the build.)
                    if !out_of_memory(&e) {
                        sh.refused = build_hash(&req.cache_dir, &path);
                    }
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
            && let Ok(Some(p)) = crate::optimize::unique_prices(&req, &ask)
        {
            ask.prices = p.prices;
        }
        errors.clear();
    }
    // Read before the stop file goes: it says whether to keep what was
    // found.
    let clear = asked_to_clear(&stop);
    let asked = stop.exists() || deadline.is_some_and(|d| Instant::now() >= d);
    let _ = std::fs::remove_file(&stop);
    // Before the state is locked (its thread locks it too) and before a
    // cleared search's file goes, which it would write again.
    drop(beat);
    let mut sh = shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    sh.count_time();
    sh.state.pid = None;
    sh.state.trouble = None;
    sh.state.on_hold = false;
    let _ = std::fs::remove_file(pause_path(&file));
    sh.state.heartbeat = now();
    // Any error it ended with, unless someone ended it: when the first
    // worker failed before the others were started, it said "Stopped" and
    // not why.
    if !errors.is_empty() && !asked {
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
        // One kind of change alone (steps.rs's groups), and before any of
        // it is found.
        "focus" => "one kind of change alone",
        "passives" => "only passives",
        "gear" => "only gear",
        "gems" => "only gems",
        "runes" => "only runes & anoints",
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

pub fn print_state(state: &LongState, at: u64) {
    let status = if runs(state, at) {
        match state.status {
            Status::Paused if state.on_hold => "paused (as asked)".to_owned(),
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
    if let Some(f) = &state.focus {
        println!("  kept to: {f}");
    }
    if let Some(step) = state.step() {
        let steps = pricer_core::steps::long_steps(&state.ask);
        println!("  {}", pricer_core::steps::line(&steps, step));
    }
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
    let gain = |score: f64| {
        state
            .gain_text(score)
            .map(|g| format!(" ({g} over the build)"))
            .unwrap_or_default()
    };
    if let Some(text) = &state.trouble {
        println!("  {text}");
    }
    if let Some(start) = state.start() {
        println!(
            "  the build as it is: {}",
            pricer_core::pob::thousands(start)
        );
    }
    match &state.seed {
        Some(seed) => println!(
            "  the optimizer's answer: {}{}",
            pricer_core::pob::thousands(seed.score),
            gain(seed.score)
        ),
        None => println!("  the optimizer's answer isn't in yet"),
    }
    if !state.retry.is_empty() {
        println!(
            "  {} finds from before the build changed still to be tried again",
            state.retry.len()
        );
    }
    for (i, f) in state.top.iter().enumerate() {
        println!(
            "  {:>2}. {}{}  ({})",
            i + 1,
            pricer_core::pob::thousands(f.score),
            gain(f.score),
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
                    "    {}  {}{}  {}{}",
                    ago(t.at, at),
                    pricer_core::pob::thousands(t.score),
                    t.gain_text().map(|g| format!(" ({g})")).unwrap_or_default(),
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

    /// A search whose workers say nothing for minutes still reads as
    /// running, and nothing is written once it has ended: a cleared
    /// search's file would come back.
    #[test]
    fn a_search_says_it_lives_while_its_workers_are_busy() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.json");
        // Heard from last long ago, and due to be written.
        let state = LongState::new("b.xml".into(), "h".into(), OptimizeRequest::default(), 5);
        let long_ago = Instant::now()
            .checked_sub(SAVE_EVERY)
            .unwrap_or_else(Instant::now);
        let shared = Arc::new(Mutex::new(Shared {
            state,
            file: file.clone(),
            saved: long_ago,
            tried_before: BTreeMap::new(),
            counted: Instant::now(),
            paused: 0,
            all: 1,
            waiting: BTreeMap::new(),
            gave_up: 0,
            looked: Instant::now(),
            seen: None,
            rebuild: None,
            refused: None,
            refocus: None,
        }));
        let beat = Beat::start(&shared, Duration::from_millis(5)).unwrap();
        let started = Instant::now();
        while !file.exists() && started.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(read(&file).unwrap().alive(now()));
        drop(beat);
        std::fs::remove_file(&file).unwrap();
        shared.lock().unwrap().saved = long_ago;
        std::thread::sleep(Duration::from_millis(50));
        assert!(!file.exists());
    }

    /// "Keep searching from here": the quick answer is laid down as the
    /// search's own, so it isn't worked out again; never over a search kept
    /// already, nor on a build it isn't of.
    #[test]
    fn a_search_begins_from_the_quick_answer() {
        let cache = tempfile::tempdir().unwrap();
        let build = cache.path().join("b.xml");
        let xml = "<PathOfBuilding2>\n<Build level=\"50\"/>\n</PathOfBuilding2>\n";
        std::fs::write(&build, xml).unwrap();
        let ask = OptimizeRequest::default();
        let best: pricer_core::optimize::OptimizeInfo = serde_json::from_value(serde_json::json!({
            "goal_start": 100.0,
            "moves": [{"kind": "passive", "text": "Take it", "gain": "+20%", "score_after": 120.0,
                       "change": {"kind": "alloc", "node": 7}}],
            "tree_alloc": [7],
        }))
        .unwrap();
        let begin = |xml: &str, ask: &OptimizeRequest| {
            begin_from(cache.path(), &build, ask, xml, &best, "DPS").unwrap()
        };
        assert!(!begin("<PathOfBuilding2/>", &ask), "another build's");
        let sets = OptimizeRequest {
            weapon_sets: Some(Default::default()),
            ..OptimizeRequest::default()
        };
        assert!(!begin(xml, &sets));
        assert!(states(cache.path()).is_empty());
        assert!(begin(xml, &ask));
        let kept = read(&state_path(cache.path(), &build, &ask)).unwrap();
        // What `run` asks of a search to go on with.
        assert_eq!(kept.version, VERSION);
        assert!(same_ask(&kept.ask, &ask) && !kept.alive(now()));
        assert_eq!(
            Some(kept.build_hash.clone()),
            build_hash(cache.path(), &build)
        );
        assert_eq!(
            pricer_core::long_search::LongSeed::of(kept.seed.as_ref().unwrap())
                .changes
                .len(),
            1
        );
        assert_eq!(kept.gain_text(120.0).as_deref(), Some("+20.0%"));
        assert_eq!(kept.tally.len(), 1);
        assert!(!begin(xml, &ask), "written over a search kept already");
    }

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
        let config = pricer_core::config::Config {
            listing_status: pricer_core::config::ListingStatus::Available,
            ..Default::default()
        };
        // Quick: uniques alone (the rest makes a polish slow).
        let ask = OptimizeRequest {
            gems: false,
            passives: false,
            rares: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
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
            fight: None,
            ask_file: None,
            next_buys: false,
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
        // Bought rares are still searched for as the settings say (the
        // status was dropped with the first build until 2026-12-24).
        assert_eq!(s.ask.trade_status, "available");
        let (file, _) = the_search().unwrap();
        ask_stop(&file).unwrap();
        runner.join().unwrap().unwrap();
        let s = read(&file).unwrap();
        assert_eq!(s.status, Status::Stopped);
        assert_eq!(s.build_hash, second);
    }

    /// Continue on a search whose best find, and the start it all stands
    /// on, refunded a passive the off-hand needs (one kept from before
    /// v0.1.240; a friend of Ches's had one, 2026-12-26): its score is of a
    /// build that can't be, and nothing true would ever have beaten it.
    #[test]
    #[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
    fn going_on_drops_finds_that_empty_the_off_hand() {
        use crate::pob_calc::tests::optimizer::{TWO_HANDER, hold_two_handers};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let cache = tempfile::tempdir().unwrap();
        let build = cache.path().join("build.xml");
        std::fs::write(&build, include_str!("../../../fixtures/pob/build.xml")).unwrap();
        let giants_blood = {
            let pob = crate::pob_calc::find(&dir).unwrap();
            let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
            calc.load(&build).unwrap();
            let id = hold_two_handers(&mut calc, TWO_HANDER);
            calc.save(false).unwrap();
            id
        };
        let ask = OptimizeRequest {
            gems: false,
            items: false,
            rares: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            points: 0,
            respec: 3,
            ..OptimizeRequest::default()
        };
        let go = |fresh: bool| {
            let req = Request {
                config: pricer_core::config::Config::default(),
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
                fight: None,
                ask_file: None,
                next_buys: false,
                json: false,
            };
            let long = LongRun {
                workers: Some(1),
                hours: Some(40.0 / 3600.0),
                fresh,
                pause: false,
                tick_seconds: Some(0.5),
                ..LongRun::default()
            };
            run(req, long).unwrap();
            states(cache.path()).into_iter().next().unwrap()
        };
        let (file, mut s) = go(true);
        let seed = s.seed.clone().expect("a seed");
        assert!(seed.tree_alloc.contains(&giants_blood));
        // As the older version left it.
        const WRONG: f64 = 1e12;
        let mut wrong = seed.clone();
        wrong.tree_alloc.retain(|id| *id != giants_blood);
        wrong.score = WRONG;
        s.rules = 0;
        s.seed = Some(wrong.clone());
        wrong.stage = "trees".into();
        wrong.score = WRONG * 2.0;
        s.top = vec![wrong];
        if let Some(c) = s.workers.get_mut(&0).unwrap().cursor.as_object_mut() {
            c.insert("best".into(), (WRONG * 2.0).into());
        }
        write(&file, &s).unwrap();
        let (_, s) = go(false);
        println!(
            "{:?} {:?} {:?}",
            s.seed.as_ref().map(|f| f.score),
            s.best(),
            s.tally
        );
        assert!(
            s.best().is_none_or(|b| b < WRONG),
            "the wrong find stays on top"
        );
        let again = s.seed.expect("the start worked out again");
        assert!(again.score < WRONG);
        assert!(again.tree_alloc.contains(&giants_blood));
    }

    /// Told to keep to one kind of change and then another while it runs
    /// (Ches, 2026-12-24): each goes on from the best build found, never
    /// changes what it wasn't asked to, and the ones that run out of things
    /// to try go back to the whole search by themselves.
    #[test]
    #[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
    fn a_running_long_search_keeps_to_what_its_told() {
        use pricer_core::steps::Group;
        std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let cache = tempfile::tempdir().unwrap();
        let build = cache.path().join("build.xml");
        std::fs::write(&build, include_str!("../../../fixtures/pob/build.xml")).unwrap();
        let req = Request {
            config: pricer_core::config::Config::default(),
            cache_dir: cache.path().to_owned(),
            file: Some(build),
            ask: OptimizeRequest {
                rares: false,
                anoints: false,
                jewels: false,
                socketables: false,
                flasks: false,
                points: 6,
                ..OptimizeRequest::default()
            },
            prices: None,
            save_prices: None,
            always: Vec::new(),
            find_passive: None,
            rotation: None,
            pack: None,
            layout: None,
            fight: None,
            ask_file: None,
            next_buys: false,
            json: false,
        };
        let runner = std::thread::spawn(move || {
            run(
                req,
                LongRun {
                    workers: Some(2),
                    fresh: true,
                    pause: false,
                    tick_seconds: Some(1.0),
                    ..LongRun::default()
                },
            )
        });
        let wait = |what: &str, f: &dyn Fn(&LongState) -> bool| {
            let started = Instant::now();
            loop {
                if let Some((_, s)) = states(cache.path()).into_iter().next() {
                    if f(&s) {
                        println!(
                            "{:>4.0} s  {what}: best {:?}, focus {:?}, step {:?}, {:?}",
                            s.seconds,
                            s.best(),
                            s.focus,
                            s.step(),
                            s.foci
                        );
                        return s;
                    }
                    assert!(s.error.is_none(), "{what}: {:?}", s.error);
                }
                assert!(started.elapsed() < Duration::from_secs(600), "{what}");
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        let best = |s: &LongState| s.start_from().map(|f| f.score);
        // Before the optimizer's own answer is in, already.
        let s = wait("a step named", &|s| s.step().is_some());
        assert!(s.takes_focus);
        let (file, _) = states(cache.path()).into_iter().next().unwrap();
        ask_focus(&file, Some(Group::Gear)).unwrap();
        let s = wait("gear found something", &|s| {
            s.focus.as_deref() == Some("gear") && s.foci["gear"].last.is_some()
        });
        assert!(s.seed.is_none(), "the whole search isn't run meanwhile");
        assert!(
            s.top[0].moves.iter().all(|m| m.kind == "item"),
            "{:#?}",
            s.top[0]
        );
        let gear = best(&s);

        ask_focus(&file, Some(Group::Passives)).unwrap();
        let s = wait("passives found something", &|s| {
            s.focus.as_deref() == Some("passives") && s.foci["passives"].last.is_some()
        });
        assert!(best(&s) > gear, "{:?} after {gear:?}", best(&s));
        assert!(!focus_path(&file).exists());
        // The gear found is still in the build.
        let kinds: std::collections::BTreeSet<&str> =
            s.top[0].moves.iter().map(|m| m.kind.as_str()).collect();
        assert!(
            kinds.contains("item") && kinds.contains("passive"),
            "{kinds:?}"
        );
        assert!(!kinds.contains("gem"), "{kinds:?}");
        let passives = best(&s);

        // Gems run out, and the whole search takes over from there.
        ask_focus(&file, Some(Group::Gems)).unwrap();
        let s = wait("gems over, back to everything", &|s| {
            s.focus.is_none() && s.foci.get("gems").is_some_and(|n| n.over)
        });
        assert!(best(&s) >= passives);
        let from = best(&s);
        let s = wait("the optimizer's own answer, from there", &|s| {
            s.seed.is_some()
        });
        assert!(s.seed.as_ref().map(|f| f.score) >= from, "{:?}", s.seed);
        let s = wait("both workers on the whole search", &|s| {
            s.workers.len() == 2
                && s.workers
                    .values()
                    .all(|w| w.focus.is_none() && w.step().is_some())
        });
        assert!(s.alive(now()));
        ask_stop(&file).unwrap();
        runner.join().unwrap().unwrap();
        assert_eq!(read(&file).unwrap().status, Status::Stopped);
    }

    /// A quick answer that changes nothing still starts the other workers:
    /// with one, the rest waited for a seed that never came, and the search
    /// went on for days with one worker, until 2026-12-24.
    #[test]
    #[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
    fn every_worker_starts_when_the_quick_answer_changes_nothing() {
        std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let cache = tempfile::tempdir().unwrap();
        let build = cache.path().join("build.xml");
        std::fs::write(&build, include_str!("../../../fixtures/pob/build.xml")).unwrap();
        // The one unique within the budget does nothing for damage: nothing
        // to change, but combinations to try.
        let prices = cache.path().join("prices.json");
        std::fs::write(
            &prices,
            r#"{"league": "Test", "currency": "exalted", "prices": {"Candlemaker": 1.0}}"#,
        )
        .unwrap();
        let req = Request {
            config: pricer_core::config::Config::default(),
            cache_dir: cache.path().to_owned(),
            file: Some(build),
            ask: OptimizeRequest {
                gems: false,
                passives: false,
                rares: false,
                anoints: false,
                jewels: false,
                socketables: false,
                flasks: false,
                budget: 10.0,
                ..OptimizeRequest::default()
            },
            prices: Some(prices),
            save_prices: None,
            always: Vec::new(),
            find_passive: None,
            rotation: None,
            pack: None,
            layout: None,
            fight: None,
            ask_file: None,
            next_buys: false,
            json: false,
        };
        let runner = std::thread::spawn(move || {
            run(
                req,
                LongRun {
                    workers: Some(2),
                    fresh: true,
                    pause: false,
                    tick_seconds: Some(1.0),
                    ..LongRun::default()
                },
            )
        });
        let started = Instant::now();
        let (file, s) = loop {
            std::thread::sleep(Duration::from_millis(500));
            let found = states(cache.path()).into_iter().next();
            if let Some((file, s)) = found
                && (s.workers.len() == 2 || started.elapsed() > Duration::from_secs(60))
            {
                break (file, s);
            }
            assert!(started.elapsed() < Duration::from_secs(90), "never started");
        };
        ask_stop(&file).unwrap();
        runner.join().unwrap().unwrap();
        let seed = s.seed.expect("the quick answer");
        assert!(seed.moves.is_empty(), "{:?}", seed.moves);
        assert_eq!(s.workers.len(), 2, "one worker alone");
    }

    /// Short of memory, a worker waits for as long as it takes, longer each
    /// time up to a limit; for anything else it gives up after a few.
    #[test]
    fn a_worker_waits_to_start_again() {
        let first = Duration::from_secs(30);
        let wait = |memory, n| wait_after(memory, n, first).map(|d| d.as_secs());
        let waits: Vec<_> = (1..=5).map(|n| wait(true, n)).collect();
        assert_eq!(waits, [30, 60, 120, 240, 300].map(Some));
        assert_eq!(wait(true, 4000), Some(300));
        assert_eq!(wait(false, 1), Some(30));
        assert_eq!(wait(false, TRIES), None);
    }

    /// What the card says while workers wait: that the search goes on, and
    /// with how many.
    #[test]
    fn the_card_says_what_holds_it_up() {
        assert_eq!(
            trouble_text(2, 0, true, true),
            "Your PC is short of free memory. The search goes on by itself once there is enough; \
             nothing found is lost."
        );
        assert_eq!(
            trouble_text(2, 1, true, true),
            "Your PC is short of free memory. 1 of 2 workers still searching; the rest start again \
             by themselves."
        );
        assert_eq!(
            trouble_text(2, 1, false, false),
            "Path of Building stopped unexpectedly. 1 of 2 workers still searching."
        );
    }

    /// The memory the PC has, as the test below has it.
    #[cfg(target_os = "linux")]
    static MEMORY_LEFT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(8192);

    /// A helper killed under a running search, then a PC out of memory:
    /// the search starts it again and goes on, its finds and counts kept
    /// (Ches's ended for good, 2026-12-24). Linux only (it finds the
    /// helper in /proc); run by hand as the test above.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn a_long_search_goes_on_when_its_helper_stops() {
        use std::sync::atomic::Ordering;
        std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let cache = tempfile::tempdir().unwrap();
        let build = cache.path().join("build.xml");
        std::fs::write(&build, include_str!("../../../fixtures/pob/build.xml")).unwrap();
        let req = Request {
            config: pricer_core::config::Config::default(),
            cache_dir: cache.path().to_owned(),
            file: Some(build),
            ask: OptimizeRequest {
                passives: false,
                rares: false,
                ..OptimizeRequest::default()
            },
            prices: None,
            save_prices: None,
            always: Vec::new(),
            find_passive: None,
            rotation: None,
            pack: None,
            layout: None,
            fight: None,
            ask_file: None,
            next_buys: false,
            json: false,
        };
        let runner = std::thread::spawn(move || {
            run(
                req,
                LongRun {
                    workers: Some(1),
                    fresh: true,
                    pause: false,
                    tick_seconds: Some(1.0),
                    memory_left: || Some(MEMORY_LEFT.load(Ordering::Relaxed)),
                    first_wait: Duration::from_secs(1),
                    ..LongRun::default()
                },
            )
        });
        let wait = |what: &str, f: &dyn Fn(&LongState) -> bool| {
            let started = Instant::now();
            loop {
                if let Some((_, s)) = states(cache.path()).into_iter().next()
                    && f(&s)
                {
                    return s;
                }
                assert!(started.elapsed() < Duration::from_secs(600), "{what}");
                std::thread::sleep(Duration::from_millis(200));
            }
        };
        let found = wait("a find past the seed", &|s| !s.top.is_empty());

        // Our own helper only: the child of this process that runs it.
        let us = std::process::id().to_string();
        let helper = std::fs::read_dir("/proc")
            .unwrap()
            .flatten()
            .find(|p| {
                let read = |f: &str| std::fs::read_to_string(p.path().join(f)).unwrap_or_default();
                read("cmdline").contains("pob-calc")
                    && read("status").contains(&format!("PPid:\t{us}\n"))
            })
            .expect("the helper");
        let pid = helper.file_name().into_string().unwrap();
        assert!(
            std::process::Command::new("kill")
                .args(["-9", &pid])
                .status()
                .unwrap()
                .success()
        );
        wait("says it's starting again", &|s| s.trouble.is_some());
        let s = wait("goes on counting", &|s| {
            s.trouble.is_none() && s.tried() > found.tried() + 20
        });
        assert!(s.alive(now()));
        assert!(s.top[0].score >= found.top[0].score);

        // Nearly out of memory: it lets go, waits, and comes back.
        MEMORY_LEFT.store(100, Ordering::Relaxed);
        let s = wait("waits for memory", &|s| s.trouble.is_some());
        assert!(s.trouble.unwrap().contains("short of free memory"));
        assert_eq!(s.status, Status::Running);
        MEMORY_LEFT.store(8192, Ordering::Relaxed);
        let tried = s.workers[&0].tried;
        wait("goes on again", &|s| {
            s.trouble.is_none() && s.tried() > tried + 20
        });
        let (file, _) = states(cache.path()).into_iter().next().unwrap();
        ask_stop(&file).unwrap();
        runner.join().unwrap().unwrap();
        assert_eq!(read(&file).unwrap().status, Status::Stopped);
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
            rares_from: pricer_core::optimize::RareSource::Craft,
            ..OptimizeRequest::default()
        };
        let mut b = a.clone();
        b.prices.insert("Andvarius".into(), 3.0);
        assert!(same_ask(&a, &b));
        let mut bought = b.clone();
        bought.rares_from = pricer_core::optimize::RareSource::Trade;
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
