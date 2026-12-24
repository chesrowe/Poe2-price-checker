//! Path of Building's own calculations: how an item would change the
//! build's DPS, life and defences, as PoB's item tooltip says it.
//!
//! The app's own copy of PoB (PoE2) is run without its window in a helper process,
//! `poe2-pricer pob-calc`: [`host`] runs [`DRIVER`] with the LuaJIT built
//! into this program, which starts PoB as its headless mode does and
//! answers JSON lines. [`Calc`] starts the helper and asks it things. A
//! separate process, so nothing PoB does can stop the overlay. The copy is
//! fetched and kept up to date by [`crate::pob_copy`], not shipped.
//!
//! The driver keeps PoB to our cache folder: its settings live there (the
//! user's own `Settings.xml`, which holds PoB's sign-in, is never read),
//! it may write and remove files only there, and the network library is
//! never loaded.

// The overlay (Windows) uses all of it; the CLI, elsewhere, some.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, anyhow, bail};
use pricer_core::gems::GemsInfo;
use pricer_core::passives::{PassivesInfo, SmallRotation};
use pricer_core::pob::{
    CalcAnswer, CalcBuild, CalcSlot, Change, Edited, Edits, NewItem, NotesInfo, SkillAt,
};
use pricer_core::pob_config::ConfigInfo;
use pricer_core::pob_items::{ItemAnoints, ItemDb, ItemMods, ItemRunes, ItemsInfo};
use pricer_core::pob_skills::SkillsInfo;
use pricer_core::pob_tree::{NodeTip, RotationChange, TreeAlloc, TreeLayout};
use pricer_core::sheet::{Breakdown, CalcsInfo, SheetInfo};
use pricer_core::trader::{Score, SearchOptions, TraderInfo, UniquePick};
use serde_json::{Value, json};

pub mod files;
mod native;
pub mod stopped;

/// The driver run with LuaJIT.
pub const DRIVER: &str = include_str!("driver.lua");
/// The long search's search over whole passive trees, the part that needs
/// no PoB: a module of its own (the driver's global `POE2_PRICER_TREES`),
/// so it's tested on small made-up trees without PoB, and adds nothing to
/// `ops.optimize`, which is near Lua's limit of 200 locals.
pub const TREE_SEARCH: &str = include_str!("tree_search.lua");
/// The long search's combinations of uniques (the driver's global
/// `POE2_PRICER_COMBOS`), a module of its own for the same reasons.
pub const COMBOS: &str = include_str!("combos.lua");

/// The app's patches to PoB (`patches/*.lua`): mod lines and options PoB
/// doesn't have yet, each used only where PoB's own reading fails. Name,
/// what it is (for the Configuration window), source.
pub const PATCHES: &[(&str, &str)] = &[
    ("ambush", include_str!("patches/ambush.lua")),
    ("darkness", include_str!("patches/darkness.lua")),
    ("shade", include_str!("patches/shade.lua")),
    ("necrotic", include_str!("patches/necrotic.lua")),
    (
        "ailment_recently",
        include_str!("patches/ailment_recently.lua"),
    ),
    ("glory", include_str!("patches/glory.lua")),
    ("withered", include_str!("patches/withered.lua")),
    ("vipers", include_str!("patches/vipers.lua")),
    ("impale", include_str!("patches/impale.lua")),
    ("gas_traps", include_str!("patches/gas_traps.lua")),
    ("viper_dual", include_str!("patches/viper_dual.lua")),
    ("cooldown_uses", include_str!("patches/cooldown_uses.lua")),
    (
        "critical_weakness",
        include_str!("patches/critical_weakness.lua"),
    ),
    ("elusive_shade", include_str!("patches/elusive_shade.lua")),
    ("killstreak", include_str!("patches/killstreak.lua")),
    ("jagged_edge", include_str!("patches/jagged_edge.lua")),
    ("ghost_dance", include_str!("patches/ghost_dance.lua")),
    ("lucky_ailments", include_str!("patches/lucky_ailments.lua")),
    ("lucky_deflect", include_str!("patches/lucky_deflect.lua")),
    (
        "corrupted_blood",
        include_str!("patches/corrupted_blood.lua"),
    ),
    ("plague", include_str!("patches/plague.lua")),
    ("pure_brutality", include_str!("patches/pure_brutality.lua")),
    (
        "herald_of_plague",
        include_str!("patches/herald_of_plague.lua"),
    ),
    ("multitrap", include_str!("patches/multitrap.lua")),
    ("missing_life", include_str!("patches/missing_life.lua")),
];

/// The patches turned off (`pob_patches_off`), as the app has them now:
/// a helper started with others gives way to a new one.
static PATCHES_OFF: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Sets the patches turned off (the config's `pob_patches_off`), for
/// helpers asked for from now on: one running with others restarts.
pub fn set_patches_off(names: &[String]) {
    *PATCHES_OFF.lock().unwrap() = normal_patches_off(&names.join(","));
}

fn patches_off() -> String {
    PATCHES_OFF.lock().unwrap().clone()
}

/// Names sorted, without blanks or repeats: one spelling per set.
fn normal_patches_off(names: &str) -> String {
    let mut v: Vec<&str> = names
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .collect();
    v.sort_unstable();
    v.dedup();
    v.join(",")
}

/// Names another PoB to run instead of the app's own copy, as the other
/// `POE2_PRICER_*` stand-ins do: for tests, the harness and agents on a
/// clone of PoB's source. Not a setting: nobody using the app has, or
/// should need, a Path of Building of their own (Ches, 2026-12-23).
pub const POB_DIR_VAR: &str = "POE2_PRICER_POB_DIR";

/// The PoB the helper runs: the app's own copy ([`crate::pob_copy`]).
/// `cache_dir` is the app's cache. An installed Path of Building is never
/// looked for: its version could differ from the one the app was checked
/// with, so the same build would show other numbers.
pub fn resolve(cache_dir: &Path) -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os(POB_DIR_VAR).filter(|d| !d.is_empty()) {
        return find(Path::new(&dir));
    }
    match crate::pob_copy::in_use(cache_dir) {
        Some((_, dir)) => Ok(dir),
        None => bail!("{}", crate::pob_copy::not_ready(cache_dir)),
    }
}

/// Whether the app is still to fetch the PoB it runs: an import by itself
/// waits for it instead of failing.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn not_fetched(cache_dir: &Path) -> bool {
    resolve(cache_dir).is_err()
}

/// The PoB at `dir`, checked: the folder it runs from (`Launch.lua` in
/// it). A clone of PoB's source (`src/Launch.lua`, `runtime/lua/`) is
/// taken too, as its `src` folder.
pub fn find(dir: impl AsRef<Path>) -> Result<PathBuf> {
    // Absolute: the helper starts in it, and PoB loads from it.
    let dir = std::path::absolute(dir.as_ref())
        .with_context(|| format!("the PoB at {}", dir.as_ref().display()))?;
    let dir = if !dir.join("Launch.lua").is_file() && dir.join("src").join("Launch.lua").is_file() {
        dir.join("src")
    } else {
        dir
    };
    if !dir.join("Launch.lua").is_file() {
        bail!(
            "no Path of Building (PoE2) at {} (Launch.lua)",
            dir.display()
        );
    }
    Ok(dir)
}

/// `poe2-pricer pob-calc`: runs [`DRIVER`] with the LuaJIT built into this
/// program, in PoB's folder `dir`, until standard input ends.
///
/// No DLL of PoB's is loaded: LuaJIT is ours (`mlua`, vendored), and the
/// two native helpers PoB's calculations use are stood in for by
/// [`native`] (zlib's Deflate and Inflate) and the driver (`lua-utf8`).
/// So it runs wherever this program does, and PoB's updater is never kept
/// from replacing a file this helper holds.
pub fn host(dir: &Path) -> Result<()> {
    std::env::set_current_dir(dir).with_context(|| format!("entering {}", dir.display()))?;
    // The safe libraries, and the debug library (the driver keeps only
    // traceback and getinfo of it, as PoB uses); never LuaJIT's FFI.
    let libs = mlua::StdLib::ALL_SAFE | mlua::StdLib::DEBUG;
    // SAFETY: `unsafe_new_with` is unsafe only because the debug library
    // can break Lua's memory safety; the driver removes all of it but
    // traceback and getinfo before any of PoB's code runs.
    let lua = unsafe { mlua::Lua::unsafe_new_with(libs, mlua::LuaOptions::new()) };
    native::install(&lua).map_err(|e| anyhow!("the native helpers: {e}"))?;
    install_patches(&lua).map_err(|e| anyhow!("the patches: {e}"))?;
    install_anoints(&lua).map_err(|e| anyhow!("the anoints: {e}"))?;
    install_search_parts(&lua).map_err(|e| anyhow!("the search's parts: {e}"))?;
    lua.load(DRIVER)
        .set_name("=poe2-pricer-driver")
        .exec()
        .map_err(|e| anyhow!("the driver stopped: {e}"))
}

/// The parts of the search that need no PoB ([`TREE_SEARCH`],
/// [`COMBOS`]), as the driver's globals.
fn install_search_parts(lua: &mlua::Lua) -> mlua::Result<()> {
    for (global, name, source) in [
        ("POE2_PRICER_TREES", "=poe2-pricer-trees", TREE_SEARCH),
        ("POE2_PRICER_COMBOS", "=poe2-pricer-combos", COMBOS),
    ] {
        let module: mlua::Table = lua.load(source).set_name(name).eval()?;
        lua.globals().set(global, module)?;
    }
    Ok(())
}

/// The patches, and the names of those turned off (from the environment
/// the app started the helper with), as the driver's globals.
fn install_patches(lua: &mlua::Lua) -> mlua::Result<()> {
    let list = lua.create_table()?;
    for (i, (name, source)) in PATCHES.iter().enumerate() {
        let p = lua.create_table()?;
        p.set("name", *name)?;
        p.set("source", *source)?;
        list.set(i + 1, p)?;
    }
    lua.globals().set("POE2_PRICER_PATCHES", list)?;
    let off = std::env::var(PATCHES_OFF_VAR).unwrap_or_default();
    lua.globals().set("POE2_PRICER_PATCHES_OFF", off)
}

/// `POE2_PRICER_ANOINTS_JSON()`: the game's anoints as the app keeps them
/// (`{"ailments38": ["Paranoia", "Greed", "Isolation"], ...}`), read when
/// the driver first asks (the app may write them after the helper
/// started); `nil` while there are none.
fn install_anoints(lua: &mlua::Lua) -> mlua::Result<()> {
    let read = lua.create_function(|_, ()| {
        let Some(dir) = std::env::var_os("POE2_PRICER_CALC_DIR") else {
            return Ok(None);
        };
        let path = crate::game_data::anoints_file(Path::new(&dir));
        Ok(std::fs::read_to_string(path).ok())
    })?;
    lua.globals().set("POE2_PRICER_ANOINTS_JSON", read)
}

/// The helper's environment variable naming the patches turned off.
const PATCHES_OFF_VAR: &str = "POE2_PRICER_PATCHES_OFF";

/// How long PoB may take to start (it loads all its data), to read a
/// build, and to answer for an item.
const START_TIMEOUT: Duration = Duration::from_secs(90);
const LOAD_TIMEOUT: Duration = Duration::from_secs(60);
const COMPARE_TIMEOUT: Duration = Duration::from_secs(30);
/// PoB weighs every mod a slot can roll, a calculation each: a big build
/// takes a while. Scoring a hundred listings is a calculation each too.
const QUERY_TIMEOUT: Duration = Duration::from_secs(240);
const SCORE_TIMEOUT: Duration = Duration::from_secs(180);
/// A calculation for each passive within reach (a few hundred).
const PASSIVES_TIMEOUT: Duration = Duration::from_secs(240);
/// A calculation for each support gem in each place (several hundred).
const GEMS_TIMEOUT: Duration = Duration::from_secs(300);
/// The longest the optimizer may go without a word (a step of its search).
const OPTIMIZE_STEP_TIMEOUT: Duration = Duration::from_secs(1800);
/// PoB's answer to an import.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Imported {
    /// The build's new text.
    pub xml: String,
    /// The Import tab's status line ("Items and skills successfully imported.").
    #[serde(default)]
    pub status: String,
    /// Any message PoB would have shown (unrecognised gems).
    #[serde(default)]
    pub messages: Vec<String>,
    #[serde(flatten)]
    pub build: CalcBuild,
}

/// PoB's printed lines kept to explain a stop.
const KEEP_PRINTED: usize = 6;

/// Don't open a console window for the helper.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The long search's helpers: below every normal program (the game).
#[cfg(windows)]
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

/// A running helper.
pub struct Calc {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    /// PoB's last few printed lines: why it stopped, if it did.
    printed: Arc<Mutex<VecDeque<String>>>,
    /// Stopped by us (a late answer): not to be used again.
    stopped: bool,
    /// The PoB it runs ([`Job::install`], to tell a change).
    pub install: String,
    /// The build loaded, by file and modified time.
    loaded: Option<(PathBuf, SystemTime)>,
    pub build: Option<CalcBuild>,
    /// PoB's settings folder (backups of saved builds go in it).
    calc_dir: PathBuf,
    /// The PoB folder it runs (where its tree's art is).
    pob_dir: PathBuf,
    /// The edits held in PoB's copy of the loaded build.
    edits: Edits,
    /// The patches turned off when it started.
    patches_off: String,
    /// Edits are never kept as a plan on disk ([`Calc::scratch`]).
    scratch: bool,
    /// The rotation last settled on the build as it is, kept while only
    /// asks in [`KEEPS_SETTLED`] follow: settling takes PoB a few rounds,
    /// which each passive hovered would otherwise wait for again.
    settled: Option<Settled>,
    /// Whether what it is working out is no longer wanted: asked between a
    /// ranking's rotations ([`Calc::ask_playing`]), which is stopped then.
    unwanted: Option<Box<dyn Fn() -> bool + Send>>,
}

/// The helper's asks that leave the build as it was, after which a settled
/// rotation still holds. Named rather than the ones that change it: an op
/// forgotten here costs a second, one forgotten there gives wrong numbers.
const KEEPS_SETTLED: [&str; 5] = [
    "node_rotation",
    "node_tooltip",
    "rotation",
    "tree",
    "tree_alloc",
];

/// A rotation settled on the loaded build ([`Calc::settled_rotation`]).
#[derive(Clone)]
struct Settled {
    /// The skill the build was worked out for.
    main: Option<SkillAt>,
    rotating: Rotating,
    /// Its DPS as the build is, as [`rotation_dps`] counts it.
    dps: f64,
}

impl Calc {
    /// Starts the helper with the PoB install at `pob_dir`, PoB's settings
    /// kept in `calc_dir`, and waits until PoB has started.
    pub fn start(pob_dir: &Path, calc_dir: &Path) -> Result<Calc> {
        Calc::start_with(pob_dir, calc_dir, false)
    }

    /// [`Calc::start`], the helper at a lower priority than everything
    /// else when `low` (Windows' "below normal"): the long search's
    /// workers run for days beside the game, and must leave it the CPU
    /// whenever it wants it.
    pub fn start_with(pob_dir: &Path, calc_dir: &Path, low: bool) -> Result<Calc> {
        std::fs::create_dir_all(calc_dir)
            .with_context(|| format!("creating {}", calc_dir.display()))?;
        let calc_dir = std::fs::canonicalize(calc_dir).unwrap_or_else(|_| calc_dir.to_owned());
        let exe = helper_exe()?;
        let patches_off = patches_off();
        let mut command = Command::new(exe);
        command
            .arg("pob-calc")
            .arg("--pob-dir")
            .arg(pob_dir)
            .current_dir(pob_dir)
            .env("POE2_PRICER_CALC_DIR", plain(&calc_dir))
            .env(PATCHES_OFF_VAR, &patches_off)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        command.creation_flags(if low {
            CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
        } else {
            CREATE_NO_WINDOW
        });
        #[cfg(not(windows))]
        let _ = low;
        let mut child = command
            .spawn()
            .context("starting the Path of Building helper")?;
        // Bound to this program: if it ends while PoB is stuck, Windows
        // ends the helper too.
        if let Err(e) = bind_to_us(&child) {
            tracing::warn!(error = %e, "the PoB helper isn't bound to the app");
        }
        let stdin = child.stdin.take().context("no helper stdin")?;
        let stdout = child.stdout.take().context("no helper stdout")?;
        let stderr = child.stderr.take().context("no helper stderr")?;
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in lossy_lines(stdout) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        // What PoB prints, in our log; the last lines kept for errors.
        let printed = Arc::new(Mutex::new(VecDeque::new()));
        let kept = Arc::clone(&printed);
        std::thread::spawn(move || {
            for line in lossy_lines(stderr) {
                tracing::debug!(target: "pob", "{line}");
                if let Ok(mut kept) = kept.lock() {
                    if kept.len() == KEEP_PRINTED {
                        kept.pop_front();
                    }
                    kept.push_back(line);
                }
            }
        });
        let mut calc = Calc {
            child,
            stdin,
            lines,
            printed,
            stopped: false,
            install: String::new(),
            loaded: None,
            build: None,
            calc_dir: calc_dir.clone(),
            pob_dir: std::fs::canonicalize(pob_dir).unwrap_or_else(|_| pob_dir.to_owned()),
            edits: Edits::default(),
            patches_off: patches_off.clone(),
            scratch: false,
            settled: None,
            unwanted: None,
        };
        calc.answer(START_TIMEOUT)
            .context("Path of Building didn't start")?;
        Ok(calc)
    }

    /// The next answer, or an error if it says one, or none comes in time
    /// (then the helper is stopped: it can't be trusted to be in step).
    fn answer(&mut self, timeout: Duration) -> Result<Value> {
        let line = match self.lines.recv_timeout(timeout) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => {
                self.stop();
                bail!("no answer within {}s", timeout.as_secs());
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(self.why_stopped());
            }
        };
        let v: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => {
                // Out of step with its answers: not to be trusted again.
                self.stop();
                bail!("not an answer: {}", short(&line));
            }
        };
        if v["ok"].as_bool() != Some(true) {
            bail!(
                "{}",
                v["error"].as_str().unwrap_or("Path of Building said no")
            );
        }
        Ok(v)
    }

    /// Sends the helper one line. A line it can't be sent means its
    /// program ended (memory ran out while it worked): said as that.
    fn send(&mut self, mut line: String) -> Result<()> {
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|()| self.stdin.flush())
            .map_err(|_| self.why_stopped())
    }

    /// The helper closed its end: waits for it to be gone, and says why it
    /// went. All it printed goes to the log, for whoever looks into it.
    fn why_stopped(&mut self) -> anyhow::Error {
        // It is ending, or must be made to.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while matches!(self.child.try_wait(), Ok(None)) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let status = self.child.wait().map(|s| s.to_string()).unwrap_or_default();
        self.stopped = true;
        // The reader may still hold the last lines for a moment.
        std::thread::sleep(Duration::from_millis(100));
        let printed: Vec<String> = self
            .printed
            .lock()
            .map(|p| p.iter().cloned().collect())
            .unwrap_or_default();
        tracing::warn!(%status, printed = printed.join("\n"), "the PoB helper stopped");
        stopped::HelperStopped::new(status, &printed).into()
    }

    fn ask(&mut self, request: Value, timeout: Duration) -> Result<Value> {
        let op = request["op"].as_str().unwrap_or_default();
        if !KEEPS_SETTLED.contains(&op) {
            self.settled = None;
        }
        let line = request.to_string();
        self.send(line)?;
        self.answer(timeout)
    }

    /// Loads the build file, unless it's the one loaded and unchanged, or
    /// the one loaded with edits not yet saved (kept: [`Calc::save`] says
    /// if the file changed meanwhile). Another build drops those edits.
    pub fn load(&mut self, path: &Path) -> Result<&CalcBuild> {
        // PoB runs in its own folder: a relative path would mean another file.
        let path =
            &std::path::absolute(path).with_context(|| format!("the build {}", path.display()))?;
        let modified = std::fs::metadata(path)
            .and_then(|m| m.modified())
            .with_context(|| format!("reading {}", path.display()))?;
        let same = self.loaded.as_ref().is_some_and(|(p, _)| p == path);
        let current = self
            .loaded
            .as_ref()
            .is_some_and(|(p, t)| p == path && (*t == modified || self.edits.unsaved));
        // Another build: the plan on this one is kept for when it's back.
        if self.edits.unsaved
            && !same
            && self.build.is_some()
            && let Some((old, _)) = self.loaded.clone()
            && let Err(e) = self.keep_plan(&old)
        {
            tracing::warn!(error = format!("{e:#}"), build = %old.display(), "keeping a plan");
        }
        if !current || self.build.is_none() {
            self.loaded = None;
            let name = path.file_stem().map(|s| s.to_string_lossy().into_owned());
            // A plan kept for this build comes back in its place, on the
            // file as it was when the plan began (a save then sees an
            // import since).
            let plan = std::fs::read_to_string(self.plan_file(path)).ok();
            let planned = plan.is_some();
            let base = planned
                .then(|| read_time(&self.plan_file(path).with_extension("base")))
                .flatten();
            // Read here and sent whole: LuaJIT would open the path in the
            // ANSI code page, which can't name a folder like "Документы".
            let xml = match plan {
                Some(xml) => xml,
                None => std::fs::read_to_string(path)
                    .with_context(|| format!("reading {}", path.display()))?,
            };
            let answer = self
                .ask(
                    json!({ "op": "load", "path": plain(path), "xml": xml, "name": name, "planned": planned }),
                    LOAD_TIMEOUT,
                )
                .and_then(|v| serde_json::from_value(v).context("PoB's build answer"));
            let build = match answer {
                Ok(build) => build,
                // PoB itself refused the kept plan (the helper still runs:
                // a stopped or timed-out helper says nothing about the
                // plan, which is then left alone). The plan is set aside,
                // kept to look at, and the build loads from its file.
                // Audit: the load failed every time, and dropping the
                // plan needs a loaded build, so the build could never be
                // opened again until the plan was removed by hand.
                Err(e) if planned && self.alive() => {
                    let file = self.plan_file(path);
                    let aside = files::set_aside(&file, "unreadable")?;
                    let _ = std::fs::remove_file(file.with_extension("base"));
                    tracing::warn!(
                        error = format!("{e:#}"),
                        kept = %aside.display(),
                        "PoB couldn't load the plan kept for this build; set it aside"
                    );
                    return self.load(path);
                }
                Err(e) => return Err(e),
            };
            self.build = Some(build);
            self.loaded = Some((path.to_owned(), base.unwrap_or(modified)));
            self.edits = Edits {
                unsaved: planned,
                ..Edits::default()
            };
        }
        self.build.as_ref().context("no build")
    }

    /// What equipping the item (the game's copy text) gives in each slot it
    /// can go in, by PoB's calculation, for the skill `main` (one of the
    /// loaded build's skills; `None`: the build's own main skill), and the
    /// build's facts for that skill. The skill is picked only in PoB's copy
    /// of the build in memory, never saved.
    pub fn compare(
        &mut self,
        item_text: &str,
        main: Option<SkillAt>,
    ) -> Result<(Vec<CalcSlot>, CalcBuild)> {
        let mut request = json!({ "op": "compare", "item": item_text });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        let slots = serde_json::from_value(v["slots"].clone()).context("PoB's item answer")?;
        let build: CalcBuild = serde_json::from_value(v).context("PoB's item answer")?;
        Ok((slots, build))
    }

    /// The build at `path` with `character` (GGG's API's) imported by
    /// PoB's own import code: items and skills, and the passive tree when
    /// `tree`. The build's new text, for the caller to save; the build
    /// loaded is then PoB's in-memory copy, not the file's.
    pub fn import(&mut self, path: &Path, character: &Value, tree: bool) -> Result<Imported> {
        self.load(path)?;
        // The loaded build changes: the next load reads the file again.
        // The caller saves PoB's text, edits and all.
        self.loaded = None;
        self.edits = Edits::default();
        let v = self.ask(
            json!({ "op": "import", "character": character, "tree": tree }),
            LOAD_TIMEOUT,
        )?;
        let imported: Imported =
            serde_json::from_value(v.clone()).context("PoB's import answer")?;
        self.build = serde_json::from_value(v).ok();
        Ok(imported)
    }

    /// A new build named `name` with `character` imported into it, as
    /// [`Calc::import`] does: the build's text, for the caller to save.
    pub fn import_new(&mut self, name: &str, character: &Value, tree: bool) -> Result<Imported> {
        self.loaded = None;
        self.build = None;
        self.edits = Edits::default();
        self.ask(
            json!({ "op": "load", "new": true, "name": name }),
            LOAD_TIMEOUT,
        )?;
        let v = self.ask(
            json!({ "op": "import", "character": character, "tree": tree }),
            LOAD_TIMEOUT,
        )?;
        let imported: Imported =
            serde_json::from_value(v.clone()).context("PoB's import answer")?;
        self.build = serde_json::from_value(v).ok();
        Ok(imported)
    }

    /// The Trader's facts: the build's slots and what each wears, and the
    /// stats a search can be told by, for the skill `main`.
    pub fn trader(&mut self, main: Option<SkillAt>, weapon_set: Option<u8>) -> Result<TraderInfo> {
        let mut request = json!({ "op": "trader" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        // The weapon set's slots and numbers (none: the one in use).
        if let Some(w) = weapon_set {
            request["weapon_set"] = json!(w);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's Trader answer")
    }

    /// PoB's weighted search for `slot` ("Find best"): each mod the slot can
    /// roll weighted by what PoB says it adds, one at a time. With the
    /// skill rotation's DPS in the weights, `rotation` is the build's
    /// rotation it is played out from (see [`Calc::trader_rotation`]).
    pub fn trade_query(
        &mut self,
        slot: &str,
        options: &SearchOptions,
        main: Option<SkillAt>,
        rotation: Option<&pricer_core::rotation::Rotation>,
    ) -> Result<Value> {
        let mut request = options.query_request(slot);
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let rotating = self.trader_rotation(&mut request, options, rotation, main)?;
        let v = self.ask_rotating(request, QUERY_TIMEOUT, rotating)?;
        let query = v.get("query").cloned().context("PoB made no search")?;
        Ok(query)
    }

    /// PoB's score for each listing (its item text) in `slot`, in order;
    /// `rotation` as for [`Calc::trade_query`].
    pub fn trade_score(
        &mut self,
        slot: &str,
        items: &[String],
        options: &SearchOptions,
        main: Option<SkillAt>,
        rotation: Option<&pricer_core::rotation::Rotation>,
    ) -> Result<Vec<Score>> {
        let mut request = json!({
            "op": "trade_score",
            "slot": slot,
            "items": items,
            "weights": options.weights,
            "augments": options.augments.pob_name(),
        });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        // Scored in the weapon set searched in.
        if let Some(w) = options.weapon_set {
            request["weapon_set"] = json!(w);
        }
        let rotating = self.trader_rotation(&mut request, options, rotation, main)?;
        let v = self.ask_rotating(request, SCORE_TIMEOUT, rotating)?;
        let scores: Vec<Score> =
            serde_json::from_value(v["scores"].clone()).context("PoB's scores")?;
        Ok(scores)
    }

    /// PoB's uniques that help most in `slot`, best first
    /// (driver.lua's `trade_uniques`): of these `kinds` for a weapon slot
    /// (none: the kind worn), without the ones named in `skip`; `rotation`
    /// as for [`Calc::trade_query`].
    pub fn trade_uniques(
        &mut self,
        slot: &str,
        kinds: &[String],
        skip: &[String],
        options: &SearchOptions,
        main: Option<SkillAt>,
        rotation: Option<&pricer_core::rotation::Rotation>,
    ) -> Result<Vec<UniquePick>> {
        // The options a weighted search goes by: the same weights, level,
        // augments and weapon set.
        let mut request = options.query_request(slot);
        request["op"] = json!("trade_uniques");
        request["kinds"] = json!(kinds);
        request["skip"] = json!(skip);
        request["most"] = json!(pricer_core::trader::UNIQUES_LOOKED_UP);
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let rotating = self.trader_rotation(&mut request, options, rotation, main)?;
        let v = self.ask_rotating(request, SCORE_TIMEOUT, rotating)?;
        serde_json::from_value(v["uniques"].clone()).context("PoB's uniques")
    }

    /// For a Trader op whose weights count the skill rotation's DPS: the
    /// rotation settled once on the build as it is (each step's settings,
    /// as the optimizer's rotation goal does), its steps put in `request`
    /// for driver.lua, and what [`Calc::ask_rotating`] needs to play out
    /// each calculation PoB asks about. None when the weights don't count
    /// it. Refused when they do and there is no rotation to play, or it
    /// can't be worked out: a search weighted by a rotation that isn't
    /// there would be weighted by nothing, and look like PoB's own.
    fn trader_rotation(
        &mut self,
        request: &mut Value,
        options: &SearchOptions,
        rotation: Option<&pricer_core::rotation::Rotation>,
        main: Option<SkillAt>,
    ) -> Result<Option<Rotating>> {
        if !options.wants_rotation() {
            return Ok(None);
        }
        let Some(rotation) = rotation else {
            bail!(
                "no skill rotation is kept for this build: make one in the Skill rotation window, \
                 or take \"Skill rotation DPS\" out of the search weights"
            );
        };
        if rotation.steps.is_empty() {
            bail!(
                "the rotation \"{}\" has no steps: add some in the Skill rotation window",
                rotation.shown_name()
            );
        }
        let build = self.build.clone().context("no build loaded")?;
        let (worked, steps) = self.settle_rotation(&build, rotation, main, None)?;
        if let Some(problem) = worked.problem {
            bail!("the skill rotation: {problem}");
        }
        request["rotation_steps"] = json!(steps);
        Ok(Some((
            rotation.clone(),
            rotation.played_with(&build),
            steps,
        )))
    }

    /// Asks the helper, answering each rotation's numbers it sends back
    /// on the way (driver.lua's make_rotation_dps waits on its stdin for
    /// the rotation's DPS, so exactly one line must go back for each,
    /// 0 when they can't be played out) until its real answer comes.
    ///
    /// The first numbers asked for are the build's own (driver.lua works
    /// the base out before any try). If those can't be played out, or
    /// deal nothing, every try's gain would be measured against nothing:
    /// the answer is refused with the reason, rather than shown as a
    /// search or scores that mean nothing.
    fn ask_rotating(
        &mut self,
        request: Value,
        timeout: Duration,
        rotating: Option<Rotating>,
    ) -> Result<Value> {
        let (v, base) = self.ask_playing(request, timeout, rotating.as_ref())?;
        match base {
            Some(Err(why)) => bail!("the skill rotation: {why}"),
            Some(Ok(dps)) if dps <= 0.0 => bail!("the skill rotation: {NO_ROTATION_DAMAGE}"),
            _ => Ok(v),
        }
    }

    /// Sends `request` and answers each rotation DPS the helper asks for
    /// on the way (0 for one that can't be played out: a line must always
    /// go back). The helper's answer, and what its first ask came to.
    fn ask_playing(
        &mut self,
        request: Value,
        timeout: Duration,
        rotating: Option<&Rotating>,
    ) -> Result<(Value, Option<Result<f64, String>>)> {
        let line = request.to_string();
        self.send(line)?;
        let mut first: Option<Result<f64, String>> = None;
        loop {
            // Each line back is its own wait: a long search's many tries
            // aren't held to one answer's time.
            let v = self.answer(timeout)?;
            if v["rotation_numbers"].as_bool() != Some(true) {
                return Ok((v, first));
            }
            // The build changed, or another ranking was asked for: minutes
            // of this one may be left. The helper is in the middle of it,
            // so it is ended; the next ask starts another.
            if self.unwanted.as_ref().is_some_and(|u| u()) {
                self.stop();
                bail!("{GIVEN_UP}");
            }
            let worked = match rotating {
                Some((rotation, played, steps)) => {
                    rotation_dps(rotation, played, steps, &v["steps"])
                }
                None => Err("no rotation was sent".to_owned()),
            };
            let dps = worked.clone().unwrap_or(0.0);
            first.get_or_insert(worked);
            let back = json!({ "dps": dps }).to_string();
            self.send(back)?;
        }
    }

    /// The passives within `depth` points of the build's tree, and what
    /// each (with the passives on the way) gives, by PoB's calculation for
    /// the skill `main`. Nothing is allocated.
    pub fn passives(&mut self, depth: u32, main: Option<SkillAt>) -> Result<PassivesInfo> {
        self.passives_with(depth, main, None)
    }

    /// [`Calc::passives`], each passive's skill rotation DPS too when
    /// `rotation` is given (the build's kept rotation, and which small
    /// passives get it: [`SmallRotation`]). The rotation is settled once for the build as it is, as the
    /// optimizer's rotation goal does, and the helper asks for each
    /// passive's DPS as it goes ([`rotation_dps`]: the playing out is
    /// pricer-core's). A rotation that can't be settled leaves the list
    /// without it, the problem said (`rotation_problem`), rather than no
    /// list at all.
    pub fn passives_with(
        &mut self,
        depth: u32,
        main: Option<SkillAt>,
        rotation: Option<(&pricer_core::rotation::Rotation, SmallRotation)>,
    ) -> Result<PassivesInfo> {
        let mut request = json!({ "op": "passives", "depth": depth });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let mut rotating = None;
        let mut problem = None;
        if let Some((rotation, small)) = rotation.filter(|(r, _)| !r.steps.is_empty()) {
            match self.settled_rotation(rotation, main) {
                Ok(settled) => {
                    request["rotation_steps"] = json!(settled.rotating.2);
                    request["rotation_small"] = json!(small == SmallRotation::WithWay);
                    request["rotation_small_own"] = json!(small != SmallRotation::No);
                    rotating = Some(settled.rotating);
                }
                Err(e) => problem = Some(e.to_string()),
            }
        }
        // Why the build's own rotation (the first numbers the helper asks
        // for: driver.lua works the build out as it is before any passive)
        // came to nothing. The helper only hears 0 and says "the rotation
        // deals no damage", which told Ches nothing (2026-12-21); the
        // simulation's own reason is put in its place below.
        let (v, base) = self.ask_playing(request, PASSIVES_TIMEOUT, rotating.as_ref())?;
        let base_problem = base.and_then(Result::err);
        let mut info: PassivesInfo = serde_json::from_value(v).context("PoB's passives answer")?;
        if info.rotation_problem.is_none() {
            info.rotation_problem = problem;
        }
        if info.rotation_problem.as_deref() == Some(NO_ROTATION_DAMAGE)
            && let Some(why) = base_problem
        {
            info.rotation_problem = Some(why);
        }
        Ok(info)
    }

    /// `rotation` settled on the build as it is, or the one kept from the
    /// last ask when it is the same. An error says why it can't be.
    fn settled_rotation(
        &mut self,
        rotation: &pricer_core::rotation::Rotation,
        main: Option<SkillAt>,
    ) -> Result<Settled> {
        if let Some(s) = &self.settled
            && s.main == main
            && s.rotating.0 == *rotation
        {
            return Ok(s.clone());
        }
        let build = self.build.clone().context("no build loaded")?;
        let (worked, steps) = self.settle_rotation(&build, rotation, main, None)?;
        if let Some(problem) = worked.problem {
            bail!(problem);
        }
        let settled = Settled {
            main,
            rotating: (rotation.clone(), rotation.played_with(&build), steps),
            dps: worked.result.map_or(0.0, |r| headline_dps(rotation, &r)),
        };
        self.settled = Some(settled.clone());
        Ok(settled)
    }

    /// What passive `id` does to `rotation`'s DPS, for its tooltip; `None`
    /// for a node it says nothing of (a jewel socket, a class start). A
    /// rotation that can't be worked out is said in the answer
    /// (`problem`), so the rest of the tooltip still shows.
    pub fn node_rotation(
        &mut self,
        id: u32,
        main: Option<SkillAt>,
        rotation: &pricer_core::rotation::Rotation,
    ) -> Option<RotationChange> {
        let about = RotationChange {
            name: rotation.shown_name(),
            kills: rotation.kills,
            ..RotationChange::default()
        };
        let mut work = || -> Result<Option<RotationChange>> {
            if rotation.steps.is_empty() {
                bail!("it has no steps: add some in the Skill rotation window");
            }
            let settled = self.settled_rotation(rotation, main)?;
            if settled.dps <= 0.0 {
                bail!(NO_ROTATION_DAMAGE);
            }
            let mut request = json!({
                "op": "node_rotation",
                "id": id,
                "rotation_steps": settled.rotating.2,
            });
            if let Some(at) = main {
                request["main"] = json!(at);
            }
            let (v, first) = self.ask_playing(request, COMPARE_TIMEOUT, Some(&settled.rotating))?;
            // The helper only hears 0 for a play-out that failed, which
            // would read as the passive losing all the damage.
            if let Some(Err(why)) = first {
                bail!(why);
            }
            if v["skip"].as_bool() == Some(true) {
                return Ok(None);
            }
            Ok(Some(RotationChange {
                base: settled.dps,
                after: v["after"].as_f64(),
                with_way: v["with_way"].as_f64(),
                points: v["points"].as_u64().unwrap_or(0) as u32,
                taking_back: v["taking_back"].as_bool() == Some(true),
                ..about.clone()
            }))
        };
        work().unwrap_or_else(|e| {
            Some(RotationChange {
                problem: Some(format!("{e:#}")),
                ..about.clone()
            })
        })
    }

    /// PoB's sidebar for the loaded build (plan included), for the skill
    /// `main`: the Character window's.
    pub fn sheet(&mut self, main: Option<SkillAt>) -> Result<SheetInfo> {
        let mut request = json!({ "op": "stats" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's sidebar answer")
    }

    /// The sidebar's stats as numbers, for the skill `main`: what two
    /// builds are compared by.
    pub fn stat_values(
        &mut self,
        main: Option<SkillAt>,
    ) -> Result<Vec<pricer_core::build_compare::Stat>> {
        let mut request = json!({ "op": "stat_values" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        let values: pricer_core::build_compare::StatValues =
            serde_json::from_value(v).context("PoB's stats")?;
        Ok(values.stats)
    }

    /// PoB's breakdown of the sidebar stat `key` (its Calcs tab's, as
    /// hovering the stat shows it), for `actor` (`player`, `minion`).
    pub fn breakdown(
        &mut self,
        key: &str,
        actor: Option<&str>,
        main: Option<SkillAt>,
    ) -> Result<Breakdown> {
        let mut request = json!({ "op": "breakdown", "key": key, "actor": actor });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's breakdown answer")
    }

    /// PoB's Configuration tab for the build (plan included): the
    /// options that apply to it, and their values.
    pub fn config(&mut self, main: Option<SkillAt>) -> Result<ConfigInfo> {
        let mut request = json!({ "op": "config" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's Configuration answer")
    }

    /// PoB's Skills tab for the build (plan included): its socket groups
    /// and gems, and every gem PoB knows.
    pub fn skills(&mut self, main: Option<SkillAt>) -> Result<SkillsInfo> {
        let mut request = json!({ "op": "skills" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's Skills answer")
    }

    /// PoB's Items tab for the build (plan included): what each slot
    /// wears, and every item the build has.
    pub fn items(&mut self, main: Option<SkillAt>) -> Result<ItemsInfo> {
        let mut request = json!({ "op": "items" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's Items answer")
    }

    /// PoB's Notes tab: the build's notes (plan included).
    pub fn notes(&mut self) -> Result<NotesInfo> {
        let v = self.ask(json!({ "op": "notes" }), COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's notes")
    }

    /// PoB's build code for the build as the app has it (plan included),
    /// as its Import/Export tab's "Generate" makes it.
    pub fn build_code(&mut self) -> Result<String> {
        let v = self.ask(json!({ "op": "build_code" }), COMPARE_TIMEOUT)?;
        v["code"]
            .as_str()
            .map(str::to_owned)
            .context("PoB's build code")
    }

    /// The build as the app has it (plan included) as a PoE2 Build Planner
    /// file's object ([`pricer_core::planner`]), named `name` (default:
    /// the build's own name). Made by the driver from PoB's data (the
    /// game's ids for passives, gems and the ascendancy); nothing is
    /// written here: [`crate::planner::write`] does that.
    pub fn planner(&mut self, name: Option<&str>) -> Result<pricer_core::planner::Made> {
        let v = self.ask(json!({ "op": "planner", "name": name }), COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's build for the in-game planner")
    }

    /// PoB's passive tree as it lays it out for the build: every node and
    /// link (the same for every build of the tree version, class and
    /// ascendancy), and what the build allocates.
    pub fn tree(&mut self) -> Result<TreeLayout> {
        let v = self.ask(json!({ "op": "tree" }), COMPARE_TIMEOUT)?;
        let mut layout: TreeLayout = serde_json::from_value(v).context("PoB's tree answer")?;
        // PoB's art folder is under the folder it runs in.
        layout.art_dir = layout.art_dir.map(|dir| plain(&self.pob_dir.join(dir)));
        Ok(layout)
    }

    /// What the build (plan included) allocates, and its numbers.
    pub fn tree_alloc(&mut self, main: Option<SkillAt>) -> Result<TreeAlloc> {
        let mut request = json!({ "op": "tree_alloc" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's tree answer")
    }

    /// PoB's tooltip for passive `id` (its colour codes kept): its lines,
    /// then what allocating (or taking back) it would change.
    pub fn node_tooltip(&mut self, id: u32, main: Option<SkillAt>) -> Result<NodeTip> {
        let mut request = json!({ "op": "node_tooltip", "id": id });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's passive tooltip")
    }

    /// PoB's tooltip for the build's item `id` (its colour codes kept):
    /// the item, then what wearing it in `slot` (or where it's worn)
    /// would change.
    pub fn item_tooltip(
        &mut self,
        id: u32,
        slot: Option<&str>,
        main: Option<SkillAt>,
    ) -> Result<Vec<String>> {
        let mut request = json!({ "op": "item_tooltip", "id": id });
        if let Some(slot) = slot {
            request["slot"] = json!(slot);
        }
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v["lines"].clone()).context("PoB's item tooltip")
    }

    /// PoB's unique database (`kind` "unique") or base lists ("base"),
    /// found by `find` (a name, base or line; empty = all) and of `kind_of`
    /// type: at most 200 entries.
    pub fn item_db(&mut self, kind: &str, find: &str, kind_of: Option<&str>) -> Result<ItemDb> {
        let mut request = json!({ "op": "item_db", "kind": kind, "find": find, "limit": 200 });
        if let Some(t) = kind_of {
            request["type"] = json!(t);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's item database")
    }

    /// The mods PoB's "Add modifier..." offers for an item's text.
    pub fn item_mods(&mut self, item: &str) -> Result<ItemMods> {
        let v = self.ask(json!({ "op": "item_mods", "item": item }), COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's mods for the item")
    }

    /// The item's text as PoB writes it again (its runes' lines made anew).
    pub fn item_text(&mut self, item: &str) -> Result<String> {
        let v = self.ask(json!({ "op": "item_text", "item": item }), COMPARE_TIMEOUT)?;
        serde_json::from_value(v["text"].clone()).context("the item's text")
    }

    /// What PoB lets go in the item's sockets, and how many it can have.
    /// `id`: the build's item being edited, if it is one, whose own
    /// sockets aren't counted among the limited socketables worn
    /// elsewhere (the caller counts them as it changes them).
    pub fn item_runes(&mut self, item: &str, id: Option<u32>) -> Result<ItemRunes> {
        let v = self.ask(
            json!({ "op": "item_runes", "item": item, "id": id }),
            COMPARE_TIMEOUT,
        )?;
        serde_json::from_value(v).context("PoB's runes for the item")
    }

    /// What the item can be anointed with (the game's recipes on PoB's
    /// tree), and what it's anointed with now.
    pub fn item_anoints(&mut self, item: &str) -> Result<ItemAnoints> {
        let v = self.ask(
            json!({ "op": "item_anoints", "item": item }),
            COMPARE_TIMEOUT,
        )?;
        serde_json::from_value(v).context("the anoints for the item")
    }

    /// The item's text anointed with a notable, as PoB's "Anoint..." makes
    /// it (its first enchant replaced); `None` takes the anoint off.
    pub fn item_anoint(&mut self, item: &str, notable: Option<&str>) -> Result<String> {
        let v = self.ask(
            json!({ "op": "item_anoint", "item": item, "notable": notable }),
            COMPARE_TIMEOUT,
        )?;
        serde_json::from_value(v["text"].clone()).context("the item's text")
    }

    /// The item's text with one of those mods added (by source and id), as
    /// PoB's "Add modifier..." makes it.
    pub fn item_add_mod(&mut self, item: &str, source: &str, id: &str) -> Result<String> {
        let v = self.ask(
            json!({ "op": "item_add_mod", "item": item, "source": source, "id": id }),
            COMPARE_TIMEOUT,
        )?;
        serde_json::from_value(v["text"].clone()).context("the item's text")
    }

    /// PoB's tooltip for an item not in the build, as its item database
    /// shows it: the item, then what wearing it would change.
    pub fn new_item_tooltip(
        &mut self,
        item: &NewItem,
        main: Option<SkillAt>,
    ) -> Result<Vec<String>> {
        let mut request = serde_json::to_value(item)?;
        request["op"] = json!("new_item_tooltip");
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v["lines"].clone()).context("PoB's item tooltip")
    }

    /// A Configuration option set, kept for good: saved to the build at
    /// once (its old text backed up), unless a plan is open, which it
    /// then joins (saved with it). The edit's answer, and the backup when
    /// saved.
    pub fn set_config(
        &mut self,
        change: &Change,
        main: Option<SkillAt>,
    ) -> Result<(Edited, Option<PathBuf>)> {
        if !matches!(
            change,
            Change::Config { .. } | Change::CustomMods { .. } | Change::Notes { .. }
        ) {
            bail!("not a Configuration option or the notes");
        }
        let planned = self.edits.unsaved;
        let mut edited = self.edit(change, main)?;
        if planned {
            return Ok((edited, None));
        }
        let backup = self.save(false)?;
        edited.edits = self.edits;
        Ok((edited, Some(backup)))
    }

    /// PoB's Calcs tab for the skill `main` (plan included).
    pub fn calcs(&mut self, main: Option<SkillAt>) -> Result<CalcsInfo> {
        let mut request = json!({ "op": "calcs" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's Calcs answer")
    }

    /// PoB's breakdown of the Calcs tab's cell `at` (as `calcs` names it).
    pub fn calc_breakdown(&mut self, at: [u32; 4], main: Option<SkillAt>) -> Result<Breakdown> {
        let mut request = json!({ "op": "calc_breakdown", "at": at });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's breakdown answer")
    }

    /// The skill gem planner's numbers: the skill `main`'s supports, what
    /// each adds, and every support gem that can support it, tried in
    /// each support's place and in a new socket. Nothing is kept.
    /// `group` (from 1), if given, is the group whose skill is tried
    /// (its own main skill), in place of `main`.
    /// When `rotation` has a step whose skill `info`'s group has, the most
    /// promising tries (`GemsInfo::rotation_shortlist`) and each current
    /// support turned off, worked out again over the whole rotation: their
    /// Skill rotation DPS joins the stats the list can be ranked by
    /// (`gems::ROTATION_DPS`). A place PoB can't work out is left without
    /// a number; nothing here fails the list.
    pub fn rotate_gems(
        &mut self,
        info: &mut GemsInfo,
        main: Option<SkillAt>,
        build: &CalcBuild,
        rotation: &pricer_core::rotation::Rotation,
    ) {
        use pricer_core::gems::{GemPlace, ROTATION_SHORTLIST};
        let Some(at) = info.group else {
            return;
        };
        let uses_group = rotation.steps.iter().any(|s| {
            build
                .skills
                .iter()
                .any(|k| k.name == s.skill && k.at.group == at)
        });
        if !uses_group {
            return;
        }
        let dps = |calc: &mut Calc, with: Option<&GemPlace>| {
            calc.work_rotation_with(build, rotation, main, with)
                .ok()
                .and_then(|w| w.result.map(|r| r.dps))
        };
        let Some(base) = dps(self, None) else {
            return;
        };
        let mut found = Vec::new();
        for (c, t) in info.rotation_shortlist(ROTATION_SHORTLIST) {
            let place = GemPlace {
                group: at,
                target: info.candidates[c].tries[t].target,
                gem: info.candidates[c].name.clone(),
            };
            if let Some(d) = dps(self, Some(&place)) {
                found.push((c, t, d));
            }
        }
        let mut without = Vec::new();
        let on: Vec<u32> = info
            .supports
            .iter()
            .filter(|s| s.enabled && s.without.is_some())
            .map(|s| s.index)
            .collect();
        for index in on {
            let place = GemPlace {
                group: at,
                target: index,
                gem: String::new(),
            };
            if let Some(d) = dps(self, Some(&place)) {
                without.push((index, d));
            }
        }
        info.add_rotation(base, &found, &without);
    }

    pub fn gems(&mut self, main: Option<SkillAt>, group: Option<u32>) -> Result<GemsInfo> {
        let mut request = json!({ "op": "gems" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        if let Some(g) = group {
            request["group"] = json!(g);
        }
        let v = self.ask(request, GEMS_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's support gems answer")
    }

    /// The skill rotation's steps worked out by PoB, each under its own
    /// settings (see [`pricer_core::rotation`]), for the skill `main` to
    /// be the main one again after. Nothing is kept.
    pub fn rotation(
        &mut self,
        steps: &[pricer_core::rotation::StepAsk],
        main: Option<SkillAt>,
        with: Option<&pricer_core::gems::GemPlace>,
    ) -> Result<pricer_core::rotation::RotationAnswer> {
        let mut request = json!({ "op": "rotation", "steps": steps });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        if let Some(w) = with {
            request["with"] = json!(w);
        }
        let v = self.ask(request, GEMS_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's rotation answer")
    }

    /// `rotation` worked out on the loaded build (`build`, its skills),
    /// the skill `main` made the main one again after. A step naming a
    /// skill the build lacks is a problem in the answer, not an error.
    pub fn work_rotation(
        &mut self,
        build: &CalcBuild,
        rotation: &pricer_core::rotation::Rotation,
        main: Option<SkillAt>,
    ) -> Result<pricer_core::rotation::RotationWorked> {
        self.work_rotation_with(build, rotation, main, None)
    }

    /// `work_rotation` with a support gem put in a place for it (`with`),
    /// taken back after.
    pub fn work_rotation_with(
        &mut self,
        build: &CalcBuild,
        rotation: &pricer_core::rotation::Rotation,
        main: Option<SkillAt>,
        with: Option<&pricer_core::gems::GemPlace>,
    ) -> Result<pricer_core::rotation::RotationWorked> {
        self.settle_rotation(build, rotation, main, with)
            .map(|(worked, _)| worked)
    }

    /// `work_rotation_with`, and every step's settings PoB worked out
    /// for it (all the rounds' asks as one: the optimizer asks them of
    /// each change).
    fn settle_rotation(
        &mut self,
        build: &CalcBuild,
        rotation: &pricer_core::rotation::Rotation,
        main: Option<SkillAt>,
        with: Option<&pricer_core::gems::GemPlace>,
    ) -> Result<(
        pricer_core::rotation::RotationWorked,
        Vec<pricer_core::rotation::StepAsk>,
    )> {
        use pricer_core::rotation::{RotationWorked, StepAsk, learn, simulate_rotation};
        if rotation.steps.is_empty() {
            return Ok((RotationWorked::without(build.clone(), None), Vec::new()));
        }
        let mut asks = match rotation.asks(build) {
            Ok(a) => a,
            Err(e) => {
                return Ok((RotationWorked::without(build.clone(), Some(e)), Vec::new()));
            }
        };
        let first = asks.clone();
        // Played out, the rotation shows the conditions each step is used
        // under (what earlier steps left): PoB works those out in turn,
        // until none is missing (a few rounds at most).
        let played = rotation.played_with(build);
        let mut known = Vec::new();
        let mut unknown = Vec::new();
        let mut last;
        let mut round = 0;
        loop {
            let mut answer = self.rotation(&asks, main, with)?;
            learn(&mut known, &asks, std::mem::take(&mut answer.steps));
            for u in std::mem::take(&mut answer.unknown_settings) {
                if !unknown.contains(&u) {
                    unknown.push(u);
                }
            }
            last = answer;
            round += 1;
            let missing = match simulate_rotation(rotation, &played, &known) {
                Ok(r) => r.missing,
                Err(_) => Vec::new(),
            };
            // Six rounds, not the four it was until 2026-12-22: which hits
            // are Opening Blows depends on the damage of the hits before,
            // so better numbers can show one more setting to ask for.
            if missing.is_empty() || round >= 6 {
                break;
            }
            asks = rotation
                .more_asks(build, &missing)
                .map_err(anyhow::Error::msg)?;
        }
        let settled = first
            .into_iter()
            .zip(&known)
            .map(|(ask, k)| StepAsk {
                variants: k.asked.clone(),
                ..ask
            })
            .collect();
        Ok((
            RotationWorked::from_known(rotation, &known, last, unknown),
            settled,
        ))
    }

    /// The goals and passive points the build has, for the optimizer,
    /// for the skill `main`.
    pub fn optimize_facts(
        &mut self,
        main: Option<SkillAt>,
    ) -> Result<pricer_core::optimize::OptimizeInfo> {
        let mut request = json!({ "op": "optimize", "dry": true });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's optimizer answer")
    }

    /// The build optimizer's search for the skill `main`, each best so far
    /// given to `progress` as it comes. It runs until nothing gains, its
    /// time is up, or [`stop_file`] is made. Nothing is kept in the build.
    ///
    /// A stop file already there when it starts is honoured, not cleared:
    /// it's a Stop pressed while the search was starting (the helper
    /// loading, the rotation being settled), and clearing it here lost
    /// that Stop, leaving a search with no time limit running for good
    /// (found by the harness on Ches's PC). The callers clear a stale one
    /// before they start: [`OptimizeRun::start`] before its thread, the
    /// CLI before it calls this.
    // Only the tests call it now: the window and the CLI pass the trade
    // site along (optimize_with).
    #[cfg(test)]
    pub fn optimize(
        &mut self,
        ask: &pricer_core::optimize::OptimizeRequest,
        main: Option<SkillAt>,
        progress: &mut dyn FnMut(pricer_core::optimize::OptimizeInfo),
    ) -> Result<pricer_core::optimize::OptimizeInfo> {
        self.optimize_with(ask, main, progress, None)
    }

    /// [`Calc::optimize`], with the trade site to buy rares from: `trade`
    /// sends a slot's weighted search (PoB's, as the helper made it) and
    /// fetches its listings. Without it, a search asking to buy rares is
    /// told the site can't be reached here, and buys none (a note says so).
    pub fn optimize_with(
        &mut self,
        ask: &pricer_core::optimize::OptimizeRequest,
        main: Option<SkillAt>,
        progress: &mut dyn FnMut(pricer_core::optimize::OptimizeInfo),
        trade: Option<&mut RareSearch<'_>>,
    ) -> Result<pricer_core::optimize::OptimizeInfo> {
        self.optimize_inner(ask, main, progress, trade, None)
    }

    /// The long search (driver.lua's `long_search`): the optimizer's
    /// search, then combinations of uniques around its answer for as long
    /// as `hook` answers true to each tick. Finds and ticks go to `hook`
    /// (a find's answer is ignored). Rares are crafted, or bought through
    /// `trade` when the set-up asks to buy them (Ches, 2026-12-20: an
    /// option, for builds within what things really cost). The answer at
    /// the end is the seed's (the greedy's).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn optimize_long(
        &mut self,
        ask: &pricer_core::optimize::OptimizeRequest,
        main: Option<SkillAt>,
        long: &pricer_core::long_search::LongAsk,
        progress: &mut dyn FnMut(pricer_core::optimize::OptimizeInfo),
        hook: &mut LongHook<'_>,
        trade: Option<&mut RareSearch<'_>>,
    ) -> Result<pricer_core::optimize::OptimizeInfo> {
        self.optimize_inner(ask, main, progress, trade, Some((long, hook)))
    }

    /// [`Calc::optimize_long`] without the trade site (the tests').
    #[cfg(test)]
    pub fn optimize_long_test(
        &mut self,
        ask: &pricer_core::optimize::OptimizeRequest,
        main: Option<SkillAt>,
        long: &pricer_core::long_search::LongAsk,
        progress: &mut dyn FnMut(pricer_core::optimize::OptimizeInfo),
        hook: &mut LongHook<'_>,
    ) -> Result<pricer_core::optimize::OptimizeInfo> {
        self.optimize_long(ask, main, long, progress, hook, None)
    }

    fn optimize_inner(
        &mut self,
        ask: &pricer_core::optimize::OptimizeRequest,
        main: Option<SkillAt>,
        progress: &mut dyn FnMut(pricer_core::optimize::OptimizeInfo),
        mut trade: Option<&mut RareSearch<'_>>,
        mut long: Option<(&pricer_core::long_search::LongAsk, &mut LongHook<'_>)>,
    ) -> Result<pricer_core::optimize::OptimizeInfo> {
        // Every listing the helper was given, by the ref it knows it by:
        // the helper sees only an item's text; the move it picks says
        // which listing, and the listing itself (seller, price, its id
        // for "Open") is put back on the move here.
        let mut listings: Vec<pricer_core::optimize::Bought> = Vec::new();
        let mut request = serde_json::to_value(ask).context("the optimizer's request")?;
        request["op"] = json!("optimize");
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        // The skill rotation's DPS as the goal: every setting its steps
        // are used under, worked out once here; the search sends PoB's
        // numbers for them with each change, and the rotation is played
        // out here.
        // Why settle the rotation here, once: the steps' settings come out
        // of a few rounds of asking PoB and playing out (each round shows
        // which conditions the steps are really used under). Doing those
        // rounds for every try of the search would multiply its time;
        // settled once on the build as it is, each try asks PoB only for
        // those settings and the rotation is played out here, where
        // rotation.rs (its only copy) lives.
        let mut rotating = None;
        // The helper gets the settled asks instead of the rotation itself.
        if let Some(map) = request.as_object_mut() {
            map.remove("rotation");
        }
        if ask.goal == pricer_core::optimize::ROTATION_GOAL {
            let rotation = ask
                .rotation
                .as_ref()
                .filter(|r| !r.steps.is_empty())
                .context("no skill rotation is kept for this build: make one in the Skill rotation window")?;
            let build = self.build.clone().context("no build loaded")?;
            let (worked, steps) = self.settle_rotation(&build, rotation, main, None)?;
            if let Some(problem) = worked.problem {
                bail!("the skill rotation: {problem}");
            }
            let played = rotation.played_with(&build);
            request["rotation_steps"] = json!(steps);
            rotating = Some((rotation.clone(), played, steps));
        }
        if let Some((ask, _)) = &long {
            let mut ask = (*ask).clone();
            // A ref in the seed is another helper's (kept before finds
            // named their listings): here it would name some other one.
            for m in ask.seed.iter_mut().flat_map(|s| &mut s.moves) {
                m.trade_ref = None;
            }
            request["long"] = json!(ask);
        }
        let line = request.to_string();
        self.send(line)?;
        loop {
            let v = self.answer(OPTIMIZE_STEP_TIMEOUT)?;
            // The search asking for a try's rotation DPS (see driver.lua's
            // rotation_dps): it waits on its stdin for the answer, so one
            // line must always go back, 0 when the numbers don't read.
            if v["rotation_numbers"].as_bool() == Some(true) {
                let dps = match &rotating {
                    Some((rotation, played, steps)) => {
                        // A try that can't be played out counts as no
                        // damage: the search just moves on.
                        rotation_dps(rotation, played, steps, &v["steps"]).unwrap_or(0.0)
                    }
                    None => 0.0,
                };
                let back = json!({ "dps": dps }).to_string();
                self.send(back)?;
                continue;
            }
            // The search asking for a slot's listings (see driver.lua's
            // listings_for): as with the rotation's numbers, one line
            // must always go back.
            if v["trade_search"].as_bool() == Some(true) {
                let answer = match trade.as_mut() {
                    Some(search) => {
                        // 0 (or none, from an older driver): any price.
                        let budget = v["budget"].as_f64().filter(|b| *b > 0.0);
                        rare_listings(&mut **search, &v["query"], budget, &mut listings)
                    }
                    None => json!({
                        "ok": false,
                        "error": "the trade site can't be searched from here",
                    }),
                };
                let back = answer.to_string();
                self.send(back)?;
                continue;
            }
            // The long search's tick: where a worker stands; it waits for
            // a line saying whether to go on (held back while paused).
            if v["long_tick"].as_bool() == Some(true) {
                let go = match long.as_mut() {
                    Some((_, hook)) => hook(LongEvent::Tick {
                        cursor: v["cursor"].clone(),
                        tried: v["tried"].as_u64().unwrap_or(0),
                    }),
                    None => false,
                };
                let back = if go {
                    json!({ "go": true })
                } else {
                    json!({ "stop": true })
                }
                .to_string();
                self.send(back)?;
                continue;
            }
            // An old find tried again: nothing goes back.
            if v["long_tried_again"].as_bool() == Some(true) {
                if let Some((_, hook)) = long.as_mut()
                    && let Ok(combo) = serde_json::from_value(v["combo"].clone())
                {
                    hook(LongEvent::TriedAgain(combo));
                }
                continue;
            }
            // A long search's find: nothing goes back.
            if v["long_find"].as_bool() == Some(true) {
                if let Some((_, hook)) = long.as_mut() {
                    match serde_json::from_value::<pricer_core::long_search::Find>(
                        v["find"].clone(),
                    ) {
                        Ok(mut find) => {
                            // Now, while this helper's refs mean
                            // something: finds were kept without their
                            // listings (no seller, price or link to buy
                            // from) until 2026-12-24.
                            name_listings(&mut find.moves, &listings);
                            hook(LongEvent::Find(Box::new(find)));
                        }
                        // The find's JSON goes in the log (cut short):
                        // without it, a find lost overnight can't be
                        // traced to the number that broke it.
                        Err(e) => {
                            let raw = v["find"].to_string();
                            let cut: String = raw.chars().take(4000).collect();
                            tracing::warn!(error = %e, find = %cut, "a long search's find didn't read");
                        }
                    }
                }
                continue;
            }
            let mut info: pricer_core::optimize::OptimizeInfo =
                serde_json::from_value(v.clone()).context("PoB's optimizer answer")?;
            name_listings(&mut info.moves, &listings);
            if v["progress"].as_bool() == Some(true) {
                progress(info);
            } else {
                let _ = std::fs::remove_file(stop_file(&self.calc_dir));
                // Skips belong to the search that just ended: one left
                // over would skip that phase from the next search's start.
                let _ = std::fs::remove_file(skip_file(&self.calc_dir));
                return Ok(info);
            }
        }
    }

    /// PoB's "Import Item": the build at `path` with `item` (PoB's text)
    /// added and worn in `slot`. The build's new text, for the caller to
    /// save; the build loaded is then PoB's in-memory copy.
    pub fn trade_equip(&mut self, path: &Path, slot: &str, item: &str) -> Result<String> {
        self.load(path)?;
        self.loaded = None;
        self.edits = Edits::default();
        let v = self.ask(
            json!({ "op": "trade_equip", "slot": slot, "item": item }),
            LOAD_TIMEOUT,
        )?;
        self.build = serde_json::from_value(v.clone()).ok();
        v["xml"]
            .as_str()
            .map(str::to_owned)
            .context("PoB wrote no build")
    }

    /// From now on, edits live only in PoB's memory: none is kept as a
    /// plan on disk (`plans/`), so nothing the overlay or a later run sees
    /// changes. For `compare`, which edits scratch copies of a build:
    /// without this, each edit would leave a plan keyed by the scratch
    /// file's path in the cache, never cleaned up.
    pub fn scratch(&mut self) {
        self.scratch = true;
    }

    /// Loads the build file afresh, dropping the edits held in memory (a
    /// plan kept on disk for it still comes back, as with [`Calc::load`]).
    /// `compare` starts each variant this way, from the same base.
    pub fn reload(&mut self, path: &Path) -> Result<&CalcBuild> {
        self.loaded = None;
        self.build = None;
        self.edits = Edits::default();
        self.load(path)
    }

    /// Forgets the build loaded and its plan, so that the next
    /// [`Calc::load`] reads both from their files again.
    fn forget(&mut self) {
        self.loaded = None;
        self.build = None;
        self.edits = Edits::default();
        self.settled = None;
    }

    /// PoB's raw output numbers (`mainOutput`) by key for the skill `main`
    /// (`None`: the build's own main skill), with the build's facts; `all`
    /// adds every top-level number and flag. Keys PoB lacks are left out.
    pub fn output(
        &mut self,
        keys: &[String],
        all: bool,
        main: Option<SkillAt>,
    ) -> Result<(CalcBuild, std::collections::BTreeMap<String, Value>)> {
        let mut request = json!({ "op": "output", "keys": keys, "all": all });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let mut v = self.ask(request, COMPARE_TIMEOUT)?;
        let values = serde_json::from_value(v["values"].take()).unwrap_or_default();
        let build = serde_json::from_value(v).context("PoB's output answer")?;
        Ok((build, values))
    }

    /// The edits held in PoB's copy of the loaded build.
    pub fn edits(&self) -> Edits {
        self.edits
    }

    /// One change to the loaded build in PoB's memory, worked out for the
    /// skill `main` (`None`: the build's own main skill). Kept until
    /// [`Calc::save`], undone by [`Calc::undo`]; the file isn't touched.
    pub fn edit(&mut self, change: &Change, main: Option<SkillAt>) -> Result<Edited> {
        let mut request = json!({ "op": "edit", "change": change });
        self.edit_like(&mut request, main)
    }

    /// Takes back the last edit (or redo).
    pub fn undo(&mut self, main: Option<SkillAt>) -> Result<Edited> {
        self.edit_like(&mut json!({ "op": "undo" }), main)
    }

    /// Makes again the last edit undone.
    pub fn redo(&mut self, main: Option<SkillAt>) -> Result<Edited> {
        self.edit_like(&mut json!({ "op": "redo" }), main)
    }

    fn edit_like(&mut self, request: &mut Value, main: Option<SkillAt>) -> Result<Edited> {
        if self.loaded.is_none() || self.build.is_none() {
            bail!("no build loaded");
        }
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request.take(), COMPARE_TIMEOUT)?;
        let edited: Edited = serde_json::from_value(v).context("PoB's edit answer")?;
        self.edits = edited.edits;
        // The skills as the plan has them: a skill the plan added (or took
        // away) is found by name when a window picks it.
        if let Some(build) = self.build.as_mut() {
            build.skills = edited.build.skills.clone();
        }
        // Kept on disk at each step: the plan outlives the helper and the
        // app until it's saved or dropped.
        if self.edits.unsaved
            && let Some((path, _)) = self.loaded.clone()
            && let Err(e) = self.keep_plan(&path)
        {
            tracing::warn!(error = format!("{e:#}"), "keeping the plan");
        }
        Ok(edited)
    }

    /// Writes the loaded build, with its edits, to its file (the file as
    /// it was kept in the backups folder). Refused if the file changed
    /// since it was loaded (PoB saved it, an import), unless `anyway`.
    /// The backup's path.
    pub fn save(&mut self, anyway: bool) -> Result<PathBuf> {
        let (path, loaded_at) = self.loaded.clone().context("no build loaded")?;
        let modified = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .with_context(|| format!("reading {}", path.display()))?;
        if modified != loaded_at && !anyway {
            bail!(
                "{} was changed since it was loaded; save anyway to replace it",
                path.display()
            );
        }
        let before = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned());
        let v = self.ask(json!({ "op": "save", "name": name }), LOAD_TIMEOUT)?;
        let xml = v["xml"].as_str().context("PoB wrote no build")?;
        let backup = files::keep_backup(&self.calc_dir.join("backups"), &path, &before)?;
        files::write_replacing(&path, xml)?;
        let saved_at = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .with_context(|| format!("reading {}", path.display()))?;
        let plan = self.plan_file(&path);
        let _ = std::fs::remove_file(plan.with_extension("base"));
        let _ = std::fs::remove_file(plan);
        self.loaded = Some((path, saved_at));
        self.build = serde_json::from_value(v.clone()).ok().or(self.build.take());
        self.edits = serde_json::from_value(v["edits"].clone()).unwrap_or_default();
        Ok(backup)
    }

    fn plan_file(&self, path: &Path) -> PathBuf {
        plan_file(&self.calc_dir, path)
    }

    /// Keeps the loaded build's plan (PoB's text of it as edited) for the
    /// next time `path` is loaded.
    fn keep_plan(&mut self, path: &Path) -> Result<()> {
        if self.scratch {
            return Ok(());
        }
        let v = self.ask(
            json!({ "op": "save", "name": "plan", "plan": true }),
            LOAD_TIMEOUT,
        )?;
        let xml = v["xml"].as_str().context("PoB wrote no build")?;
        let file = self.plan_file(path);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        files::write_replacing(&file, xml)?;
        // The file the plan stands on, by its modified time when loaded.
        if let Some((_, at)) = &self.loaded {
            let since = at.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            files::write_replacing(
                &file.with_extension("base"),
                &format!("{} {}", since.as_secs(), since.subsec_nanos()),
            )?;
        }
        Ok(())
    }

    /// Drops the plan on the loaded build: the build as its file has it.
    pub fn drop_plan(&mut self) -> Result<&CalcBuild> {
        let (path, _) = self.loaded.clone().context("no build loaded")?;
        let plan = self.plan_file(&path);
        let _ = std::fs::remove_file(plan.with_extension("base"));
        let _ = std::fs::remove_file(plan);
        self.loaded = None;
        self.edits = Edits::default();
        self.load(&path)
    }

    /// Whether the helper still runs and can be used.
    pub fn alive(&mut self) -> bool {
        !self.stopped && matches!(self.child.try_wait(), Ok(None))
    }

    fn stop(&mut self) {
        self.stopped = true;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Calc {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The bit set in the id of a job the crafting simulator asks: its jobs
/// and the panel's don't replace each other.
pub const CRAFT: u64 = 1 << 63;
/// The bit set in the id of a Trader's job: each is kept (one a slot, or
/// a step of one), none replaces another.
pub const TRADER: u64 = 1 << 62;

/// One thing for the helper to do: load the build, and answer for the item
/// (none: only get PoB started and the build loaded, ahead of a check).
pub struct Job {
    /// Who asks: the panel's check id, or [`CRAFT`] and the simulator's
    /// count.
    pub id: u64,
    pub calc_dir: PathBuf,
    pub build: PathBuf,
    pub item: Option<String>,
    /// The skill PoB's numbers are for, by name (`pob_skill`); empty, or
    /// one the build doesn't have: the build's own main skill.
    pub skill: String,
    /// A Trader's job instead of an item's (its id has [`TRADER`] set).
    pub trader: Option<TraderAsk>,
}

impl Job {
    /// The app's cache (the helper's folder is in it).
    fn cache_dir(&self) -> &Path {
        self.calc_dir.parent().unwrap_or(&self.calc_dir)
    }

    /// Whether it tries something on the build hundreds of times over, most
    /// often each over a whole skill rotation: minutes for PoB.
    fn is_ranking(&self) -> bool {
        matches!(
            self.trader,
            Some(TraderAsk::Passives { .. } | TraderAsk::GemsRotation(_))
        )
    }

    /// Whether it takes PoB more than a second or two: the jobs any quick
    /// one goes ahead of ([`next_job`]).
    fn is_long(&self) -> bool {
        self.is_ranking()
            || matches!(
                self.trader,
                Some(
                    TraderAsk::Rotation(_)
                        | TraderAsk::Query { .. }
                        | TraderAsk::Uniques { .. }
                        | TraderAsk::Score { .. }
                )
            )
    }

    /// The PoB this job runs on, to tell a change (the app's copy switched
    /// to another version); empty with none yet.
    fn install(&self) -> String {
        resolve(self.cache_dir())
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// Where the plan (edits not saved) on the build at `path` is kept, in
/// PoB's settings folder `calc_dir` (never beside the build): written at
/// each edit, read back whenever the build is loaded, removed when the
/// plan is saved or dropped.
pub(crate) fn plan_file(calc_dir: &Path, path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let key = pricer_net::account::character_hash(&path.to_string_lossy());
    calc_dir.join("plans").join(format!("{key}.xml"))
}

/// The plan kept for the build at `path` in `calc_dir`, as PoB wrote it
/// (none: no plan). The long search counts it as part of the build: its
/// helper loads it with the build.
pub fn plan_text(calc_dir: &Path, path: &Path) -> Option<String> {
    std::fs::read_to_string(plan_file(calc_dir, path)).ok()
}

/// The build at `path` as every window shows it: its plan if one is kept,
/// else its file.
pub fn build_text(calc_dir: &Path, path: &Path) -> Result<String> {
    match plan_text(calc_dir, path) {
        Some(plan) => Ok(plan),
        None => {
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
        }
    }
}

/// The name a search's build goes by in the game's Build Planner list (and
/// its file's): "<build> (optimizer)", beside the build's own, which a find
/// not in the plan must never replace. One name for every result of the
/// build: the next one sent takes its place, so the game's list doesn't
/// fill up with old finds.
pub fn optimizer_planner_name(build: Option<&Path>) -> String {
    let stem = build
        .and_then(Path::file_stem)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Build".to_owned());
    format!("{stem} (optimizer)")
}

/// A search's result to send to the in-game planner without touching the
/// build or its plan: a build's text and the changes the search made to it.
///
/// It carries the text the search worked from, taken when the result was
/// shown, rather than using the build loaded: by the time Send is pressed
/// the result may be in the plan already (its changes would go in twice),
/// another plan may be open, or another character be played. So whatever
/// state the windows are in, what's sent is what was shown (Ches,
/// 2026-12-24: put in the plan and shown on the tree, a long search's find
/// had its Send button greyed out for good).
#[derive(Debug, Clone, PartialEq)]
pub struct PlannerBuild {
    /// The name in the game's list.
    pub name: String,
    /// The build the changes were found on, as PoB wrote it.
    pub xml: String,
    pub changes: Vec<Change>,
    /// Said with "Sent ...": what isn't in it.
    pub note: Option<String>,
}

impl PlannerBuild {
    /// The build against itself with the changes: PoB's stats for `skill`
    /// (none: the build's own main skill), the damage of `second` (weapon
    /// set 2's skill, when both sets were searched), and each rotation.
    ///
    /// Worked out when asked, from the changes, not kept with a search's
    /// finds: finds made before this existed can be compared too (Ches
    /// asked), and the numbers are of the PoB in use now.
    pub fn compare(
        &self,
        mut helper: Calc,
        skill: Option<&str>,
        second: Option<&str>,
        rotations: &[(String, pricer_core::rotation::Rotation)],
    ) -> Result<pricer_core::build_compare::BuildCompare> {
        use pricer_core::build_compare::{BuildCompare, RotationRow, rows};
        let mut build = self.load_base(&mut helper)?;
        let skill = skill
            .filter(|s| build.skill_named(s).is_some())
            .or(build.main_name())
            .map(str::to_owned);
        let sides = |helper: &mut Calc, build: &CalcBuild| -> Result<_> {
            let at = |name: Option<&str>| name.and_then(|n| build.skill_named(n));
            let main = at(skill.as_deref());
            let stats = helper.stat_values(main)?;
            let other = match at(second) {
                Some(s) => Some(helper.stat_values(Some(s))?),
                None => None,
            };
            let played: Vec<Result<f64, String>> = rotations
                .iter()
                .map(|(_, r)| match helper.work_rotation(build, r, main) {
                    Ok(w) => match (w.result, w.problem) {
                        (Some(r), _) => Ok(r.pack_dps),
                        (None, p) => Err(p.unwrap_or_else(|| "no result".to_owned())),
                    },
                    Err(e) => Err(format!("{e:#}")),
                })
                .collect();
            Ok((stats, other, played))
        };
        let (before, before2, played) = sides(&mut helper, &build)?;
        if let Some(now) = self.apply(&mut helper)? {
            build = now;
        }
        let (after, after2, played_after) = sides(&mut helper, &build)?;
        let (rows_, unchanged) = rows(&before, &after);
        // Only the damage of set 2's skill: the first group of the sidebar.
        // The rest is the character's, already in the rows above.
        let second = second.zip(before2.zip(after2)).map(|(name, (b, a))| {
            let mut damage = rows(&b, &a).0;
            damage.retain(|r| r.group <= 0);
            (name.to_owned(), damage)
        });
        Ok(BuildCompare {
            skill,
            rows: rows_,
            unchanged,
            second,
            rotations: rotations
                .iter()
                .zip(played.into_iter().zip(played_after))
                .map(|((name, _), (before, after))| RotationRow {
                    name: name.clone(),
                    before,
                    after,
                })
                .collect(),
        })
    }

    /// The build the changes are to, loaded into `helper` from a scratch
    /// file (PoB takes its text whole, so the file can go at once).
    fn load_base(&self, helper: &mut Calc) -> Result<CalcBuild> {
        // Else each change would keep a plan for the scratch file.
        helper.scratch();
        let dir = tempfile::Builder::new()
            .prefix("poe2-pricer-result-")
            .tempdir()
            .context("making a scratch folder")?;
        let copy = dir.path().join("build.xml");
        std::fs::write(&copy, &self.xml).with_context(|| format!("writing {}", copy.display()))?;
        helper.load(&copy).cloned()
    }

    /// The changes made, in order; the build after the last (none: there
    /// were none).
    fn apply(&self, helper: &mut Calc) -> Result<Option<CalcBuild>> {
        let mut build = None;
        for change in &self.changes {
            build = Some(helper.edit(change, None)?.build);
        }
        Ok(build)
    }

    /// Makes it with `helper`, a PoB of its own, and writes the file (to
    /// `out`, or the game's folder). Nothing is written if a change is
    /// refused: part of a find would pass for all of it.
    ///
    /// The overlay's own helper isn't used: loading another text there
    /// would lose the plan's undo steps. A second PoB takes a few seconds
    /// to start, only when Send is pressed.
    pub fn send(&self, mut helper: Calc, out: Option<&Path>) -> Result<crate::planner::Sent> {
        self.load_base(&mut helper)?;
        self.apply(&mut helper)?;
        let made = helper.planner(Some(&self.name))?;
        let mut sent = crate::planner::write(&made, out)?;
        sent.note = self.note.clone();
        Ok(sent)
    }
}

/// Whether the build at `path` has a plan kept in `calc_dir`.
pub fn has_plan(calc_dir: &Path, path: &Path) -> bool {
    plan_file(calc_dir, path).is_file()
}

/// Whether an import by itself waits: a plan is open in the helper, or
/// one is kept for `build` (the build the import goes into), as after a
/// restart, before the helper has loaded it.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn import_waits(plan_open: bool, calc_dir: &Path, build: Option<&Path>) -> bool {
    plan_open || build.is_some_and(|b| has_plan(calc_dir, b))
}

/// A modified time kept as `<secs> <nanos>`.
fn read_time(path: &Path) -> Option<SystemTime> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut parts = text.split_whitespace();
    let secs: u64 = parts.next()?.parse().ok()?;
    let nanos: u32 = parts.next()?.parse().ok()?;
    std::time::UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
}

/// A failed start is tried again only after this long (or for another
/// install folder), never in a loop.
const RETRY_AFTER: Duration = Duration::from_secs(120);

/// What a ranking stopped for a newer one answers (nobody waits for it).
const GIVEN_UP: &str = "a newer ranking took its place";

/// The memory (MB) that must be left for the rankings to get a helper of
/// their own: it takes about 1 GB, and what the game, or the long search,
/// asks for next must still fit. With less, a ranking is done by the one
/// helper there is, and the windows wait for it.
const RANKING_MB: u64 = 2560;

/// How long the rankings' helper is kept with nothing to do: another
/// ranking often follows (a rotation or Rank by changed), and starting
/// PoB takes seconds; but it holds its 1 GB beside the game.
const RANKING_IDLE: Duration = Duration::from_secs(60);

/// The helper, run on a thread of its own for the overlay: the newest job
/// waiting is done (older ones a newer panel replaced are dropped), and
/// each answer is sent back with its panel's id.
///
/// The jobs that take PoB minutes ([`Job::is_ranking`]) have a second
/// helper, on a second thread ([`rankings`]), while there is memory for
/// it. Every window asks here, and with one helper doing one job at a
/// time, Ches's Character window waited 45 minutes for support gems to be
/// ranked by a skill rotation (2026-12-24).
pub struct Service {
    jobs: std::sync::mpsc::Sender<Job>,
    /// The loaded build has a plan (edits not saved): the import waits.
    plan_open: Arc<std::sync::atomic::AtomicBool>,
    pub answers: Receiver<(u64, Result<CalcAnswer, String>)>,
    /// The Trader's answers, by its job's id.
    pub trader_answers: Receiver<(u64, Result<TraderAnswer, String>)>,
}

/// The service's `wake`, shared with the threads of [`run_aside`].
type Wake = Mutex<Box<dyn Fn() + Send>>;

fn wake_all(wake: &Wake) {
    let wake = wake
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    (*wake)();
}

/// What the service's thread and the rankings' share.
#[derive(Default)]
struct Ranking {
    /// The last list of passives asked for: one under way is given up.
    newest_passives: std::sync::atomic::AtomicU64,
    /// The rankings' helper runs: its memory is already taken.
    running: std::sync::atomic::AtomicBool,
}

/// The rankings, on a helper of their own, one at a time (a list of
/// passives its window no longer waits for is stopped on the way). It only
/// reads the build and its plan, from their files as they are at each job:
/// the edits are made in the other helper, which keeps the plan's file up
/// to date.
fn rankings(
    jobs: &Receiver<Job>,
    answers: &std::sync::mpsc::Sender<(u64, Result<TraderAnswer, String>)>,
    wake: &Wake,
    shared: &Arc<Ranking>,
) {
    let mut calc: Option<Calc> = None;
    let mut memo = Memo::default();
    // The plan the helper has the build loaded with.
    let mut plan: Option<String> = None;
    let mut waiting: Vec<Job> = Vec::new();
    loop {
        if waiting.is_empty() {
            match jobs.recv_timeout(RANKING_IDLE) {
                Ok(job) => waiting.push(job),
                Err(RecvTimeoutError::Timeout) => {
                    calc = None;
                    shared.running.store(false, Relaxed);
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        waiting.extend(jobs.try_iter());
        waiting = newest_of_each(waiting);
        let job = waiting.remove(0);
        let Some(ask) = &job.trader else { continue };
        // A build is loaded again when its file changed (`Calc::load`), but
        // a plan changed by the other helper only shows in the plan's file.
        let now = plan_text(&job.calc_dir, &job.build);
        if now != plan {
            if let Some(c) = calc.as_mut() {
                c.forget();
            }
            plan = now;
        }
        let start = |job: &Job| {
            let dir = resolve(job.cache_dir())?;
            let mut c = Calc::start(&dir, &job.calc_dir)?;
            // Its copy of the plan is never written back.
            c.scratch();
            Ok(c)
        };
        shared.running.store(true, Relaxed);
        if let Some(c) = calc.as_mut() {
            c.unwanted = None;
        }
        let id = job.id;
        // Only a newer list of passives replaces one: support gems being
        // ranked are another window's.
        let passives = matches!(ask, TraderAsk::Passives { .. });
        let given_up = {
            let shared = Arc::clone(shared);
            move || passives && shared.newest_passives.load(Relaxed) != id
        };
        // Set once the helper is there: `run_trader` may start it.
        let result = prepare(&mut calc, &mut memo, &job, &start).and_then(|_| {
            if let Some(c) = calc.as_mut() {
                c.unwanted = Some(Box::new(given_up));
            }
            run_trader(&mut calc, &mut memo, &job, ask, &start)
        });
        shared.running.store(calc.is_some(), Relaxed);
        match &result {
            Err(e) if e == GIVEN_UP => tracing::debug!(ask = ask.what(), "{e}"),
            Err(e) => {
                tracing::warn!(error = %e, ask = ask.what(), "Path of Building's calculation");
            }
            Ok(_) => {}
        }
        if answers.send((job.id, result)).is_err() {
            return;
        }
        wake_all(wake);
    }
}

/// The next of the jobs waiting: the first quick one, in the order asked,
/// before any that takes PoB long. (Edits are quick, so what is worked out
/// after them has them; a window whose build changed meanwhile asks again
/// by itself.)
fn next_job(waiting: &mut Vec<Job>) -> Job {
    let at = waiting.iter().position(|j| !j.is_long()).unwrap_or(0);
    waiting.remove(at)
}

impl Service {
    /// `wake` is called after each answer (to repaint the panel).
    pub fn new(wake: impl Fn() + Send + 'static) -> Service {
        let (jobs, rx) = channel::<Job>();
        let (tx, answers) = channel();
        let (trader_tx, trader_answers) = channel();
        let plan_open = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let planned = Arc::clone(&plan_open);
        let wake: Arc<Wake> = Arc::new(Mutex::new(Box::new(wake)));
        let (rank_tx, rank_rx) = channel::<Job>();
        let ranking = Arc::new(Ranking::default());
        {
            let (tx, wake, ranking) = (trader_tx.clone(), Arc::clone(&wake), Arc::clone(&ranking));
            std::thread::Builder::new()
                .name("pob-rank".into())
                .spawn(move || rankings(&rank_rx, &tx, &wake, &ranking))
                .expect("starting the pob-rank thread");
        }
        std::thread::Builder::new()
            .name("pob-calc".into())
            .spawn(move || {
                let mut calc: Option<Calc> = None;
                let mut memo = Memo::default();
                let mut waiting: Vec<Job> = Vec::new();
                loop {
                    if waiting.is_empty() {
                        let Ok(first) = rx.recv() else { return };
                        waiting.push(first);
                    }
                    // What was asked during the last job is looked at
                    // before the next: a quick one goes ahead.
                    waiting.extend(rx.try_iter());
                    waiting = newest_of_each(waiting);
                    let job = next_job(&mut waiting);
                    let start = |job: &Job| {
                        resolve(job.cache_dir()).and_then(|dir| Calc::start(&dir, &job.calc_dir))
                    };
                    // On a thread of their own: they start a PoB of
                    // their own, and with a rotation or two take half a
                    // minute that every other window would wait out.
                    if let Some(TraderAsk::PlannerBuild(_) | TraderAsk::Compare(_)) = &job.trader {
                        let (tx, wake) = (trader_tx.clone(), Arc::clone(&wake));
                        std::thread::spawn(move || {
                            let result = run_aside(&job).map_err(|e| format!("{e:#}"));
                            if let Err(e) = &result {
                                tracing::warn!(error = %e, "a search's result");
                            }
                            if tx.send((job.id, result)).is_ok() {
                                wake_all(&wake);
                            }
                        });
                        continue;
                    }
                    // The rankings' own helper, if it runs or there is
                    // memory for it. (By now the edits asked before this
                    // job are done, and their plan is in its file, which
                    // is where that helper reads it.)
                    let job = if job.is_ranking()
                        && (ranking.running.load(Relaxed)
                            || crate::free_memory::left_mb().is_none_or(|mb| mb >= RANKING_MB))
                    {
                        if matches!(job.trader, Some(TraderAsk::Passives { .. })) {
                            ranking.newest_passives.store(job.id, Relaxed);
                        }
                        match rank_tx.send(job) {
                            Ok(()) => continue,
                            // Its thread is gone: done here.
                            Err(back) => back.0,
                        }
                    } else {
                        job
                    };
                    if let Some(ask) = &job.trader {
                        let result = run_trader(&mut calc, &mut memo, &job, ask, &start);
                        planned.store(calc.as_ref().is_some_and(|c| c.edits().unsaved), Relaxed);
                        if let Err(e) = &result {
                            tracing::warn!(error = %e, ask = ask.what(), "Path of Building's calculation");
                        }
                        if trader_tx.send((job.id, result)).is_err() {
                            return;
                        }
                        wake_all(&wake);
                        continue;
                    }
                    let result = run(&mut calc, &mut memo, &job, &start);
                    if let Err(e) = &result {
                        tracing::warn!(error = %e, "Path of Building's calculation");
                    }
                    planned.store(calc.as_ref().is_some_and(|c| c.edits().unsaved), Relaxed);
                    if job.item.is_some() {
                        if tx.send((job.id, result)).is_err() {
                            return;
                        }
                        wake_all(&wake);
                    }
                }
            })
            .expect("starting the pob-calc thread");
        Service {
            jobs,
            plan_open,
            answers,
            trader_answers,
        }
    }

    /// Whether the loaded build has a plan (edits not saved), as of the
    /// last job done.
    pub fn plan_open(&self) -> bool {
        self.plan_open.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn ask(&self, job: Job) {
        let _ = self.jobs.send(job);
    }
}

/// The jobs waiting, each asker's newest only (an older one a newer panel
/// or craft replaced is dropped), in the order they were asked. So with
/// the Next passives list's: it asks again whenever the build changes and
/// drops the answer to its ask before, and each can take PoB a minute that
/// everything asked after it would wait out for nothing.
fn newest_of_each(jobs: Vec<Job>) -> Vec<Job> {
    let mut kept: Vec<Job> = Vec::new();
    for job in jobs {
        if job.id & TRADER == 0 {
            kept.retain(|k| k.id & TRADER != 0 || k.id & CRAFT != job.id & CRAFT);
        }
        let passives = |j: &Job| matches!(j.trader, Some(TraderAsk::Passives { .. }));
        if passives(&job) {
            kept.retain(|k| !passives(k));
        }
        kept.push(job);
    }
    kept
}

/// Failures not to repeat: a start that failed lately for an install, and
/// a build file whose load stopped the helper (until the file changes).
#[derive(Default)]
struct Memo {
    failed_start: Option<(String, std::time::Instant, String)>,
    /// The build file, its modified time and the install it stopped.
    bad_build: Option<(PathBuf, SystemTime, String, String)>,
}

/// Does one job, starting the helper first (with `start`) if it isn't
/// running, unless that failed lately for the same install or the build
/// stopped it last time.
fn run(
    calc: &mut Option<Calc>,
    memo: &mut Memo,
    job: &Job,
    start: &dyn Fn(&Job) -> Result<Calc>,
) -> Result<CalcAnswer, String> {
    let build = prepare(calc, memo, job, start)?;
    let Some(c) = calc.as_mut() else {
        return Err("no helper".to_owned());
    };
    let answer = match &job.item {
        Some(item) => c
            .compare(item, build.skill_named(&job.skill))
            .map(|(slots, build)| CalcAnswer { build, slots }),
        None => Ok(CalcAnswer {
            build,
            slots: Vec::new(),
        }),
    };
    if answer.is_err() && !c.alive() {
        *calc = None;
    }
    answer.map_err(|e| format!("{e:#}"))
}

/// The build's kept skill rotation named `name` (none, or a name it no
/// longer has: the Skill rotation window's picked one), if it has steps:
/// what the Trader's "Skill rotation DPS" plays out. Read afresh for each
/// job, so a rotation changed in its window counts from the next search
/// or scoring on.
fn kept_rotation(job: &Job, name: Option<&str>) -> Option<pricer_core::rotation::Rotation> {
    kept_rotation_of(job.cache_dir(), &job.build, name)
}

/// [`kept_rotation`] for a build file and the app's cache (the `trader`
/// command's, which has no job).
pub fn kept_rotation_of(
    cache_dir: &Path,
    build: &Path,
    name: Option<&str>,
) -> Option<pricer_core::rotation::Rotation> {
    let kept = crate::rotation::read_kept(&crate::rotation::store(cache_dir));
    kept.named(&crate::rotation::build_key(build), name)
        .filter(|r| !r.steps.is_empty())
        .cloned()
}

/// The build's kept rotations with steps, the picked one first: the
/// Trader's rotation picker.
pub fn rotation_choices(
    cache_dir: &Path,
    build: &Path,
) -> Vec<pricer_core::trader::RotationChoice> {
    let kept = crate::rotation::read_kept(&crate::rotation::store(cache_dir));
    let key = crate::rotation::build_key(build);
    kept.names(&key)
        .into_iter()
        .filter_map(|name| {
            let r = kept
                .named(&key, Some(&name))
                .filter(|r| !r.steps.is_empty())?;
            Some(pricer_core::trader::RotationChoice {
                name,
                kills: r.kills,
            })
        })
        .collect()
}

/// Does a Trader job, as [`run`] does a panel's.
fn run_trader(
    calc: &mut Option<Calc>,
    memo: &mut Memo,
    job: &Job,
    ask: &TraderAsk,
    start: &dyn Fn(&Job) -> Result<Calc>,
) -> Result<TraderAnswer, String> {
    let build = prepare(calc, memo, job, start)?;
    let Some(c) = calc.as_mut() else {
        return Err("no helper".to_owned());
    };
    let main = build.skill_named(&job.skill);
    let answer = match ask {
        TraderAsk::Info { weapon_set } => c.trader(main, *weapon_set).map(|mut info| {
            // "Skill rotation DPS" offered beside PoB's stats when the
            // build keeps a rotation with steps, with the build's
            // rotations to pick from (a build can keep several).
            info.rotations = rotation_choices(job.cache_dir(), &job.build);
            if !info.rotations.is_empty() {
                info.stats.push(pricer_core::trader::rotation_choice());
            }
            TraderAnswer::Info(info)
        }),
        TraderAsk::Query { slot, options } => {
            let rotation = options
                .wants_rotation()
                .then(|| kept_rotation(job, options.rotation.as_deref()))
                .flatten();
            c.trade_query(slot, options, main, rotation.as_ref())
                .map(TraderAnswer::Query)
        }
        TraderAsk::Uniques {
            slot,
            kinds,
            skip,
            options,
        } => {
            let rotation = options
                .wants_rotation()
                .then(|| kept_rotation(job, options.rotation.as_deref()))
                .flatten();
            c.trade_uniques(slot, kinds, skip, options, main, rotation.as_ref())
                .map(TraderAnswer::Uniques)
        }
        TraderAsk::Score {
            slot,
            items,
            options,
        } => {
            let rotation = options
                .wants_rotation()
                .then(|| kept_rotation(job, options.rotation.as_deref()))
                .flatten();
            c.trade_score(slot, items, options, main, rotation.as_ref())
                .map(TraderAnswer::Scores)
        }
        TraderAsk::Passives {
            depth,
            rotation,
            rotation_name,
            small,
        } => {
            // Ranked by the skill rotation: the one of the build's kept
            // rotations picked beside Rank by (`rotation_name`), else the
            // Skill rotation window's picked one. Asking by name picks
            // nothing in the Skill rotation window: the two windows can
            // look at different rotations (mapping, bossing).
            let kept = rotation
                .then(|| crate::rotation::read_kept(&crate::rotation::store(job.cache_dir())));
            let key = crate::rotation::build_key(&job.build);
            let picked = kept
                .as_ref()
                .and_then(|k| k.named(&key, rotation_name.as_deref()))
                .map(|r| (r, *small));
            let mut answer = c.passives_with(*depth, main, picked);
            if let Ok(info) = answer.as_mut()
                && *rotation
            {
                // The picker's choices, and which one these numbers are.
                if let Some(kept) = kept.as_ref().filter(|k| k.builds.contains_key(&key)) {
                    info.rotations = kept.names(&key);
                }
                info.rotation_name = picked.map(|(r, _)| r.shown_name());
                if info.rotation_problem.is_none() {
                    match picked {
                        None => {
                            info.rotation_problem = Some(
                                "no skill rotation is kept for this build: make one in the Skill rotation window"
                                    .into(),
                            );
                        }
                        // Before, a picked rotation with no steps (a new
                        // one, or the window's pick moved to an empty one)
                        // was never worked out and the list said it was
                        // "working out" for ever.
                        Some((r, _)) if r.steps.is_empty() => {
                            info.rotation_problem = Some(format!(
                                "the rotation \"{}\" has no steps: add some in the Skill rotation window",
                                r.shown_name()
                            ));
                        }
                        Some(_) => {}
                    }
                }
            }
            answer.map(TraderAnswer::Passives)
        }
        TraderAsk::Gems { group } => c.gems(main, *group).map(TraderAnswer::Gems),
        TraderAsk::GemsRotation(info) => {
            // The build's kept skill rotation (the Skill rotation window's).
            let kept = crate::rotation::read_kept(&crate::rotation::store(job.cache_dir()));
            let mut info = (**info).clone();
            if let Some(rotation) = kept
                .builds
                .get(&crate::rotation::build_key(&job.build))
                .filter(|r| !r.steps.is_empty())
            {
                c.rotate_gems(&mut info, main, &build, rotation);
            }
            Ok(TraderAnswer::Gems(info))
        }
        TraderAsk::Sheet => c.sheet(main).map(TraderAnswer::Sheet),
        TraderAsk::Calcs => c.calcs(main).map(TraderAnswer::Calcs),
        TraderAsk::Rotation(rotation) => c
            .work_rotation(&build, rotation, main)
            .map(|w| TraderAnswer::Rotation(Box::new(w))),
        TraderAsk::Config => c.config(main).map(TraderAnswer::Config),
        TraderAsk::Skills => c.skills(main).map(TraderAnswer::Skills),
        TraderAsk::Items => c.items(main).map(TraderAnswer::Items),
        TraderAsk::ItemTooltip { id, slot } => c
            .item_tooltip(*id, slot.as_deref(), main)
            .map(TraderAnswer::ItemTooltip),
        TraderAsk::ItemDb {
            kind,
            find,
            kind_of,
        } => c
            .item_db(kind, find, kind_of.as_deref())
            .map(TraderAnswer::ItemDb),
        TraderAsk::NewItemTooltip(item) => c
            .new_item_tooltip(item, main)
            .map(TraderAnswer::NewItemTooltip),
        TraderAsk::ItemMods { item } => c.item_mods(item).map(TraderAnswer::ItemMods),
        TraderAsk::ItemRunes { item, id } => c.item_runes(item, *id).map(TraderAnswer::ItemRunes),
        TraderAsk::RewriteItem { item } => c.item_text(item).map(TraderAnswer::ItemText),
        TraderAsk::ItemAnoints { item } => c.item_anoints(item).map(TraderAnswer::ItemAnoints),
        TraderAsk::AnointItem { item, notable } => c
            .item_anoint(item, notable.as_deref())
            .map(TraderAnswer::ItemText),
        TraderAsk::AddItemMod { item, source, id } => {
            c.item_add_mod(item, source, id).map(TraderAnswer::ItemText)
        }
        TraderAsk::Notes => c.notes().map(TraderAnswer::Notes),
        TraderAsk::BuildCode => c.build_code().map(TraderAnswer::BuildCode),
        // Written here, on the helper's thread: a file in Documents is
        // quick, and the window gets where it went in one answer.
        TraderAsk::Planner { name } => c
            .planner(name.as_deref())
            .and_then(|made| crate::planner::write(&made, None))
            .map(TraderAnswer::Planner),
        // [`Service`] gives these to [`run_aside`]: they need no build here.
        TraderAsk::PlannerBuild(_) | TraderAsk::Compare(_) => Err(anyhow!("not done here")),
        TraderAsk::Tree => c.tree().map(|t| TraderAnswer::Tree(Box::new(t))),
        TraderAsk::TreeAlloc => c.tree_alloc(main).map(|mut t| {
            // To pick one for the tree's numbers, before any was asked.
            t.rotations = rotation_choices(job.cache_dir(), &job.build)
                .into_iter()
                .map(|r| r.name)
                .collect();
            TraderAnswer::TreeAlloc(Box::new(t))
        }),
        TraderAsk::NodeTooltip { id, rotation } => c.node_tooltip(*id, main).map(|mut tip| {
            if let Some(name) = rotation {
                let kept = crate::rotation::read_kept(&crate::rotation::store(job.cache_dir()));
                let key = crate::rotation::build_key(&job.build);
                let name = Some(name.as_str()).filter(|n| !n.is_empty());
                tip.rotation = kept
                    .named(&key, name)
                    .and_then(|r| c.node_rotation(*id, main, r));
            }
            TraderAnswer::NodeTooltip(tip)
        }),
        TraderAsk::SetConfig(change) => c
            .set_config(change, main)
            .map(|(edited, backup)| TraderAnswer::Configured { edited, backup }),
        TraderAsk::CalcBreakdown { at } => c.calc_breakdown(*at, main).map(TraderAnswer::Breakdown),
        TraderAsk::Breakdown { key, actor } => c
            .breakdown(key, actor.as_deref(), main)
            .map(TraderAnswer::Breakdown),
        TraderAsk::Equip { slot, item } => equip(c, &job.build, &job.calc_dir, slot, item)
            .map(|backup| TraderAnswer::Equipped { backup }),
        TraderAsk::Edit(change) => c.edit(change, main).map(TraderAnswer::Edited),
        TraderAsk::Undo => c.undo(main).map(TraderAnswer::Edited),
        TraderAsk::Redo => c.redo(main).map(TraderAnswer::Edited),
        TraderAsk::Save { anyway } => c.save(*anyway).map(|backup| TraderAnswer::Saved { backup }),
        TraderAsk::DropPlan => c.drop_plan().cloned().map(TraderAnswer::Dropped),
        TraderAsk::OptimizeFacts => c
            .optimize_facts(main)
            .map(|i| TraderAnswer::Optimized(Box::new(i))),
    };
    if answer.is_err() && !c.alive() {
        *calc = None;
    }
    answer.map_err(|e| format!("{e:#}"))
}

/// PoB's "Import Item", saved: the build file replaced whole, its old text
/// kept in the cache. Refused when PoB saved the file meanwhile.
fn equip(c: &mut Calc, build: &Path, calc_dir: &Path, slot: &str, item: &str) -> Result<PathBuf> {
    // Saving the build would save the plan with it.
    if c.edits().unsaved {
        bail!("the build has planned changes not saved: save or drop them first");
    }
    let before =
        std::fs::read_to_string(build).with_context(|| format!("reading {}", build.display()))?;
    let modified = std::fs::metadata(build).and_then(|m| m.modified()).ok();
    let xml = c.trade_equip(build, slot, item)?;
    if std::fs::metadata(build).and_then(|m| m.modified()).ok() != modified {
        bail!("{} was saved meanwhile; try again", build.display());
    }
    let backup = files::keep_backup(&calc_dir.join("backups"), build, &before)?;
    files::write_replacing(build, &xml)?;
    Ok(backup)
}

/// Where the app asks a running optimizer to stop (in PoB's settings
/// folder, the only place the helper may look).
pub fn stop_file(calc_dir: &Path) -> PathBuf {
    calc_dir.join("optimize.stop")
}

/// Where the app asks a running optimizer to skip a phase: the phases'
/// names (`passives`), one a line, which the driver reads with the stop
/// file and skips for the rest of that search. A name, not a bare "skip",
/// so a press landing just as the search moves on skips the phase Ches
/// saw running, not the next one.
pub fn skip_file(calc_dir: &Path) -> PathBuf {
    calc_dir.join("optimize.skip")
}

/// What a running optimizer tells the app.
#[derive(Debug)]
pub enum OptimizeEvent {
    /// The best so far.
    Progress(pricer_core::optimize::OptimizeInfo),
    Done(Result<pricer_core::optimize::OptimizeInfo, String>),
}

/// The build optimizer, running on a helper of its own (the app's other
/// Path of Building windows keep theirs), on a thread of its own: it goes
/// on with its window closed, until it's done or stopped.
/// The rotation's DPS from PoB's numbers for each step (`answers`, the
/// helper's for `steps`): the whole pack's when the rotation has one.
/// Nothing (0) when they don't read or the rotation can't be played out.
/// A rotation being played out for the helper's calculations: the
/// rotation, how it is played on the build, and its settled steps.
type Rotating = (
    pricer_core::rotation::Rotation,
    pricer_core::rotation::Played,
    Vec<pricer_core::rotation::StepAsk>,
);

fn rotation_dps(
    rotation: &pricer_core::rotation::Rotation,
    played: &pricer_core::rotation::Played,
    steps: &[pricer_core::rotation::StepAsk],
    answers: &Value,
) -> Result<f64, String> {
    use pricer_core::rotation::{StepAnswer, learn, simulate_rotation};
    let answers = serde_json::from_value::<Vec<StepAnswer>>(answers.clone())
        .map_err(|e| format!("Path of Building's rotation numbers couldn't be read: {e}"))?;
    let mut known = Vec::new();
    learn(&mut known, steps, answers);
    // Played out, it is an error rather than a 0 (the passive's numbers
    // still go back to the helper as 0): the caller keeps the build's own
    // rotation's reason to show instead of "deals no damage".
    simulate_rotation(rotation, played, &known).map(|r| headline_dps(rotation, &r))
}

/// The DPS a rotation is told by: the whole pack's when it has one.
fn headline_dps(
    rotation: &pricer_core::rotation::Rotation,
    result: &pricer_core::rotation::RotationResult,
) -> f64 {
    if rotation.pack() > 1 {
        result.pack_dps
    } else {
        result.dps
    }
}

/// What driver.lua's passives op says when the build's own rotation
/// worked out to 0 DPS (kept in step with it: the app swaps in the reason).
const NO_ROTATION_DAMAGE: &str = "the rotation deals no damage";

/// A slot's listings for the optimizer to buy rares from: each found
/// listing with its price in the request's currency (none: it couldn't be
/// put in it), and the search's page.
#[derive(Debug, Clone, Default)]
pub struct RareListings {
    pub listings: Vec<(pricer_core::trade::FetchResult, Option<f64>)>,
    pub url: String,
}

/// Why a slot's listings didn't come.
#[derive(Debug, Clone)]
pub struct RareSearchError {
    pub message: String,
    /// Only this search was held back (the app pacing itself under the
    /// site's limits, nothing sent): the next slot's may still go. Any
    /// other failure (no sign-in, a challenge page) stops the buying.
    pub again: bool,
}

/// What sends the optimizer's searches for rares (blocking: the search
/// waits for it, as PoB's helper waits for the answer).
/// It's given the slot's PoB query and the slot's budget (none: any
/// price), which the driver sends with each slot (a budget per slot:
/// Ches picks them on the window's inventory).
pub type RareSearch<'a> =
    dyn FnMut(&Value, Option<f64>) -> Result<RareListings, RareSearchError> + Send + 'a;

/// Puts each bought rare's listing on its move, by the ref the helper
/// knew it by (its place in `listings`). The ref goes then: it means
/// nothing to another helper, which the move may be handed to in a seed.
fn name_listings(
    moves: &mut [pricer_core::optimize::Move],
    listings: &[pricer_core::optimize::Bought],
) {
    for m in moves {
        if let Some(found) = m.trade_ref.take().and_then(|at| listings.get(at)) {
            m.listing = Some(Box::new(found.clone()));
        }
    }
}

/// The helper's answer to a slot's search: the listings' PoB texts, each
/// by its ref in `kept` (where the listing itself is kept, with its
/// search's page), or why there are none.
fn rare_listings(
    search: &mut RareSearch<'_>,
    query: &Value,
    budget: Option<f64>,
    kept: &mut Vec<pricer_core::optimize::Bought>,
) -> Value {
    match search(query, budget) {
        Ok(found) => {
            let list: Vec<Value> = found
                .listings
                .into_iter()
                .map(|(result, price)| {
                    let f = pricer_core::trader::Found::new(result);
                    let entry = json!({
                        // The site's id too: Ring 1's and Ring 2's searches
                        // can find the same listing (under two refs), and
                        // one listing can't be bought for both.
                        "ref": kept.len(), "id": f.result.id, "text": f.text,
                        "title": f.title(), "price": price,
                    });
                    kept.push(pricer_core::optimize::Bought {
                        result: f.result,
                        url: found.url.clone(),
                    });
                    entry
                })
                .collect();
            json!({ "ok": true, "listings": list })
        }
        Err(e) => json!({ "ok": false, "error": e.message, "again": e.again }),
    }
}

/// What a long search's worker says (see [`Calc::optimize_long`]).
#[cfg_attr(not(windows), allow(dead_code))]
pub enum LongEvent {
    /// Where it stands, every few seconds: its cursor (given back on a
    /// resume) and the calculations it ran this run.
    Tick { cursor: Value, tried: u64 },
    /// A polished try among its best ten, or its seed.
    Find(Box<pricer_core::long_search::Find>),
    /// One of [`pricer_core::long_search::LongAsk::rescore`] was tried
    /// (and told as a find before this, if it's any good still).
    TriedAgain(pricer_core::long_search::Combo),
}

/// The long search's hook: told each event; for a tick, true goes on.
pub type LongHook<'a> = dyn FnMut(LongEvent) -> bool + 'a;

pub struct OptimizeRun {
    pub events: Receiver<OptimizeEvent>,
    calc_dir: PathBuf,
}

impl OptimizeRun {
    /// Starts the search on the build at `build` (its plan included), for
    /// the skill named `skill` (empty: the build's own main skill).
    pub fn start(
        calc_dir: PathBuf,
        build: PathBuf,
        skill: String,
        ask: pricer_core::optimize::OptimizeRequest,
        mut trade: Option<Box<RareSearch<'static>>>,
        wake: impl Fn() + Send + 'static,
    ) -> OptimizeRun {
        let (tx, events) = channel();
        let dir = calc_dir.clone();
        let _ = std::fs::remove_file(stop_file(&calc_dir));
        let _ = std::fs::remove_file(skip_file(&calc_dir));
        std::thread::Builder::new()
            .name("pob-optimize".into())
            .spawn(move || {
                let cache = dir.parent().unwrap_or(&dir).to_owned();
                let result = (|| -> Result<pricer_core::optimize::OptimizeInfo> {
                    let pob = resolve(&cache)?;
                    let mut calc = Calc::start(&pob, &dir)?;
                    let loaded = calc.load(&build)?.clone();
                    let main = loaded.skill_named(&skill);
                    // Weapon set 2's skill, found by name in the build as
                    // loaded (the window keeps it by name, as the main one).
                    let mut ask = ask;
                    if let Some(sets) = ask.weapon_sets.as_mut() {
                        sets.main = Some(crate::optimize::set2_skill(&loaded, &sets.skill)?);
                    }
                    calc.optimize_with(
                        &ask,
                        main,
                        &mut |info| {
                            let _ = tx.send(OptimizeEvent::Progress(info));
                            wake();
                        },
                        trade.as_deref_mut(),
                    )
                })();
                let _ = tx.send(OptimizeEvent::Done(result.map_err(|e| format!("{e:#}"))));
                wake();
            })
            .expect("starting the pob-optimize thread");
        OptimizeRun { events, calc_dir }
    }

    /// Asks the search to stop: it answers with its best so far.
    pub fn stop(&self) {
        if let Err(e) = files::write_replacing(&stop_file(&self.calc_dir), "stop") {
            tracing::warn!(error = format!("{e:#}"), "asking the optimizer to stop");
        }
    }

    /// Asks the search to skip `phase` (the one the window shows running):
    /// it returns with what that phase found so far and goes on to the
    /// next, and doesn't try it again this search. Added to the file's
    /// list (an earlier skip stays skipped), rewritten whole rather than
    /// appended so the driver never reads half a line.
    pub fn skip(&self, phase: &str) {
        let path = skip_file(&self.calc_dir);
        let mut names: Vec<String> = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .filter(|l| !l.is_empty())
            .collect();
        if !names.iter().any(|n| n == phase) {
            names.push(phase.to_owned());
        }
        if let Err(e) = files::write_replacing(&path, &(names.join("\n") + "\n")) {
            tracing::warn!(
                error = format!("{e:#}"),
                phase,
                "asking the optimizer to skip"
            );
        }
    }
}

/// A search's result to compare with the build it was found on.
#[derive(Debug, Clone, PartialEq)]
pub struct CompareAsk {
    pub result: PlannerBuild,
    /// The skill the search went by (none: the one picked in the app), and
    /// weapon set 2's, when it searched both sets.
    pub skill: Option<String>,
    pub second: Option<String>,
}

/// Does what a search's result is asked for (`PlannerBuild`, `Compare`)
/// with a PoB of its own.
fn run_aside(job: &Job) -> Result<TraderAnswer> {
    // One at a time: each is another PoB in memory, and with the game open
    // there may be little to spare (Ches's PC had 2 GB free, 2026-12-18).
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let start = || resolve(job.cache_dir()).and_then(|dir| Calc::start(&dir, &job.calc_dir));
    match &job.trader {
        Some(TraderAsk::PlannerBuild(result)) => {
            result.send(start()?, None).map(TraderAnswer::Planner)
        }
        Some(TraderAsk::Compare(ask)) => {
            let rotations: Vec<(String, pricer_core::rotation::Rotation)> =
                rotation_choices(job.cache_dir(), &job.build)
                    .into_iter()
                    .filter_map(|c| {
                        let r = kept_rotation(job, Some(&c.name))?;
                        Some((c.name, r))
                    })
                    .collect();
            let skill = ask.skill.as_deref().or(Some(job.skill.as_str()));
            ask.result
                .compare(start()?, skill, ask.second.as_deref(), &rotations)
                .map(|c| TraderAnswer::Compared(Box::new(c)))
        }
        _ => bail!("not one for a helper of its own"),
    }
}

/// What the Trader asks the helper.
#[derive(Debug, Clone)]
pub enum TraderAsk {
    /// The build's slots and the stats a search can weigh, in a weapon set
    /// (none: the one the build has in use).
    Info {
        weapon_set: Option<u8>,
    },
    /// PoB's weighted search for a slot.
    Query {
        slot: String,
        options: SearchOptions,
    },
    /// PoB's uniques that help most in a slot (of these kinds, for a
    /// weapon slot; none: the kind worn), without the ones in `skip`.
    Uniques {
        slot: String,
        kinds: Vec<String>,
        skip: Vec<String>,
        options: SearchOptions,
    },
    /// PoB's scores for listings in a slot.
    Score {
        slot: String,
        items: Vec<String>,
        options: SearchOptions,
    },
    /// A listing put in the build, and the build saved.
    Equip {
        slot: String,
        item: String,
    },
    /// The passives within this many points, and what each gives (the
    /// Next passives window's).
    Passives {
        depth: u32,
        /// Each passive's skill rotation DPS too (Rank by "Skill rotation
        /// DPS", or node power by it): slower, one PoB pass per step.
        rotation: bool,
        /// With `rotation`: which of the build's kept rotations, by name
        /// (none, or a name it no longer has: the Skill rotation window's
        /// picked one).
        rotation_name: Option<String>,
        /// With `rotation`: which small passives' too (the list shows
        /// them, or the tree glows by it).
        small: SmallRotation,
    },
    /// The skill gem planner's numbers (the Skills window's support
    /// gems), for `group`'s skill (from 1), or the main skill.
    Gems {
        group: Option<u32>,
    },
    /// The skill gem planner's answer, its gems worked out again over the
    /// build's kept skill rotation (`Calc::rotate_gems`).
    GemsRotation(Box<GemsInfo>),
    /// PoB's sidebar (the Character window's).
    Sheet,
    /// PoB's Calcs tab (the Calcs window's).
    Calcs,
    /// The skill rotation worked out (the Skill rotation window's).
    Rotation(pricer_core::rotation::Rotation),
    /// PoB's Configuration tab (the Configuration window's).
    Config,
    /// PoB's Skills tab: socket groups, gems, every gem it knows.
    Skills,
    /// PoB's Items tab: slots, the build's items.
    Items,
    /// PoB's tooltip for one of the build's items (worn in `slot`).
    ItemTooltip {
        id: u32,
        slot: Option<String>,
    },
    /// PoB's unique database or base lists, found (`Calc::item_db`).
    ItemDb {
        kind: String,
        find: String,
        kind_of: Option<String>,
    },
    /// PoB's tooltip for an item not in the build.
    NewItemTooltip(NewItem),
    /// The mods PoB's "Add modifier..." offers for an item's text.
    ItemMods {
        item: String,
    },
    /// What PoB lets go in the item's sockets; `id` the build's item it
    /// is (its own sockets not counted against socketables' limits).
    ItemRunes {
        item: String,
        id: Option<u32>,
    },
    /// The item's text as PoB writes it again.
    RewriteItem {
        item: String,
    },
    /// What the item can be anointed with.
    ItemAnoints {
        item: String,
    },
    /// The item's text anointed with a notable (`None`: the anoint off).
    AnointItem {
        item: String,
        notable: Option<String>,
    },
    /// The item's text with one of those mods added.
    AddItemMod {
        item: String,
        source: String,
        id: String,
    },
    /// PoB's Notes tab.
    Notes,
    /// PoB's build code for the build (plan included).
    BuildCode,
    /// The build (plan included) written as a PoE2 Build Planner file to
    /// the game's folder, named `name` (default: the build's name).
    Planner {
        name: Option<String>,
    },
    /// A search's result written there; the build and its plan stay as
    /// they are.
    PlannerBuild(Box<PlannerBuild>),
    /// A search's result against the build it was found on.
    Compare(Box<CompareAsk>),
    /// PoB's passive tree: every node and link.
    Tree,
    /// What the build allocates.
    TreeAlloc,
    /// PoB's tooltip for a passive.
    NodeTooltip {
        id: u32,
        /// What it does to a skill rotation's DPS too, when the tree is
        /// ranked by one: its name ("": the Skill rotation window's pick).
        rotation: Option<String>,
    },
    /// A Configuration option set and kept (saved, or in the open plan).
    SetConfig(pricer_core::pob::Change),
    /// PoB's breakdown of a Calcs tab cell, by where it sits.
    CalcBreakdown {
        at: [u32; 4],
    },
    /// PoB's breakdown of a sidebar stat (by its key), for an actor.
    Breakdown {
        key: String,
        actor: Option<String>,
    },
    /// One change to the build in memory (a plan, until saved).
    Edit(pricer_core::pob::Change),
    Undo,
    Redo,
    /// The plan written to the build's file (`anyway`: over a file saved
    /// meanwhile).
    Save {
        anyway: bool,
    },
    /// The plan dropped: the build as its file has it.
    DropPlan,
    /// The goals and passive points the build has, for the optimizer.
    OptimizeFacts,
}

impl TraderAsk {
    /// Which window asked, for the log.
    pub fn what(&self) -> &'static str {
        match self {
            TraderAsk::Passives { .. } => "Next passives",
            TraderAsk::Gems { .. } | TraderAsk::GemsRotation(_) => "Support gems",
            TraderAsk::Sheet | TraderAsk::Breakdown { .. } => "Character",
            TraderAsk::Calcs | TraderAsk::CalcBreakdown { .. } => "Calcs",
            TraderAsk::Rotation(_) => "Skill rotation",
            TraderAsk::Config | TraderAsk::SetConfig(_) => "Configuration",
            TraderAsk::Skills => "Skills",
            TraderAsk::OptimizeFacts => "Optimizer",
            TraderAsk::Items
            | TraderAsk::ItemTooltip { .. }
            | TraderAsk::ItemDb { .. }
            | TraderAsk::NewItemTooltip(_)
            | TraderAsk::ItemMods { .. }
            | TraderAsk::ItemRunes { .. }
            | TraderAsk::RewriteItem { .. }
            | TraderAsk::ItemAnoints { .. }
            | TraderAsk::AnointItem { .. }
            | TraderAsk::AddItemMod { .. } => "Items",
            TraderAsk::Notes
            | TraderAsk::BuildCode
            | TraderAsk::Planner { .. }
            | TraderAsk::PlannerBuild(_) => "Build",
            TraderAsk::Compare(_) => "Compare with my build",
            TraderAsk::Tree | TraderAsk::TreeAlloc | TraderAsk::NodeTooltip { .. } => {
                "Passive tree"
            }
            TraderAsk::Edit(_)
            | TraderAsk::Undo
            | TraderAsk::Redo
            | TraderAsk::Save { .. }
            | TraderAsk::DropPlan => "the build's plan",
            _ => "Trader",
        }
    }
}

#[derive(Debug, Clone)]
pub enum TraderAnswer {
    Info(TraderInfo),
    Query(Value),
    Uniques(Vec<UniquePick>),
    Scores(Vec<Score>),
    Passives(PassivesInfo),
    Gems(GemsInfo),
    Sheet(SheetInfo),
    Breakdown(Breakdown),
    Calcs(CalcsInfo),
    Rotation(Box<pricer_core::rotation::RotationWorked>),
    Config(ConfigInfo),
    Skills(SkillsInfo),
    Items(ItemsInfo),
    ItemTooltip(Vec<String>),
    ItemDb(ItemDb),
    NewItemTooltip(Vec<String>),
    ItemMods(ItemMods),
    ItemRunes(ItemRunes),
    ItemAnoints(ItemAnoints),
    /// An item's text, as PoB writes it.
    ItemText(String),
    Notes(NotesInfo),
    BuildCode(String),
    /// The build written for the in-game planner: where, and what's in it.
    Planner(crate::planner::Sent),
    /// A search's result beside the build.
    Compared(Box<pricer_core::build_compare::BuildCompare>),
    Tree(Box<TreeLayout>),
    TreeAlloc(Box<TreeAlloc>),
    NodeTooltip(NodeTip),
    /// A Configuration option set: the build after it; the backup when
    /// it was saved (not when it joined an open plan).
    Configured {
        edited: Edited,
        backup: Option<PathBuf>,
    },
    /// Saved; the build's old text kept here.
    Equipped {
        backup: PathBuf,
    },
    /// An edit, undo or redo done: the build's facts after it.
    Edited(Edited),
    /// The plan saved; the build's old text kept here.
    Saved {
        backup: PathBuf,
    },
    /// The plan dropped: the build's facts as its file has them.
    Dropped(CalcBuild),
    Optimized(Box<pricer_core::optimize::OptimizeInfo>),
}

/// Starts the helper if needed and loads the job's build: its facts.
fn prepare(
    calc: &mut Option<Calc>,
    memo: &mut Memo,
    job: &Job,
    start: &dyn Fn(&Job) -> Result<Calc>,
) -> Result<CalcBuild, String> {
    let install = job.install();
    let modified = std::fs::metadata(&job.build)
        .and_then(|m| m.modified())
        .ok();
    if let (Some((path, at, bad_install, e)), Some(t)) = (memo.bad_build.as_ref(), modified)
        && *path == job.build
        && *at == t
        && *bad_install == install
    {
        return Err(e.clone());
    }
    let failed = &mut memo.failed_start;
    // The install setting, or the patches turned off, changed: the old
    // helper gives way.
    if calc
        .as_ref()
        .is_some_and(|c| c.install != install || c.patches_off != patches_off())
    {
        *calc = None;
    }
    if !calc.as_mut().is_some_and(Calc::alive) {
        *calc = None;
        if let Some((dir, at, e)) = failed.as_ref()
            && *dir == install
            && at.elapsed() < RETRY_AFTER
        {
            return Err(e.clone());
        }
        let started = start(job);
        match started {
            Ok(mut c) => {
                c.install = install.clone();
                tracing::info!("Path of Building's calculations are ready");
                *calc = Some(c);
                *failed = None;
            }
            Err(e) => {
                let e = format!("{e:#}");
                *failed = Some((install.clone(), std::time::Instant::now(), e.clone()));
                return Err(e);
            }
        }
    }
    let Some(c) = calc.as_mut() else {
        return Err("no helper".to_owned());
    };
    let build = match c.load(&job.build) {
        Ok(b) => b.clone(),
        Err(e) => {
            let e = format!("{e:#}");
            if !c.alive() {
                *calc = None;
                // The build stopped PoB (too long, or worse): not tried
                // again until it's saved again.
                if let Some(t) = modified {
                    memo.bad_build = Some((job.build.clone(), t, install.clone(), e.clone()));
                }
            }
            return Err(e);
        }
    };
    Ok(build)
}

/// Puts the helper in a job that ends with this program: the job's handle
/// is ours alone and closes when we exit, killing what's in it.
#[cfg(windows)]
pub(crate) fn bind_to_us(child: &Child) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::AssignProcessToJobObject;
    let job = our_job().context("no job object")?;
    // SAFETY: both handles are valid: the job's is kept for the program's
    // life, the child's is owned by `child` for the duration of the call.
    unsafe { AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())) }
        .context("assigning the helper to the job")
}

/// Elsewhere the helper ends when its standard input does: when this
/// program ends, and the pipe with it.
#[cfg(not(windows))]
fn bind_to_us(_child: &Child) -> Result<()> {
    Ok(())
}

/// The program's one kill-on-close job, made on first use.
#[cfg(windows)]
fn our_job() -> Option<windows::Win32::Foundation::HANDLE> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    static JOB: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    let job = JOB.get_or_init(|| {
        // SAFETY: plain Win32 calls; the info struct outlives the call and
        // its size is passed. The handle is kept (never closed) for the
        // life of the program, as the job's kill-on-close needs.
        unsafe {
            let job = CreateJobObjectW(None, windows::core::PCWSTR::null()).ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of_val(&info) as u32,
            )
            .ok()?;
            Some(job.0 as usize)
        }
    });
    job.map(|j| HANDLE(j as *mut std::ffi::c_void))
}

/// The program to run as the helper: this one (its `pob-calc` mode). A
/// test binary isn't the program: tests use the one built beside it
/// (`cargo build` first).
pub(crate) fn helper_exe() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("finding poe2-pricer")?;
    if cfg!(test) {
        let name = format!("poe2-pricer{}", std::env::consts::EXE_SUFFIX);
        let built = exe
            .parent()
            .and_then(Path::parent)
            .map(|d| d.join(name))
            .context("no target folder")?;
        return Ok(built);
    }
    Ok(exe)
}

/// A path as PoB's Lua wants it: no `\\?\` prefix, forward slashes.
fn plain(path: &Path) -> String {
    let s = path.to_string_lossy();
    let s = match s.strip_prefix(r"\\?\UNC\") {
        // A network share: \\server\share.
        Some(share) => format!(r"\\{share}"),
        None => s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned(),
    };
    s.replace('\\', "/")
}

/// A pipe's lines, a bad byte or a stray `\r` no reason to stop reading.
fn lossy_lines(pipe: impl std::io::Read) -> impl Iterator<Item = String> {
    let mut reader = BufReader::new(pipe);
    std::iter::from_fn(move || {
        let mut buf = Vec::new();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => None,
            Ok(_) => {
                while buf.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
                    buf.pop();
                }
                Some(String::from_utf8_lossy(&buf).into_owned())
            }
        }
    })
}

fn short(s: &str) -> String {
    s.chars().take(200).collect()
}

#[cfg(test)]
mod tests;
