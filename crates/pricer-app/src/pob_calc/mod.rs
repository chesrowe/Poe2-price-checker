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
        // Not a part of `ask`: a long search's file is named by its set-up,
        // and a socket added to a gem would start another search.
        if let Some((build, _)) = &self.loaded {
            request["gem_sockets"] = json!(crate::gem_sockets::of(&self.calc_dir, build));
        }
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

/// The helper, run on a thread of its own for the overlay: the newest job
/// waiting is done (older ones a newer panel replaced are dropped), and
/// each answer is sent back with its panel's id.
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

impl Service {
    /// `wake` is called after each answer (to repaint the panel).
    pub fn new(wake: impl Fn() + Send + 'static) -> Service {
        let (jobs, rx) = channel::<Job>();
        let (tx, answers) = channel();
        let (trader_tx, trader_answers) = channel();
        let plan_open = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let planned = Arc::clone(&plan_open);
        let wake: Arc<Wake> = Arc::new(Mutex::new(Box::new(wake)));
        std::thread::Builder::new()
            .name("pob-calc".into())
            .spawn(move || {
                let mut calc: Option<Calc> = None;
                let mut memo = Memo::default();
                while let Ok(first) = rx.recv() {
                    let mut waiting = vec![first];
                    waiting.extend(rx.try_iter());
                    for job in newest_of_each(waiting) {
                        let start = |job: &Job| {
                            resolve(job.cache_dir()).and_then(|dir| Calc::start(&dir, &job.calc_dir))
                        };
                        // On a thread of their own: they start a PoB of
                        // their own, and with a rotation or two take half a
                        // minute that every other window would wait out.
                        if let Some(TraderAsk::PlannerBuild(_) | TraderAsk::Compare(_)) =
                            &job.trader
                        {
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
                        if let Some(ask) = &job.trader {
                            let result = run_trader(&mut calc, &mut memo, &job, ask, &start);
                            planned.store(
                                calc.as_ref().is_some_and(|c| c.edits().unsaved),
                                std::sync::atomic::Ordering::Relaxed,
                            );
                            if let Err(e) = &result {
                                tracing::warn!(error = %e, ask = ask.what(), "Path of Building's calculation");
                            }
                            if trader_tx.send((job.id, result)).is_err() {
                                return;
                            }
                            wake_all(&wake);
                            continue;
                        }
                        let result = run(&mut calc, &mut memo, &job, &|job: &Job| {
                            resolve(job.cache_dir()).and_then(|dir| Calc::start(&dir, &job.calc_dir))
                        });
                        if let Err(e) = &result {
                            tracing::warn!(error = %e, "Path of Building's calculation");
                        }
                        planned.store(
                            calc.as_ref().is_some_and(|c| c.edits().unsaved),
                            std::sync::atomic::Ordering::Relaxed,
                        );
                        if job.item.is_some() {
                            if tx.send((job.id, result)).is_err() {
                                return;
                            }
                            wake_all(&wake);
                        }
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
mod tests {
    use super::*;

    /// The driver and every patch compile with the LuaJIT built into the
    /// app. Only the ignored tests (PoB's source needed) ran the driver,
    /// so a driver Lua refuses to load reached main unseen on 2026-12-19:
    /// the long search (PR 147) and the radius jewels (PR 157), merged
    /// one after the other, took `ops.optimize` past Lua's 200 locals a
    /// function ("function at line ... has more than 200 local
    /// variables"), and every PoB window and command stopped at "Path of
    /// Building didn't start". Compiling isn't running: nothing of PoB's
    /// is needed, so this runs everywhere.
    #[test]
    fn the_driver_and_its_patches_compile() {
        let lua = mlua::Lua::new();
        lua.load(DRIVER)
            .set_name("=poe2-pricer-driver")
            .into_function()
            .unwrap_or_else(|e| panic!("the driver doesn't compile: {e}"));
        lua.load(TREE_SEARCH)
            .set_name("=poe2-pricer-trees")
            .into_function()
            .unwrap_or_else(|e| panic!("the tree search doesn't compile: {e}"));
        for (name, source) in PATCHES {
            lua.load(*source)
                .set_name(format!("={name}"))
                .into_function()
                .unwrap_or_else(|e| panic!("patch {name} doesn't compile: {e}"));
        }
    }

    /// A made-up tree for [`TREE_SEARCH`], and what's asked of it. The
    /// class starts at 1; the build has 2, 3 and 4 (a way out ending in 4,
    /// worth little). Off 2: a bare way of seven (11 to 17) to a rich
    /// passive, 18, past the optimizer's own reach. Off 1: 21, then 22;
    /// neither worth anything alone, much together. 31, off 4, is a
    /// keystone.
    const SMALL_TREE: &str = r#"
        local M = ...
        local joined = {
            {1, 2}, {2, 3}, {3, 4}, {2, 11}, {11, 12}, {12, 13}, {13, 14}, {14, 15}, {15, 16},
            {16, 17}, {17, 18}, {1, 21}, {21, 22}, {4, 31},
        }
        local links = {}
        for _, j in ipairs(joined) do
            for i = 1, 2 do
                links[j[i]] = links[j[i]] or {}
                table.insert(links[j[i]], j[3 - i])
            end
        end
        local seed = 1
        function searcher(o)
            local g = {
                links = links, global = { [31] = true }, named = { [4] = true, [18] = true, [22] = true },
                flex = {}, roots = { 1 }, start = { [2] = 0, [3] = 0, [4] = 0 }, fixed = {}, free = {},
                points = 0, respec = 0, modes = { 0 }, cap = 24,
                rand = function()
                    seed = (seed * 48271) % 2147483647
                    return (seed - 1) / 2147483646
                end,
            }
            for k, v in pairs(o) do g[k] = v end
            return M.new(g)
        end
        function measured(o)
            local m = {
                base = { [2] = 0, [3] = 0, [4] = 0 },
                worth = { [0] = { [4] = 0.01, [18] = 0.5 }, {}, {} }, pairs = {}, moves = {}, slack = {},
            }
            for k, v in pairs(o) do m[k] = v end
            return m
        end
        function ids(tree)
            local l = {}
            for id, set in pairs(tree) do l[#l + 1] = set == 0 and tostring(id) or id .. "/" .. set end
            table.sort(l)
            return table.concat(l, " ")
        end
    "#;

    fn small_tree(check: &str) {
        let lua = mlua::Lua::new();
        let module: mlua::Table = lua.load(TREE_SEARCH).eval().unwrap();
        lua.load(SMALL_TREE).call::<()>(module).unwrap();
        lua.load(check)
            .exec()
            .unwrap_or_else(|e| panic!("{check}\n{e}"));
    }

    /// Every pair of different uniques in the two ring slots is tried, once,
    /// whichever way round (rings are alike), whatever order the options
    /// come in. They come best first since 2026-12-20, and until 2026-12-24
    /// a pair whose better ring was later in the alphabet was refused both
    /// ways round: about half of all pairs never tried. One way round alone
    /// in the list (each slot has its own budget, and what a slot wears
    /// already isn't an option there) is tried as it is.
    /// The Trader's scores ask, after each listing, whether the skill
    /// rotation could be worked out with it: one that couldn't used to put
    /// every listing after it down as bad too (found in the audit of
    /// 2026-12-24). The function is run alone, cut out of the driver, with
    /// stand-ins for PoB: a real listing PoB chokes on is hard to come by.
    #[test]
    fn one_listing_the_rotation_fails_on_spoils_no_other() {
        let from = DRIVER.find("local function with_rotation_dps(").unwrap();
        let to = DRIVER
            .find("-- PoB's weighted search for a slot, as its")
            .unwrap();
        let check = r#"
            local broken = false
            make_rotation_dps = function()
                return function(override)
                    if broken or (override and override.bad) then error("it broke", 0) end
                    return 100
                end
            end
            local tab = {}
            function tab:GetMiscCalculator() return function() return {} end, {} end
            local req = { rotation_steps = { {} } }
            local calc, _, raise = rotation_calculator({ calcsTab = tab }, req)
            calc({ bad = true })
            assert(not pcall(raise), "the bad listing says why")
            assert(calc({}).RotationDPS == 100)
            local ok, err = pcall(raise)
            assert(ok, "the next listing is fine, but: " .. tostring(err))
            -- The build's own rotation failing: no listing can be scored.
            broken = true
            _, _, raise = rotation_calculator({ calcsTab = tab }, req)
            assert(not pcall(raise) and not pcall(raise))
        "#;
        let lua = mlua::Lua::new();
        lua.load(format!(
            "local ROTATION_STAT = 'RotationDPS'\nlocal make_rotation_dps\n{}\n{check}",
            &DRIVER[from..to]
        ))
        .exec()
        .unwrap();
    }

    #[test]
    fn the_long_search_tries_every_pair_of_rings_once() {
        let lua = mlua::Lua::new();
        let module: mlua::Table = lua.load(COMBOS).eval().unwrap();
        let check = r#"
            local M = ...
            local function pool_of(list)
                local pool = {}
                for i, o in ipairs(list) do
                    pool[i] = { slot = { name = o[1], jewelry = true }, u = { name = o[2] } }
                end
                return pool
            end
            local function tried(list, k, worn)
                local pool, idx, seen = pool_of(list), {}, {}
                for i = 1, k do idx[i] = i end
                repeat
                    if M.valid(pool, idx, worn or {}, false) then
                        local names = {}
                        for _, i in ipairs(idx) do names[#names + 1] = pool[i].u.name end
                        table.sort(names)
                        local key = table.concat(names, "+")
                        assert(not seen[key], "twice: " .. key)
                        seen[key] = true
                    end
                until not M.next_index(idx, #pool)
                local keys = {}
                for key in pairs(seen) do keys[#keys + 1] = key end
                table.sort(keys)
                assert(M.count(pool, k, worn or {}, false) == #keys)
                return table.concat(keys, " ")
            end
            local function is(got, want) assert(got == want, "tried '" .. got .. "', not '" .. want .. "'") end
            -- Best first: C, then A, then B.
            local best_first = {
                { "Ring 1", "C" }, { "Ring 2", "C" }, { "Ring 1", "A" },
                { "Ring 2", "A" }, { "Ring 1", "B" }, { "Ring 2", "B" },
            }
            is(tried(best_first, 2), "A+B A+C B+C")
            is(tried({
                { "Ring 1", "A" }, { "Ring 2", "A" }, { "Ring 1", "B" },
                { "Ring 2", "B" }, { "Ring 1", "C" }, { "Ring 2", "C" },
            }, 2), "A+B A+C B+C")
            -- With another slot's unique in it as well.
            local with_belt = { { "Belt", "X" } }
            for _, o in ipairs(best_first) do with_belt[#with_belt + 1] = o end
            is(tried(with_belt, 3), "A+B+X A+C+X B+C+X")
            -- B only fits Ring 1, A only Ring 2: that way round, then.
            is(tried({ { "Ring 1", "B" }, { "Ring 2", "A" } }, 2), "A+B")
            is(tried({ { "Ring 2", "A" }, { "Ring 1", "B" } }, 2), "A+B")
            -- Never the same unique in both, nor one worn elsewhere.
            is(tried({ { "Ring 1", "A" }, { "Ring 2", "A" } }, 2), "")
            is(tried({ { "Ring 1", "A" }, { "Belt", "X" } }, 2, { ["Ring 2"] = "A" }), "")
            -- A third ring slot: every three once.
            local three = {}
            for _, name in ipairs({ "C", "A", "B" }) do
                for n = 1, 3 do three[#three + 1] = { "Ring " .. n, name } end
            end
            is(tried(three, 3), "A+B+C")
        "#;
        lua.load(check)
            .call::<()>(module)
            .unwrap_or_else(|e| panic!("{e}"));
    }

    /// What the optimizer's own passive search can't do: give up what the
    /// build has for something eight passives away.
    #[test]
    fn the_tree_search_gives_up_a_branch_for_one_further_off() {
        small_tree(
            r#"
            local s = searcher({ points = 6, respec = 2 })
            local list = s:propose(measured({}), { [2] = 0, [3] = 0, [4] = 0 }, 300, 5)
            assert(ids(list[1].tree) == "11 12 13 14 15 16 17 18 2", ids(list[1].tree))
            assert(s:valid(list[1].tree))
            -- One refund fewer doesn't reach it, and the search knows.
            local short = searcher({ points = 6, respec = 1 })
            for _, e in ipairs(short:propose(measured({}), { [2] = 0, [3] = 0, [4] = 0 }, 300, 5)) do
                assert(not e.tree[18] and short:valid(e.tree), ids(e.tree))
            end
        "#,
        );
    }

    /// Two passives worth nothing alone, much together, are found as a
    /// pair; without the pair known they aren't taken.
    #[test]
    fn the_tree_search_takes_passives_that_pay_off_together() {
        small_tree(
            r#"
            local start = { [2] = 0, [3] = 0, [4] = 0 }
            local s = searcher({ points = 2 })
            local list = s:propose(measured({ pairs = { { a = 21, b = 22, extra = 0.3 } } }), start, 300, 5)
            assert(ids(list[1].tree) == "2 21 22 3 4", ids(list[1].tree))
            assert(math.abs(list[1].guess - 0.3) < 1e-9, list[1].guess)
            assert(ids(searcher({ points = 2 }):propose(measured({}), start, 300, 5)[1].tree) == "2 3 4")
        "#,
        );
    }

    /// The rules a tree must keep: a passive that must stay is never torn
    /// out, nor the way to it; no more points or refunds than allowed; a
    /// shared passive never hangs from a weapon set's; a keystone is never
    /// one set's; the two sets' passives share points.
    #[test]
    fn the_tree_search_keeps_the_games_rules() {
        small_tree(
            r#"
            local s = searcher({ points = 6, respec = 3, fixed = { [4] = true } })
            assert(s:without({ [2] = 0, [3] = 0, [4] = 0 }, 3) == nil)
            for _, e in ipairs(s:propose(measured({}), { [2] = 0, [3] = 0, [4] = 0 }, 300, 5)) do
                assert(e.tree[4] and e.tree[3] and e.tree[2], ids(e.tree))
            end
            local function refused(o, tree)
                assert(not searcher(o):valid(tree), ids(tree))
            end
            local all = { points = 9, respec = 9, modes = { 0, 1, 2 } }
            refused(all, { [3] = 0, [4] = 0 })
            refused({ points = 0 }, { [2] = 0, [3] = 0, [4] = 0, [11] = 0 })
            refused({ points = 0 }, { [2] = 0, [3] = 0 })
            refused(all, { [2] = 0, [3] = 1, [4] = 0 })
            refused(all, { [2] = 0, [3] = 1, [4] = 2 })
            refused(all, { [2] = 0, [3] = 0, [4] = 0, [31] = 1 })
            refused({ points = 9, respec = 9, cap = 1 }, { [2] = 0, [3] = 1, [4] = 1 })
            local both = searcher(all)
            assert(both:valid({ [2] = 0, [3] = 1, [4] = 1, [11] = 2 }))
            assert(both:used({ [2] = 0, [3] = 1, [4] = 1, [11] = 2 }) == 3)
        "#,
        );
    }

    /// A tree that breaks a guard by the sums is guessed worse, not put
    /// first; and what PoB says of the trees tried brings an overshooting
    /// worth down.
    #[test]
    fn the_tree_search_heeds_the_guards_and_learns_from_misses() {
        small_tree(
            r#"
            local start = { [2] = 0, [3] = 0, [4] = 0 }
            local far = { [2] = 0, [3] = 0, [4] = 0 }
            for id = 11, 18 do far[id] = 0 end
            local s = searcher({ points = 8 })
            local m = measured({ slack = { 0 }, moves = { [18] = { -2 } } })
            assert(s:guess(m, far) < 0, s:guess(m, far))
            m = measured({ slack = { 3 }, moves = { [18] = { -2 } } })
            assert(math.abs(s:guess(m, far) - 0.5) < 1e-9)
            -- PoB made it 10%, not 50%.
            s:learn(m, { { tree = far, gain = 0.1, slack = { 1 } } })
            assert(math.abs(s:guess(m, far) - 0.1) < 0.05, s:guess(m, far))
            -- What new attribute passives gave is no credit to the rest:
            -- 18 still costs 0.2 when PoB has 0.8 with 1.0 of it theirs
            -- (counted in, the next trees came out short of dexterity).
            m = measured({ slack = { 0 }, moves = { [18] = { -0.2 } } })
            s:learn(m, { { tree = far, slack = { 0.8 }, given = { 1.0 } } })
            assert(math.abs(m.moves[18][1] + 0.2) < 1e-9, m.moves[18][1])
            s:learn(m, { { tree = far, slack = { 0.8 } } })
            assert(m.moves[18][1] > 0, m.moves[18][1])
        "#,
        );
    }

    /// The rows a tree is told in: what's refunded, then each step to a
    /// passive worth naming with what's picked up on the way.
    #[test]
    fn a_searched_tree_is_told_in_steps() {
        small_tree(
            r#"
            local tree = { [2] = 0, [21] = 0, [22] = 0 }
            for id = 11, 18 do tree[id] = 0 end
            local refunds, rows = searcher({ points = 8, respec = 2 }):rows(tree)
            assert(table.concat(refunds, " ") == "3 4")
            assert(#rows == 2 and rows[1].id == 22 and #rows[1].ids == 2, #rows)
            assert(rows[2].id == 18 and #rows[2].ids == 8)
        "#,
        );
    }

    /// A plan kept from an earlier run holds the due import back, though
    /// the helper hasn't loaded the build yet (nothing is open in it).
    /// Before, only a plan open in the helper did: just after a restart
    /// the due import went in under the plan. Seventh audit, finding 1.
    #[test]
    fn a_kept_plan_holds_the_due_import_back_before_the_build_is_loaded() {
        let cache = tempfile::tempdir().unwrap();
        let build = cache.path().join("Poison Shadow.xml");
        std::fs::write(&build, "<PathOfBuilding2/>").unwrap();
        assert!(!import_waits(false, cache.path(), Some(&build)));
        let plan = plan_file(cache.path(), &build);
        std::fs::create_dir_all(plan.parent().unwrap()).unwrap();
        std::fs::write(&plan, "<PathOfBuilding2/>").unwrap();
        assert!(import_waits(false, cache.path(), Some(&build)));
        assert!(import_waits(true, cache.path(), None));
        assert!(!import_waits(false, cache.path(), None));
    }

    #[test]
    fn the_panels_and_the_crafts_newest_jobs_are_both_kept() {
        let job = |id| Job {
            id,
            calc_dir: PathBuf::new(),
            build: PathBuf::new(),
            item: Some(String::new()),
            trader: None,
            skill: String::new(),
        };
        let kept = newest_of_each(vec![job(1), job(CRAFT | 1), job(2), job(CRAFT | 2)]);
        let ids: Vec<u64> = kept.iter().map(|j| j.id).collect();
        assert_eq!(ids, [2, CRAFT | 2]);
        let kept = newest_of_each(vec![job(CRAFT | 3), job(4)]);
        let ids: Vec<u64> = kept.iter().map(|j| j.id).collect();
        assert_eq!(ids, [CRAFT | 3, 4]);
        // The Trader's are all kept: each is a slot's, or a step of one.
        let kept = newest_of_each(vec![job(TRADER | 1), job(5), job(TRADER | 2), job(6)]);
        let ids: Vec<u64> = kept.iter().map(|j| j.id).collect();
        assert_eq!(ids, [TRADER | 1, TRADER | 2, 6]);
        // But the passives worked out for a build changed since.
        let passives = |id: u64| Job {
            trader: Some(TraderAsk::Passives {
                depth: 5,
                rotation: false,
                rotation_name: None,
                small: SmallRotation::No,
            }),
            ..job(TRADER | id)
        };
        let kept = newest_of_each(vec![passives(1), job(TRADER | 2), passives(3)]);
        let ids: Vec<u64> = kept.iter().map(|j| j.id).collect();
        assert_eq!(ids, [TRADER | 2, TRADER | 3]);
    }

    #[test]
    fn paths_reach_lua_plainly() {
        assert_eq!(
            plain(Path::new(r"\\?\C:\Users\x\cache\pob-calc")),
            "C:/Users/x/cache/pob-calc"
        );
        assert_eq!(plain(Path::new(r"D:\a b\c.xml")), "D:/a b/c.xml");
        assert_eq!(
            plain(Path::new(r"\\?\UNC\server\share\cache")),
            "//server/share/cache"
        );
    }

    #[test]
    fn a_bad_byte_doesn_t_stop_the_reading() {
        let pipe: &[u8] = b"{\"ok\":true}\r\nname \xff\xfe here\nlast";
        let lines: Vec<String> = lossy_lines(pipe).collect();
        assert_eq!(
            lines,
            ["{\"ok\":true}", "name \u{fffd}\u{fffd} here", "last"]
        );
    }

    #[test]
    fn a_pob_named_needs_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().to_str().unwrap();
        assert!(
            find(d)
                .unwrap_err()
                .to_string()
                .contains("no Path of Building")
        );
        std::fs::write(dir.path().join("Launch.lua"), "").unwrap();
        assert_eq!(find(d).unwrap(), dir.path());
    }

    #[test]
    fn a_copy_of_pobs_source_runs_from_its_src_folder() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("Launch.lua"), "").unwrap();
        assert_eq!(find(dir.path().to_str().unwrap()).unwrap(), src);
    }

    /// A job of the cache folder `dir`, which has a copy of PoB of its own
    /// ([`resolve`] finds it there).
    fn job(id: u64, dir: &Path, item: bool) -> Job {
        crate::pob_copy::stand_in(dir, "0.1.0");
        Job {
            id,
            calc_dir: dir.join("calc"),
            build: dir.join("b.xml"),
            item: item.then(|| "Rarity: Rare".to_owned()),
            trader: None,
            skill: String::new(),
        }
    }

    #[test]
    fn a_failed_start_is_remembered_not_tried_again_in_a_loop() {
        let dir = tempfile::tempdir().unwrap();
        let starts = std::cell::Cell::new(0);
        let start = |_: &Job| -> Result<Calc> {
            starts.set(starts.get() + 1);
            bail!("no Path of Building here")
        };
        let (mut calc, mut memo) = (None, Memo::default());
        let first = run(&mut calc, &mut memo, &job(1, dir.path(), true), &start);
        assert_eq!(first.unwrap_err(), "no Path of Building here");
        let again = run(&mut calc, &mut memo, &job(2, dir.path(), true), &start);
        assert_eq!(again.unwrap_err(), "no Path of Building here");
        assert_eq!(starts.get(), 1);
        // Another install folder is tried at once.
        let other = tempfile::tempdir().unwrap();
        let _ = run(&mut calc, &mut memo, &job(3, other.path(), true), &start);
        assert_eq!(starts.get(), 2);
        // And the same one again, once the wait is over.
        if let Some((_, at, _)) = memo.failed_start.as_mut() {
            *at = at.checked_sub(RETRY_AFTER).unwrap_or(*at);
        }
        let _ = run(&mut calc, &mut memo, &job(4, other.path(), true), &start);
        assert_eq!(starts.get(), 3);
    }

    /// A "helper" that is gone at once: every request to it fails and
    /// leaves it dead, as a build that stops PoB would.
    fn dead_helper(install: &Path) -> Calc {
        let mut command = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/c", "exit 0"]);
            c
        } else {
            Command::new("true")
        };
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        let mut child = command.spawn().unwrap();
        let stdin = child.stdin.take().unwrap();
        let _ = child.wait();
        let (_, lines) = channel();
        Calc {
            child,
            stdin,
            lines,
            printed: Arc::default(),
            stopped: false,
            install: install.to_string_lossy().into_owned(),
            loaded: None,
            build: None,
            calc_dir: install.to_owned(),
            pob_dir: install.to_owned(),
            edits: Edits::default(),
            patches_off: String::new(),
            scratch: false,
            settled: None,
        }
    }

    #[test]
    fn a_build_that_stops_pob_is_not_loaded_again_until_saved() {
        let dir = tempfile::tempdir().unwrap();
        let j = job(1, dir.path(), true);
        std::fs::write(&j.build, "<PathOfBuilding2/>").unwrap();
        let starts = std::cell::Cell::new(0);
        let start = |job: &Job| -> Result<Calc> {
            starts.set(starts.get() + 1);
            Ok(dead_helper(&resolve(job.cache_dir()).unwrap()))
        };
        let mut memo = Memo::default();
        let mut calc = None;
        // The helper started dies on the load.
        assert!(run(&mut calc, &mut memo, &j, &start).is_err());
        assert_eq!(starts.get(), 1);
        assert!(calc.is_none());
        // Unchanged: answered from memory, no new helper.
        assert!(run(&mut calc, &mut memo, &job(2, dir.path(), true), &start).is_err());
        assert_eq!(starts.get(), 1);
        // The file saved again, same install: tried again.
        let later = SystemTime::now() + Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&j.build)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert!(run(&mut calc, &mut memo, &job(3, dir.path(), true), &start).is_err());
        assert_eq!(starts.get(), 2);
        // Remembered again, unchanged since: not tried.
        assert!(run(&mut calc, &mut memo, &job(4, dir.path(), true), &start).is_err());
        assert_eq!(starts.get(), 2);
        // Another install: tried, without the file changing.
        let other = tempfile::tempdir().unwrap();
        let mut moved = job(5, other.path(), true);
        moved.build = j.build.clone();
        let _ = run(&mut calc, &mut memo, &moved, &start);
        assert_eq!(starts.get(), 3);
    }

    #[cfg(windows)]
    #[test]
    fn a_helper_is_bound_to_the_app() {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::IsProcessInJob;
        let mut child = Command::new("cmd")
            .args(["/c", "ping -n 5 127.0.0.1 >nul"])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
        bind_to_us(&child).unwrap();
        let mut inside = windows::core::BOOL(0);
        // SAFETY: the child's handle is valid while `child` lives.
        // In our job, not just any (a test runner may run in one).
        let job = our_job().unwrap();
        unsafe { IsProcessInJob(HANDLE(child.as_raw_handle()), Some(job), &mut inside) }.unwrap();
        let _ = child.kill();
        let _ = child.wait();
        assert!(inside.as_bool());
    }

    #[test]
    fn the_service_answers_each_panel_and_wakes_it() {
        let (wake_tx, wake_rx) = channel();
        let service = Service::new(move || {
            let _ = wake_tx.send(());
        });
        let none = tempfile::tempdir().unwrap();
        let no_copy = |id, item| {
            let j = job(id, none.path(), item);
            std::fs::remove_dir_all(crate::pob_copy::copies_dir(none.path())).unwrap();
            j
        };
        service.ask(no_copy(7, true));
        let (id, answer) = service
            .answers
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert_eq!(id, 7);
        assert!(answer.unwrap_err().contains("hasn't finished setting up"));
        assert!(wake_rx.recv_timeout(Duration::from_secs(5)).is_ok());
        // A warm-up (no item) sends nothing back.
        service.ask(no_copy(9, false));
        assert!(
            service
                .answers
                .recv_timeout(Duration::from_millis(300))
                .is_err()
        );
    }

    /// A slot's listings go to the helper as PoB texts by ref (and the
    /// site's id), each kept for the move that picks it; a failure says
    /// whether only this slot went without.
    #[test]
    fn listings_go_to_the_helper_by_ref_and_are_kept_for_the_moves() {
        let result: pricer_core::trade::FetchResult = serde_json::from_value(json!({
            "id": "abc",
            "listing": { "account": { "name": "Seller" },
                         "price": { "amount": 3, "currency": "exalted" } },
            "item": { "name": "Gale Bite", "typeLine": "Engraved Knife", "rarity": "Rare",
                      "explicitMods": ["40% increased Physical Damage"] },
        }))
        .unwrap();
        let mut kept = vec![pricer_core::optimize::Bought {
            result: result.clone(),
            url: "earlier".into(),
        }];
        let mut search = |_: &Value, budget: Option<f64>| {
            // The slot's budget is handed on to the search.
            assert_eq!(budget, Some(12.0));
            Ok(RareListings {
                listings: vec![(result.clone(), Some(3.0)), (result.clone(), None)],
                url: "https://example.invalid/s".into(),
            })
        };
        let v = rare_listings(&mut search, &json!({}), Some(12.0), &mut kept);
        assert_eq!(v["ok"], true);
        let list = v["listings"].as_array().unwrap();
        // Refs follow the ones kept before (a run gives several slots').
        assert_eq!(list[0]["ref"], 1);
        assert_eq!(list[1]["ref"], 2);
        assert_eq!(list[0]["id"], "abc");
        assert_eq!(list[0]["price"], 3.0);
        assert!(list[1]["price"].is_null());
        assert_eq!(list[0]["title"], "Gale Bite, Engraved Knife");
        let text = list[0]["text"].as_str().unwrap();
        assert!(
            text.starts_with("Rarity: RARE\nGale Bite\nEngraved Knife"),
            "{text}"
        );
        assert!(text.contains("40% increased Physical Damage"), "{text}");
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[2].url, "https://example.invalid/s");
        let mut held = |_: &Value, _: Option<f64>| {
            Err(RareSearchError {
                message: "rate limited, try again in 30s".into(),
                again: true,
            })
        };
        let v = rare_listings(&mut held, &json!({}), None, &mut kept);
        assert_eq!(v["ok"], false);
        assert_eq!(v["again"], true);
        assert_eq!(v["error"], "rate limited, try again in 30s");
        assert_eq!(kept.len(), 3);
    }

    /// Both weapon sets searched together (Ches, 2026-12-19: set 1 for
    /// mapping, set 2 for single target), on a clone of PoB's source: each
    /// set is worked out and reported, the weapon set point rule holds
    /// (each set at most its cap; a set 1 passive and a set 2 one share a
    /// point), the changes put in as edits give set 1's numbers, and the
    /// build is left as it was. Run by hand (`cargo build`, then
    /// `--ignored`, with `POE2_PRICER_POB_DIR`).
    /// A respec's rows each say what they're worth in the finished plan
    /// (Ches, 2026-12-20: a Poison Duration path shown at +84% after
    /// refunds was worth under 1% in the plan). On a build whose points
    /// are all spent (the fixture has 113 spare, so it never swaps).
    #[test]
    #[ignore]
    fn audit_a_respecs_rows_say_their_worth_in_the_plan() {
        use pricer_core::optimize::OptimizeRequest;
        let (mut calc, b, _cache) = audit_calc();
        let main = b.skill_named("Viper Strike");
        let ask = OptimizeRequest {
            goal: "PoisonDPS".into(),
            gems: false,
            items: false,
            rares: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            points: 0,
            respec: 6,
            ..OptimizeRequest::default()
        };
        let info = calc.optimize(&ask, main, &mut |_| {}).unwrap();
        for m in &info.moves {
            println!("{:<8} {:<50} {:>8} {:?}", m.kind, m.text, m.gain, m.net);
        }
        assert!(
            info.moves
                .iter()
                .any(|m| matches!(m.change, pricer_core::pob::Change::Dealloc { .. })),
            "the respec swapped nothing"
        );
        assert!(
            info.moves
                .iter()
                .filter(|m| matches!(
                    m.change,
                    pricer_core::pob::Change::Dealloc { .. }
                        | pricer_core::pob::Change::Alloc { .. }
                ))
                .all(|m| m.net.is_some_and(f64::is_finite)),
            "{:#?}",
            info.moves
        );
    }

    /// A skill comes back to a weapon set once that set's weapon fits it
    /// again (Ches, 2026-12-23, a friend's Cyclone left on set 2 only: "Why
    /// isn't the PoB import getting that right from the start"). GGG's
    /// data doesn't say which set a skill is used in; PoB unticks a set
    /// whose weapon can't use the skill, never ticks it again, and its
    /// import carries the old tick over. A set the user unticked while its
    /// weapon fitted stays unticked.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_gives_a_skill_its_weapon_set_back_on_import() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let path = cache.path().join("build.xml");
        std::fs::copy(build, &path).unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let bow = |slot: &str| {
            json!({
                "verified": false, "w": 2, "h": 3, "icon": "", "id": slot, "name": "",
                "typeLine": "Elegant Crossbow", "baseType": "Elegant Crossbow",
                "rarity": "Normal", "ilvl": 81, "identified": true, "frameType": 0,
                "inventoryId": slot, "x": 0, "y": 0,
            })
        };
        // The group's ticks for sets 1 and 2, as the saved build has them.
        let ticks = |xml: &str| {
            let gem = xml.find("nameSpec=\"High Velocity Rounds\"").unwrap();
            let group = &xml[xml[..gem].rfind("<Skill ").unwrap()..gem];
            [1, 2].map(|set| group.contains(&format!("set{set}=\"true\"")))
        };
        let mut import = |equipment: Vec<Value>| {
            let character = json!({
                "id": "0", "name": "Fixture", "realm": "poe2", "class": "Mercenary",
                "league": "Standard", "level": 90, "experience": 1, "equipment": equipment,
                "skills": [{
                    "typeLine": "High Velocity Rounds", "baseType": "High Velocity Rounds",
                    "support": false, "properties": [], "socketedItems": [],
                }],
                "passives": { "hashes": [] }, "jewels": [],
            });
            let xml = calc.import(&path, &character, false).unwrap().xml;
            std::fs::write(&path, &xml).unwrap();
            ticks(&xml)
        };
        // No crossbow in set 1: PoB unticks it.
        assert_eq!(import(vec![bow("Weapon2")]), [false, true]);
        // One in both again: both ticked (set 1 stayed off).
        let both = || vec![bow("Weapon"), bow("Weapon2")];
        assert_eq!(import(both()), [true, true]);
        // And the other way round.
        assert_eq!(import(vec![bow("Weapon")]), [true, false]);
        assert_eq!(import(both()), [true, true]);
        // Unticked by hand while the weapon fits: the user's choice, kept.
        let xml = std::fs::read_to_string(&path).unwrap();
        let gem = xml.find("nameSpec=\"High Velocity Rounds\"").unwrap();
        let group = xml[..gem].rfind("<Skill ").unwrap();
        let edited = format!(
            "{}{}",
            &xml[..group],
            xml[group..].replacen("set1=\"true\"", "set1=\"false\"", 1)
        );
        std::fs::write(&path, edited).unwrap();
        assert_eq!(import(both()), [false, true]);
        assert_eq!(import(both()), [false, true]);
    }

    /// The Skills window's weapon set boxes (Ches, 2026-12-23: "where is
    /// the weapon set button?"): a friend's skill left on set 2 only is put
    /// on set 1 too, saved, and still is after the character is imported
    /// again; so is one taken off a set, also once its supports have
    /// changed in the game (PoB forgets a group's boxes then).
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_keeps_the_weapon_sets_ticked_through_an_import() {
        use pricer_core::pob::Change;
        use pricer_core::pob_skills::{SetsFixed, SkillGroup};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let path = set_locked_fixture(cache.path());
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&path).unwrap();
        let hv = |calc: &mut Calc| -> (u32, SkillGroup) {
            let groups = calc.skills(None).unwrap().groups;
            let at = (groups.iter())
                .position(|g| g.gems[0].name == "High Velocity Rounds")
                .unwrap();
            (at as u32 + 1, groups[at].clone())
        };
        let on = |g: &SkillGroup| g.weapon_sets.iter().map(|t| t.on).collect::<Vec<_>>();
        let put = |calc: &mut Calc, group: u32, sets: Vec<u32>| {
            calc.edit(
                &Change::Group {
                    group,
                    enabled: None,
                    full_dps: None,
                    label: None,
                    weapon_sets: Some(sets),
                },
                None,
            )
        };
        let (at, g) = hv(&mut calc);
        assert_eq!(on(&g), [false, true]);
        assert!(g.weapon_sets.iter().all(|t| t.fits), "a crossbow in each");
        assert!(g.set_editable(1) && !g.set_editable(2));
        // The weapon's own attack is on its weapon's set, and stays there.
        let groups = calc.skills(None).unwrap().groups;
        let own = (groups.iter())
            .position(|g| g.sets_fixed == Some(SetsFixed::Weapon))
            .expect("the crossbow's own attack");
        let refused = put(&mut calc, own as u32 + 1, vec![1, 2])
            .unwrap_err()
            .to_string();
        assert!(refused.contains("comes with a weapon"), "{refused}");

        // Ticked in the window, and saved.
        put(&mut calc, at, vec![1, 2]).unwrap();
        assert_eq!(on(&hv(&mut calc).1), [true, true]);
        calc.save(false).unwrap();
        let import = |calc: &mut Calc, supports: &[&str]| {
            let bow = |slot: &str| {
                json!({
                    "verified": false, "w": 2, "h": 3, "icon": "", "id": slot, "name": "",
                    "typeLine": "Elegant Crossbow", "baseType": "Elegant Crossbow",
                    "rarity": "Normal", "ilvl": 81, "identified": true, "frameType": 0,
                    "inventoryId": slot, "x": 0, "y": 0,
                })
            };
            let socketed: Vec<Value> = (supports.iter())
                .map(|s| json!({"typeLine": s, "baseType": s, "support": true, "properties": []}))
                .collect();
            let character = json!({
                "id": "0", "name": "Fixture", "realm": "poe2", "class": "Mercenary",
                "league": "Standard", "level": 90, "experience": 1,
                "equipment": [bow("Weapon"), bow("Weapon2")],
                "skills": [{
                    "typeLine": "High Velocity Rounds", "baseType": "High Velocity Rounds",
                    "support": false, "properties": [], "socketedItems": socketed,
                }],
                "passives": { "hashes": [] }, "jewels": [],
            });
            let xml = calc.import(&path, &character, false).unwrap().xml;
            std::fs::write(&path, &xml).unwrap();
            calc.load(&path).unwrap();
            hv(calc).1
        };
        assert_eq!(on(&import(&mut calc, &[])), [true, true]);
        assert_eq!(on(&import(&mut calc, &[])), [true, true]);
        // Taken off set 2, then imported, then with a support added.
        let (at, _) = hv(&mut calc);
        put(&mut calc, at, vec![1]).unwrap();
        calc.save(false).unwrap();
        assert_eq!(on(&import(&mut calc, &[])), [true, false]);
        let g = import(&mut calc, &["Brutality I"]);
        assert_eq!(g.gems.len(), 2, "{g:?}");
        assert_eq!(on(&g), [true, false], "kept though its supports changed");
    }

    /// The fixture build with High Velocity Rounds locked to weapon set 2
    /// (its group's "I" box off in PoB's Skills tab, `set1="false"`), as a
    /// Duelist keeps Cyclone on set 2 only (Ches, 2026-12-21: the
    /// optimizer "would say that it was being used on set 1"). Set 2's
    /// main hand holds a Normal crossbow of set 1's base, so set 2's
    /// weapon has room to get better and set 1's (the rare) doesn't count
    /// for set 2 at all. Written to `dir`, its path answered.
    fn set_locked_fixture(dir: &Path) -> std::path::PathBuf {
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let xml = std::fs::read_to_string(build).unwrap();
        // The second group (High Velocity Rounds) only: set1 off.
        let hv = xml.find("nameSpec=\"High Velocity Rounds\"").unwrap();
        let group = xml[..hv].rfind("<Skill ").unwrap();
        let mut xml = format!(
            "{}{}",
            &xml[..group],
            xml[group..].replacen("set1=\"true\"", "set1=\"false\"", 1)
        );
        // A Normal crossbow for set 2 (item 40), in place of the rare
        // both sets shared.
        xml = xml.replacen(
            "<Slot itemPbURL=\"\" name=\"Weapon 1 Swap\" itemId=\"13\"/>",
            "<Slot itemPbURL=\"\" name=\"Weapon 1 Swap\" itemId=\"40\"/>",
            1,
        );
        let items_end = xml.find("\t\t<ItemSet ").unwrap();
        xml.insert_str(
            items_end,
            "\t\t<Item id=\"40\">\n\t\t\tRarity: NORMAL\nElegant Crossbow\nItem Level: 81\n\t\t</Item>\n",
        );
        assert!(xml.contains("set1=\"false\""));
        let path = dir.join("set-locked.xml");
        std::fs::write(&path, xml).unwrap();
        path
    }

    /// Every skill is listed whichever set the main one is used in (Ches,
    /// 2026-12-23: a friend's Cyclone "isn't showing up as a skill" in the
    /// optimizer, nor in the Skills window). The build's main skill is on
    /// set 2 only and set 1 is the one in use: PoB works the build out in
    /// set 2, and set 1's skills were taken to be none. Only from the
    /// helper's second load on (PoB has every list filled in the first),
    /// so the build is loaded twice, as an import has the app do.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_lists_set_1s_skills_beside_a_set_2_main_skill() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let first = set_locked_fixture(cache.path());
        let xml = std::fs::read_to_string(&first).unwrap();
        let xml = xml.replacen("mainSocketGroup=\"1\"", "mainSocketGroup=\"2\"", 1);
        assert!(xml.contains("mainSocketGroup=\"2\""));
        std::fs::write(&first, &xml).unwrap();
        let again = cache.path().join("again.xml");
        std::fs::write(&again, &xml).unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        for path in [&first, &again] {
            // The lists the optimizer and the skill pickers offer.
            let build = calc.load(path).unwrap().clone();
            assert_eq!(build.main_name(), Some("High Velocity Rounds"));
            for name in ["Fragmentation Rounds", "High Velocity Rounds"] {
                assert!(
                    build.skill_named(name).is_some(),
                    "{name} missing from {path:?}: {:?}",
                    build.skills
                );
            }
            // And the Skills window's rows.
            for g in calc.skills(None).unwrap().groups {
                assert!(!g.skills.is_empty(), "no skill in {}", g.title());
            }
        }
    }

    /// A set 1 skill picked in the optimizer sticks, with a main skill on
    /// set 2 (Ches, 2026-12-23: "clicking cyclone will just keep the
    /// selected skill to engage"). A pick is found by name in the build as
    /// it was loaded, and that list was short of set 1's skills, while the
    /// window's own answer had them once another ask had worked set 1 out:
    /// they were offered, and picking one quietly fell back to the build's
    /// main skill. The same asks as the app's, in that order.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_keeps_a_set_1_skill_picked_beside_a_set_2_main_skill() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let path = set_locked_fixture(cache.path());
        let xml = std::fs::read_to_string(&path).unwrap();
        let xml = xml.replacen("mainSocketGroup=\"1\"", "mainSocketGroup=\"2\"", 1);
        std::fs::write(&path, &xml).unwrap();
        let again = cache.path().join("again.xml");
        std::fs::write(&again, &xml).unwrap();
        let start = |j: &Job| Calc::start(&pob, &j.calc_dir);
        let (mut calc, mut memo) = (None, Memo::default());
        let mut ask = |build: &Path, skill: &str, ask: TraderAsk| {
            let mut job = job(1, cache.path(), false);
            job.build = build.to_owned();
            job.skill = skill.to_owned();
            run_trader(&mut calc, &mut memo, &job, &ask, &start).unwrap()
        };
        // The first load has every list filled; the second is the case.
        ask(&path, "", TraderAsk::OptimizeFacts);
        // Another window works set 1 out.
        let info = TraderAsk::Info {
            weapon_set: Some(1),
        };
        ask(&again, "", info);
        for name in ["Fragmentation Rounds", "High Velocity Rounds"] {
            let TraderAnswer::Optimized(facts) = ask(&again, name, TraderAsk::OptimizeFacts) else {
                panic!("not the optimizer's facts");
            };
            assert_eq!(facts.build.main_name(), Some(name));
        }
    }

    /// A skill rotation with a step locked to weapon set 2, searched over
    /// both weapon sets: each step is worked out in the set its skill is
    /// used in, as the Skill rotation window works it out. The search
    /// worked every step out in weapon set 1, so set 2's skill, which
    /// set 1 doesn't have, came out as dealing nothing (or with set 1's
    /// weapon), and the search started from a rotation that wasn't the
    /// window's.
    #[test]
    #[ignore]
    fn a_rotation_step_locked_to_weapon_set_2_is_worked_out_in_set_2() {
        use pricer_core::optimize::{OptimizeRequest, ROTATION_GOAL, WeaponSets};
        use pricer_core::rotation::{Rotation, Step};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = set_locked_fixture(cache.path());
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let b = calc.load(&build).unwrap().clone();
        let set1 = b.skill_named("Fragmentation Rounds");
        let set2 = b.skill_named("High Velocity Rounds").unwrap();
        let rotation = Rotation {
            steps: vec![
                Step::new("Fragmentation Rounds"),
                Step::new("High Velocity Rounds"),
            ],
            ..Rotation::default()
        };
        let window = calc.work_rotation(&b, &rotation, set1).unwrap();
        let window_dps = window.result.as_ref().unwrap().dps;
        // Set 2's step does deal damage, in set 2.
        let hv_alone = Rotation {
            steps: vec![Step::new("High Velocity Rounds")],
            ..Rotation::default()
        };
        let hv = calc.work_rotation(&b, &hv_alone, set1).unwrap();
        assert!(hv.result.as_ref().unwrap().dps > 0.0, "{:?}", hv.problem);
        let ask = OptimizeRequest {
            goal: ROTATION_GOAL.into(),
            gems: false,
            items: false,
            rares: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            points: 0,
            respec: 0,
            rotation: Some(rotation.clone()),
            weapon_sets: Some(WeaponSets {
                skill: "High Velocity Rounds".into(),
                main: Some(set2),
                goal: "damage".into(),
                weight: 0.5,
            }),
            ..OptimizeRequest::default()
        };
        let info = calc.optimize(&ask, set1, &mut |_| {}).unwrap();
        let before = info.before.as_ref().unwrap().score;
        assert!(
            (before - window_dps).abs() <= 1e-3 * window_dps,
            "the search's rotation {before} vs the window's {window_dps}"
        );
        // Set 2's skill picked as set 1's: refused, saying which set the
        // skill is in and what to pick instead.
        let wrong = OptimizeRequest {
            goal: "damage".into(),
            rotation: None,
            ..ask.clone()
        };
        let e = calc.optimize(&wrong, Some(set2), &mut |_| {}).unwrap_err();
        assert!(
            format!("{e:#}").contains("High Velocity Rounds is used in weapon set 2 only"),
            "{e:#}"
        );
    }

    /// One weapon set searched, its skill locked to weapon set 2 (a
    /// Duelist's Cyclone): set 2's weapon is the one that counts, so the
    /// unique weapons are tried in set 2's slots. The search tried them
    /// in set 1's (which can't change set 2's skill) and never in set 2's.
    #[test]
    #[ignore]
    fn a_skill_locked_to_weapon_set_2_gets_set_2s_weapons_searched() {
        use pricer_core::optimize::OptimizeRequest;
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = set_locked_fixture(cache.path());
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let b = calc.load(&build).unwrap().clone();
        let hv = b.skill_named("High Velocity Rounds");
        let ask = OptimizeRequest {
            gems: false,
            items: true,
            rares: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            points: 0,
            respec: 0,
            keep: 0.0,
            ..OptimizeRequest::default()
        };
        let info = calc.optimize(&ask, hv, &mut |_| {}).unwrap();
        for m in &info.moves {
            println!("{:<10} {:<60} {}", m.kind, m.text, m.gain);
        }
        let slots: Vec<String> = info
            .changes()
            .iter()
            .filter_map(|c| match c {
                Change::AddItem { slot, .. } => slot.clone(),
                Change::Wear { slot, .. } => Some(slot.clone()),
                _ => None,
            })
            .collect();
        assert!(
            slots.iter().any(|s| s == "Weapon 1 Swap"),
            "no weapon for set 2: {slots:?}"
        );
        assert!(
            !slots.iter().any(|s| s == "Weapon 1" || s == "Weapon 2"),
            "set 1's weapons don't count for set 2's skill: {slots:?}"
        );
        // Put in as edits, set 2's weapon is set 2's: the skill gains by
        // it. (Not checked to the digit: the weapon the fixture's search
        // picks, Penance, grants a skill of its own, which PoB makes a
        // skill group of only once the item is really worn, so the edited
        // build comes out a little above the search's try. That is PoB's
        // calculator, and the same in weapon set 1.)
        let start = calc.optimize_facts(hv).unwrap().build.dps.unwrap();
        let mut last = None;
        for change in info.changes() {
            last = Some(calc.edit(&change, hv).unwrap());
        }
        let planned = last.unwrap().build.dps.unwrap();
        let after = info.after.as_ref().unwrap().dps.unwrap();
        assert!(
            after > start && planned >= after * 0.999,
            "{start} -> {after}, edited {planned}"
        );
    }

    #[test]
    #[ignore]
    fn the_optimizer_over_both_weapon_sets() {
        use pricer_core::optimize::{OptimizeRequest, WeaponSets};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let calc_dir = cache.path().join("pob-calc");
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &calc_dir).unwrap();
        let loaded = calc.load(&build).unwrap().clone();
        let set1 = loaded.skill_named("Fragmentation Rounds");
        let set2 = loaded.skill_named("High Velocity Rounds").unwrap();
        let before = calc.optimize_facts(set1).unwrap();
        let ask = OptimizeRequest {
            points: 6,
            respec: 4,
            rares: false,
            weapon_sets: Some(WeaponSets {
                skill: "High Velocity Rounds".into(),
                main: Some(set2),
                goal: "damage".into(),
                weight: 0.5,
            }),
            ..OptimizeRequest::default()
        };
        let info = calc.optimize(&ask, set1, &mut |_| {}).unwrap();
        for m in &info.moves {
            println!("{:<10} {:<60} {}", m.kind, m.text, m.gain);
        }
        for line in info.summary() {
            println!("{line}");
        }
        let (b, a) = (info.before.clone().unwrap(), info.after.clone().unwrap());
        let (b2, a2) = (b.set2.clone().unwrap(), a.set2.clone().unwrap());
        assert!(b2.dps.unwrap() > 0.0, "set 2 has damage: {b2:?}");
        let w = info.weapon_set2.clone().unwrap();
        assert_eq!(w.goal.as_deref(), Some("damage"));
        // Better overall: each set against its start, half each.
        let gain = 0.5 * a.score / b.score + 0.5 * a2.score / b2.score;
        assert!(gain > 1.0 + 1e-9, "{gain}");
        // Each move says what it did for each set.
        assert!(
            info.moves
                .iter()
                .filter(|m| m.kind != "skill")
                .all(|m| m.gain.starts_with("set 1 ")),
            "{:?}",
            info.moves
        );
        // The weapon set point rule.
        let sets = info.tree_weapon_sets.clone().unwrap();
        let n = |s: u8| sets.values().filter(|v| **v == s).count();
        println!("set 1 passives {}, set 2 passives {}", n(1), n(2));
        assert!(n(1) <= 24 && n(2) <= 24);
        // Left as it was.
        let again = calc.optimize_facts(set1).unwrap();
        assert_eq!(again.build.dps, before.build.dps);
        assert_eq!(again.spare_points, before.spare_points);
        // Put in as edits: set 1's numbers as the search had them, and the
        // set passives where it put them.
        let mut last = None;
        for change in info.changes() {
            last = Some(calc.edit(&change, set1).unwrap());
        }
        let planned = last.unwrap().build.dps.unwrap();
        let after = a.dps.unwrap();
        assert!(
            (planned - after).abs() < 1e-6 * after,
            "{planned} vs {after}"
        );
        let tree = calc.tree_alloc(None).unwrap();
        assert_eq!(tree.weapon_sets, sets);
        drop(calc);
        // Sets that want different passives (set 2 told by Evasion): each
        // set gets its own, a set 1 passive and a set 2 one sharing a
        // point, rather than shared passives half of which do nothing
        // for one set.
        let mut calc = Calc::start(&pob, &calc_dir).unwrap();
        calc.load(&build).unwrap();
        let start = calc.tree_alloc(None).unwrap().alloc.len();
        let ask = OptimizeRequest {
            gems: false,
            items: false,
            rares: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            points: 4,
            respec: 0,
            keep: 0.0,
            weapon_sets: Some(WeaponSets {
                skill: "High Velocity Rounds".into(),
                main: Some(set2),
                goal: "Evasion".into(),
                weight: 0.5,
            }),
            ..OptimizeRequest::default()
        };
        let info = calc.optimize(&ask, set1, &mut |_| {}).unwrap();
        for n in &info.notes {
            println!("{n}");
        }
        for m in &info.moves {
            println!("{:<10} {:<60} {}", m.kind, m.text, m.gain);
        }
        for line in info.summary() {
            println!("{line}");
        }
        let sets = info.tree_weapon_sets.clone().unwrap();
        let n = |s: u8| sets.values().filter(|v| **v == s).count();
        println!("set 1 passives {}, set 2 passives {}", n(1), n(2));
        assert!(n(1) > 0 && n(2) > 0, "{sets:?}");
        // No more points spent than it had: shared passives, plus the
        // bigger set's count.
        let shared = info.tree_alloc.len() - sets.len();
        let spent = shared + n(1).max(n(2));
        assert!(spent <= start + 4, "{spent} of {start} + 4");
        let moved = info.moves.iter().any(|m| {
            matches!(
                m.change,
                pricer_core::pob::Change::Alloc {
                    weapon_set: Some(_),
                    ..
                }
            )
        });
        assert!(moved, "{:?}", info.moves);
        let mut last = None;
        for change in info.changes() {
            last = Some(calc.edit(&change, set1).unwrap());
        }
        let planned = last.unwrap().build.dps.unwrap();
        let after = info.after.as_ref().unwrap().dps.unwrap();
        assert!(
            (planned - after).abs() < 1e-6 * after,
            "{planned} vs {after}"
        );
        assert_eq!(calc.tree_alloc(None).unwrap().weapon_sets, sets);
    }

    /// Empty support sockets are filled, on every skill of the rotation, up
    /// to what each skill gem has; the edits make the numbers the search
    /// said. With the sockets not known (a build never imported), nothing
    /// is put in a skill that has no supports, as before.
    #[test]
    #[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
    fn the_optimizer_fills_empty_support_sockets_on_a_rotations_skills() {
        use pricer_core::account::GemSockets;
        use pricer_core::optimize::{OptimizeRequest, ROTATION_GOAL};
        use pricer_core::pob::Change;
        use pricer_core::rotation::{Rotation, Step};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let cache = tempfile::tempdir().unwrap();
        let build = cache.path().join("build.xml");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        std::fs::copy(fixture, &build).unwrap();
        let mut calc = Calc::start(&find(&dir).unwrap(), &cache.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        let rotation = Rotation {
            steps: ["Fragmentation Rounds", "High Velocity Rounds"]
                .map(|s| Step::parse(s).unwrap())
                .to_vec(),
            ..Rotation::default()
        };
        let mut ask = OptimizeRequest {
            goal: ROTATION_GOAL.into(),
            rotation: Some(rotation.clone()),
            ..OptimizeRequest::default()
        };
        (ask.items, ask.rares, ask.jewels, ask.flasks) = (false, false, false, false);
        (ask.anoints, ask.socketables, ask.passives) = (false, false, false);
        let none = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        assert!(none.moves.is_empty(), "{:#?}", none.moves);

        let sockets = [("Fragmentation Rounds", 2), ("High Velocity Rounds", 1)];
        let known = sockets.map(|(name, sockets)| GemSockets {
            name: name.into(),
            sockets,
        });
        crate::gem_sockets::keep(cache.path(), &build, known.to_vec()).unwrap();
        let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        for m in &info.moves {
            println!("{} on {:?}: {}", m.text, m.skill, m.gain);
            assert!(matches!(m.change, Change::AddGem { replace: None, .. }));
        }
        // Each skill's, and never more than its gem holds (the first gem
        // picked for Fragmentation Rounds leaves nothing a second adds).
        for (name, n) in sockets {
            let on = info
                .moves
                .iter()
                .filter(|m| m.skill.as_deref() == Some(name));
            assert!((1..=n as usize).contains(&on.count()), "{name}");
        }
        for change in info.changes() {
            calc.edit(&change, None).unwrap();
        }
        let now = calc.build.clone().unwrap();
        let worked = calc.work_rotation(&now, &rotation, None).unwrap();
        let (made, said) = (worked.result.unwrap().dps, info.headline().unwrap().1);
        assert!((made - said).abs() < 1e-3 * said, "{made} vs {said}");
    }

    /// PoB's own source (a clone of its repository, `POE2_PRICER_POB_DIR`)
    /// run by the built-in LuaJIT, on any system: run by hand (`cargo
    /// build`, then `--ignored`).
    /// The optimizer on a clone of PoB's source: it finds changes, they
    /// make the same numbers when put in as edits, and the build it ran
    /// on is left as it was; a run asked to stop stops, keeping its best.
    #[test]
    #[ignore]
    fn the_optimizer_on_a_copy_of_pobs_source() {
        use pricer_core::optimize::OptimizeRequest;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let calc_dir = cache.path().join("pob-calc");
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &calc_dir).unwrap();
        let before = calc.load(&build).unwrap().clone();
        let facts = calc.optimize_facts(None).unwrap();
        assert!(facts.goals.iter().any(|g| g.stat == "PoisonDPS"));
        let ask = OptimizeRequest {
            points: 3,
            ..OptimizeRequest::default()
        };
        let mut seen = 0;
        // Each phase asked for says it's starting, in the driver's order
        // (the window's progress line names it).
        let mut phases: Vec<String> = Vec::new();
        let info = calc
            .optimize(&ask, None, &mut |p| {
                seen += 1;
                if let Some(phase) = p.phase
                    && phases.last() != Some(&phase)
                {
                    phases.push(phase);
                }
            })
            .unwrap();
        println!("{:#?}", info.moves);
        assert!(!info.moves.is_empty() && seen > 0);
        assert_eq!(
            phases.first().map(String::as_str),
            Some("gems"),
            "{phases:?}"
        );
        assert!(phases.iter().any(|p| p == "passives"), "{phases:?}");
        assert!(info.round >= 1);
        let after = info.after.as_ref().unwrap().dps.unwrap();
        // Left as it was.
        assert_eq!(calc.optimize_facts(None).unwrap().build.dps, before.dps);
        let mut last = None;
        for change in info.changes() {
            last = Some(calc.edit(&change, None).unwrap());
        }
        let planned = last.unwrap().build.dps.unwrap();
        assert!(
            (planned - after).abs() < 1e-6 * after,
            "{planned} vs {after}"
        );
        drop(calc);
        // In the background, stopped at its first word.
        let (wake_tx, wake_rx) = channel();
        let run = OptimizeRun::start(
            calc_dir,
            build,
            String::new(),
            OptimizeRequest {
                points: 20,
                respec: 10,
                ..OptimizeRequest::default()
            },
            None,
            move || {
                let _ = wake_tx.send(());
            },
        );
        let mut stopped = false;
        let done = loop {
            wake_rx.recv_timeout(Duration::from_secs(600)).unwrap();
            match run.events.try_recv() {
                Ok(OptimizeEvent::Progress(_)) if !stopped => {
                    run.stop();
                    stopped = true;
                }
                Ok(OptimizeEvent::Done(r)) => break r.unwrap(),
                _ => {}
            }
        };
        assert!(stopped && done.stopped, "{:?}", done.notes);
        // Skip (Ches, 2026-12-19): the phase the window shows running is
        // cut short and the search goes on to the next, not stopped; the
        // skipped one isn't run again in later rounds (no progress line
        // names it after the skip was seen), and the answer lists it.
        let (wake_tx, wake_rx) = channel();
        let run = OptimizeRun::start(
            cache.path().join("pob-calc"),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml"),
            String::new(),
            OptimizeRequest {
                points: 20,
                respec: 10,
                ..OptimizeRequest::default()
            },
            None,
            move || {
                let _ = wake_tx.send(());
            },
        );
        let mut skipped: Option<String> = None;
        let mut seen_after = Vec::new();
        loop {
            wake_rx.recv_timeout(Duration::from_secs(600)).unwrap();
            while let Ok(event) = run.events.try_recv() {
                match event {
                    OptimizeEvent::Progress(p) => match (&skipped, p.phase) {
                        (None, Some(phase)) => {
                            run.skip(&phase);
                            skipped = Some(phase);
                        }
                        (Some(s), Some(phase)) if p.skipped.contains(s) => {
                            seen_after.push(phase);
                        }
                        _ => {}
                    },
                    OptimizeEvent::Done(r) => {
                        let done = r.unwrap();
                        let s = skipped.clone().expect("a phase was announced");
                        assert!(!done.stopped && !done.out_of_time, "{:?}", done.notes);
                        assert_eq!(done.skipped, vec![s.clone()]);
                        assert!(!seen_after.contains(&s), "{s} ran again: {seen_after:?}");
                        // The search went on past the skipped phase.
                        assert!(!seen_after.is_empty(), "nothing ran after the skip");
                        // The skip list is cleared with the search.
                        assert!(!skip_file(&cache.path().join("pob-calc")).exists());
                        return;
                    }
                }
            }
        }
    }

    /// The long search on a clone of PoB's source: it reports its seed
    /// first, then finds better than nothing from its stages, ticks with a
    /// cursor, stops when told, and leaves the build as it was. Given its
    /// cursor back, it goes on from there (not from the start).
    /// A long search asked to buy its rares asks the trade site for them
    /// (Ches, 2026-12-20: buying as an option, since crafted ideal rares
    /// carried every build). Until v0.1.145 the driver forced every long
    /// search to craft, whatever the set-up said: his first "buying" run
    /// made "Optimizer's Pick" rares and sent no search at all.
    #[test]
    #[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
    fn a_long_search_buying_rares_asks_the_trade_site() {
        use pricer_core::long_search::LongAsk;
        use pricer_core::optimize::{OptimizeRequest, RareSource};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        // The fixture's character level (its <Build level="90">).
        let level = 90.0;
        // Rares alone, bought: the seed's rare phase is the first to ask.
        let ask = OptimizeRequest {
            gems: false,
            items: false,
            passives: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            rares: true,
            rares_from: RareSource::Trade,
            ..OptimizeRequest::default()
        };
        let long = LongAsk {
            worker: 0,
            workers: 1,
            tick_seconds: Some(1.0),
            ..LongAsk::default()
        };
        // Shared by the search and the hook below (the search must be Send).
        let asked = std::sync::atomic::AtomicUsize::new(0);
        // No site here: each search is "held back", as the limiter would.
        // Every search's level cap (Ches's run on v0.1.149 bought rares
        // needing level 52-76 for a level 50 character: PoB's search was
        // sent with no "Max Level").
        let caps = std::sync::Mutex::new(Vec::new());
        let mut search = |query: &Value, _: Option<f64>| {
            caps.lock().unwrap().push(
                query
                    .pointer("/filters/req_filters/filters/lvl/max")
                    .and_then(Value::as_f64),
            );
            asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Err(RareSearchError {
                message: "stand-in: held back".into(),
                again: true,
            })
        };
        let started = std::time::Instant::now();
        calc.optimize_long(
            &ask,
            None,
            &long,
            &mut |_| {},
            &mut |e| match e {
                // The seed is enough: its rare phase asks per slot. A tick
                // after the first search ends it sooner.
                LongEvent::Find(_) => false,
                LongEvent::TriedAgain(_) => true,
                LongEvent::Tick { .. } => {
                    asked.load(std::sync::atomic::Ordering::Relaxed) == 0
                        && started.elapsed() < Duration::from_secs(900)
                }
            },
            Some(&mut search),
        )
        .unwrap();
        assert!(
            asked.load(std::sync::atomic::Ordering::Relaxed) > 0,
            "the long search crafted its rares instead of buying"
        );
        // Each search asks only for what the character can wear now.
        let caps = caps.into_inner().unwrap();
        assert!(
            caps.iter().all(|c| *c == Some(level)),
            "searches not capped at level {level}: {caps:?}"
        );
    }

    #[test]
    #[ignore]
    fn the_long_search_on_a_copy_of_pobs_source() {
        use pricer_core::long_search::LongAsk;
        use pricer_core::optimize::OptimizeRequest;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let before = calc.load(&build).unwrap().clone();
        // Quick: passives and rares are what make a polish slow.
        let ask = OptimizeRequest {
            passives: false,
            rares: false,
            ..OptimizeRequest::default()
        };
        let long = LongAsk {
            worker: 0,
            workers: 1,
            tick_seconds: Some(1.0),
            ..LongAsk::default()
        };
        let mut finds = Vec::new();
        let mut cursors: Vec<Value> = Vec::new();
        let started = std::time::Instant::now();
        calc.optimize_long_test(&ask, None, &long, &mut |_| {}, &mut |e| match e {
            LongEvent::Find(f) => {
                println!("find: {} {} {:?}", f.stage, f.score, f.combo);
                finds.push(*f);
                true
            }
            LongEvent::TriedAgain(_) => true,
            LongEvent::Tick { cursor, tried } => {
                println!("tick: {tried} {cursor}");
                cursors.push(cursor);
                // Until it has polished something past the jewellery's
                // first batch, or a while has gone.
                finds.iter().filter(|f| f.stage != "seed").count() < 2
                    && started.elapsed() < Duration::from_secs(600)
            }
        })
        .unwrap();
        assert_eq!(finds[0].stage, "seed", "{finds:?}");
        assert!(finds[0].combo.is_empty());
        assert!(
            finds.iter().any(|f| f.stage != "seed"),
            "nothing past the seed"
        );
        for f in &finds[1..] {
            assert!(!f.combo.is_empty());
            // Its plan puts the combination in.
            for (slot, unique) in &f.combo {
                assert!(
                    f.moves.iter().any(|m| matches!(&m.change,
                        pricer_core::pob::Change::AddItem { slot: Some(s), .. } if s == slot)
                        && m.text.starts_with(unique.split(',').next().unwrap())),
                    "{slot} {unique}: {:#?}",
                    f.moves
                );
            }
        }
        let last = cursors.last().unwrap().clone();
        assert_ne!(last["doing"], "seed", "{last}");
        // Left as it was.
        assert_eq!(calc.optimize_facts(None).unwrap().build.dps, before.dps);
        // A find's plan, put in as edits, gives its numbers.
        let best = finds[1..]
            .iter()
            .max_by(|a, b| a.score.total_cmp(&b.score))
            .unwrap();
        let mut edited = None;
        for m in &best.moves {
            edited = Some(calc.edit(&m.change, None).unwrap());
        }
        let planned = edited.unwrap().build.dps.unwrap();
        let said = best.after.as_ref().unwrap().dps.unwrap();
        assert!((planned - said).abs() < 1e-6 * said, "{planned} vs {said}");
        drop(calc);
        // Resumed: the first tick after the seed is where it stopped. The
        // app resumes with the seed it kept (state.seed) put in, not
        // searched again: the greedy isn't deterministic across processes,
        // and a different seed would give a different pool of uniques
        // (pool_sig), which rightly restarts the exhaustive stages.
        // In a cache of its own: the edits above are kept as the build's
        // plan in the first one, and a build with the best find already
        // worn (its boots, say) is another build, with another pool.
        let cache2 = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache2.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        let resumed = LongAsk {
            resume: Some(last.clone()),
            seed: Some(pricer_core::long_search::LongSeed::of(&finds[0])),
            ..long
        };
        let mut first = None;
        calc.optimize_long_test(&ask, None, &resumed, &mut |_| {}, &mut |e| match e {
            LongEvent::Tick { cursor, .. } if cursor["doing"] != "seed" => {
                first = Some(cursor);
                false
            }
            _ => true,
        })
        .unwrap();
        let first = first.unwrap();
        println!("resumed at {first}");
        assert_eq!(first["stage"], last["stage"]);
        // Where it goes on from: the counter it stopped at, unless the
        // uniques' list changed since (the find put in makes another seed,
        // so another pool signature): then the exhaustive stages start
        // again from the jewelry by design (driver.lua, L.pool_sig), and
        // the first tick shows however far that got in a second. Until
        // 2026-12-19 this asserted the counter alone, which held only when
        // the restarted jewelry batch finished within the first tick (it
        // didn't on a slower run).
        assert!(
            first["counter"].as_u64() >= last["counter"].as_u64()
                || first["pool_sig"] != last["pool_sig"],
            "{first} vs {last}"
        );
    }

    /// The deeper passive search (Ches, 2026-12-23) on the fixture (it has
    /// no passives yet). With 10 points: at least as good as the greedy's
    /// answer it starts from, never past the points, and its tree, put in
    /// as the plan does, gives the damage it said. On that tree, for EHP
    /// with 4 swaps and no points: never past the swaps, and the passive
    /// always wanted stays. Resumed from its last checkpoint, it has the
    /// trees it had.
    #[test]
    #[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
    fn the_long_search_searches_whole_passive_trees() {
        use pricer_core::long_search::{Find, LongAsk, LongSeed};
        use pricer_core::optimize::OptimizeRequest;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let long = LongAsk {
            worker: 0,
            workers: 1,
            // Often: this build's seed takes under half a second after the
            // first trees, and a tick between them is wanted below (at
            // one a second there sometimes was none).
            tick_seconds: Some(0.05),
            ..LongAsk::default()
        };
        // Every find, and the last checkpoint, once a tree has been
        // searched around after the seed (or time's up).
        let after_seed = |c: &Value| {
            c["trees"]["sig"]
                .as_str()
                .is_some_and(|s| !s.starts_with("first/"))
        };
        let run = |calc: &mut Calc, ask: &OptimizeRequest, long: &LongAsk| {
            let mut finds: Vec<Find> = Vec::new();
            let mut last = Value::Null;
            // The checkpoint with the first trees done, the seed not.
            let mut first_over = None;
            let started = std::time::Instant::now();
            calc.optimize_long_test(ask, None, long, &mut |_| {}, &mut |e| match e {
                LongEvent::Find(f) => {
                    println!("{} {} {:?}", f.stage, f.score, started.elapsed());
                    finds.push(*f);
                    true
                }
                LongEvent::TriedAgain(_) => true,
                LongEvent::Tick { cursor, .. } => {
                    if !after_seed(&cursor) && cursor["trees"]["over"] == true {
                        first_over = Some(cursor.clone());
                    }
                    last = cursor;
                    (finds.len() < 2
                        || !after_seed(&last)
                        || last["trees"]["round"].as_u64() < Some(1))
                        && started.elapsed() < Duration::from_secs(300)
                }
            })
            .unwrap();
            (finds, last, first_over)
        };
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let before = calc.load(&build).unwrap().clone();
        let ask = OptimizeRequest {
            gems: false,
            items: false,
            rares: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            points: 10,
            respec: 0,
            ..OptimizeRequest::default()
        };
        let (finds, last, first_over) = run(&mut calc, &ask, &long);
        // Trees come first, while the optimizer's own answer (the seed)
        // isn't in yet: with a skill rotation that can take most of an hour.
        assert_eq!(finds[0].stage, "trees");
        let seed = finds.iter().find(|f| f.stage == "seed").expect("a seed");
        let start = last["start_score"].as_f64().unwrap();
        assert!(finds[0].score > start, "{} vs {start}", finds[0].score);
        let best = finds
            .iter()
            .filter(|f| f.stage == "trees")
            .max_by(|a, b| a.score.total_cmp(&b.score))
            .unwrap();
        assert!(best.score > seed.score, "no better tree: {last}");
        // Each tree told before the seed beats the one before it.
        let told = |fs: &[Find]| -> Vec<f64> {
            fs.iter()
                .take_while(|f| f.stage == "trees")
                .map(|f| f.score)
                .collect()
        };
        assert!(told(&finds).is_sorted(), "{:?}", told(&finds));
        assert!(best.tree_alloc.len() <= 10, "{:?}", best.tree_alloc);
        // The rows end at the find's score, and name every passive taken.
        let last_row = best.moves.last().unwrap().score_after;
        assert!((last_row - best.score).abs() < 1e-6 * best.score.abs());
        // Left as it was; then the find put in: PoB has what it said.
        assert_eq!(calc.optimize_facts(None).unwrap().build.dps, before.dps);
        let mut put_in = None;
        for c in best.info().changes() {
            put_in = Some(calc.edit(&c, None).unwrap());
        }
        let planned = put_in.unwrap().build.dps.unwrap();
        let said = best.after.as_ref().unwrap().dps.unwrap();
        assert!((planned - said).abs() < 1e-6 * said, "{planned} vs {said}");

        // Swaps, on the tree just put in.
        let had = best.tree_alloc.clone();
        let always = had[0];
        let swaps = OptimizeRequest {
            goal: "defence".into(),
            points: 0,
            respec: 4,
            keep: 0.0,
            always: vec![always],
            ..ask.clone()
        };
        let (swapped, ..) = run(&mut calc, &swaps, &long);
        assert!(told(&swapped).is_sorted(), "{:?}", told(&swapped));
        for f in &swapped {
            let refunded = had.iter().filter(|id| !f.tree_alloc.contains(id)).count();
            let rows = f
                .moves
                .iter()
                .filter(|m| matches!(m.change, pricer_core::pob::Change::Dealloc { .. }))
                .count();
            assert!(refunded <= 4, "{refunded} refunded");
            assert_eq!(rows, refunded, "{:#?}", f.moves);
            assert!(f.tree_alloc.len() <= had.len());
            assert!(f.tree_alloc.contains(&always));
        }
        // Each of them put in the build: PoB has the numbers it said.
        for f in &swapped {
            let changes = f.info().changes();
            let mut ehp = None;
            for c in &changes {
                ehp = calc.edit(c, None).unwrap().build.ehp;
            }
            // The tree search's own quick calculations once left out the
            // attribute passives on the way, and so did the optimizer's
            // answer (1,161.6 where PoB has 1,179.9).
            let (said, has) = (f.after.as_ref().unwrap().ehp.unwrap(), ehp.unwrap());
            assert!(
                (said - has).abs() < 1e-6 * has,
                "{}: {said} vs {has}",
                f.stage
            );
            for _ in &changes {
                calc.undo(None).unwrap();
            }
        }
        drop(calc);

        // Resumed (in a cache of its own: the first has the plan above).
        let cache2 = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache2.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        let again = LongAsk {
            resume: Some(last.clone()),
            seed: Some(LongSeed::of(seed)),
            ..long.clone()
        };
        // The seed is what it would be with no trees searched before it:
        // the build is put back, or it wouldn't measure what they gain.
        // Its search stops at the first tick after it.
        let seed_of = |calc: &mut Calc, ask: &OptimizeRequest, long: &LongAsk| {
            let mut stages = Vec::new();
            let mut found = None;
            calc.optimize_long_test(ask, None, long, &mut |_| {}, &mut |e| match e {
                LongEvent::Find(f) => {
                    stages.push(f.stage.clone());
                    if f.stage == "seed" {
                        found = Some(f.score);
                    }
                    true
                }
                LongEvent::TriedAgain(_) => true,
                LongEvent::Tick { .. } => found.is_none(),
            })
            .unwrap();
            (found.unwrap(), stages)
        };
        let plain = OptimizeRequest {
            deep_passives: false,
            ..ask.clone()
        };
        let (alone, _) = seed_of(&mut calc, &plain, &long);
        assert!((alone - seed.score).abs() < 1e-9 * alone.abs());
        // Stopped after the first trees but before the seed was in: they
        // aren't searched again, the seed comes straight away.
        let early = first_over.expect("a tick between the first trees and the seed's end");
        let resumed = LongAsk {
            resume: Some(early),
            ..long.clone()
        };
        let (_, stages) = seed_of(&mut calc, &ask, &resumed);
        assert_eq!(stages[0], "seed");

        let mut first = None;
        calc.optimize_long_test(&ask, None, &again, &mut |_| {}, &mut |e| match e {
            LongEvent::Tick { cursor, .. } if cursor["doing"] == "trees" => {
                first = Some(cursor);
                false
            }
            _ => true,
        })
        .unwrap();
        let first = first.expect("back at the trees");
        assert_eq!(first["trees"]["pool"], last["trees"]["pool"]);
        assert!(first["trees"]["round"].as_u64() >= Some(1), "{first}");
    }

    /// The long search keeps the quest rewards picked in the campaign ("one
    /// of two" passives). PoB empties a saved tree's picks when it is put
    /// back a second time, and this search puts trees back all the time:
    /// on Ches's build (2026-12-24) the build's own tree then came out
    /// with less resistance and energy shield, was refused, and no whole
    /// tree was searched; anything found counted without the rewards. Here
    /// the build has +5% fire resistance (a tattoo) and 30% more charm
    /// charges with a slot (a relic); each find put in the build must have
    /// the EHP and DPS it said.
    #[test]
    #[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
    fn the_long_search_keeps_the_quests_picks() {
        use pricer_core::long_search::{Find, LongAsk};
        use pricer_core::optimize::OptimizeRequest;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let plain = std::fs::read_to_string(fixture).unwrap();
        let end = "</PathOfBuilding2>";
        assert!(plain.contains(end));
        let quests = r#"<Tree activeSpec="1"><Spec treeVersion="1_0" classId="9" ascendClassId="0" nodes="7855,22820"><Overrides><VariantOverride nodeId="7855" effectId="47471"/><VariantOverride nodeId="22820" effectId="59392"/></Overrides></Spec></Tree>"#;
        let builds = tempfile::tempdir().unwrap();
        let build = builds.path().join("Quests.xml");
        std::fs::write(&build, plain.replace(end, &format!("{quests}{end}"))).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        // The rewards are in, or the test would check nothing.
        let without = builds.path().join("Plain.xml");
        std::fs::write(&without, &plain).unwrap();
        let bare = calc.load(&without).unwrap().clone();
        let before = calc.load(&build).unwrap().clone();
        assert!(before.ehp > bare.ehp, "{:?} vs {:?}", before.ehp, bare.ehp);

        let ask = OptimizeRequest {
            gems: false,
            items: false,
            rares: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            points: 10,
            respec: 0,
            ..OptimizeRequest::default()
        };
        let long = LongAsk {
            worker: 0,
            workers: 1,
            tick_seconds: Some(1.0),
            ..LongAsk::default()
        };
        let mut finds: Vec<Find> = Vec::new();
        let started = std::time::Instant::now();
        calc.optimize_long_test(&ask, None, &long, &mut |_| {}, &mut |e| match e {
            LongEvent::Find(f) => {
                finds.push(*f);
                true
            }
            LongEvent::TriedAgain(_) => true,
            // The seed too: it is searched after the trees were put back.
            LongEvent::Tick { .. } => {
                !finds.iter().any(|f| f.stage == "seed")
                    && started.elapsed() < Duration::from_secs(300)
            }
        })
        .unwrap();
        assert_eq!(finds[0].stage, "trees");
        assert!(finds.iter().any(|f| f.stage == "seed"));
        for f in &finds {
            let changes = f.info().changes();
            let mut put_in = None;
            for c in &changes {
                put_in = Some(calc.edit(c, None).unwrap().build);
            }
            let (said, has) = (f.after.as_ref().unwrap(), put_in.unwrap());
            for (what, a, b) in [("DPS", said.dps, has.dps), ("EHP", said.ehp, has.ehp)] {
                let (a, b) = (a.unwrap(), b.unwrap());
                assert!((a - b).abs() < 1e-6 * b, "{} {what}: {a} vs {b}", f.stage);
            }
            for _ in &changes {
                calc.undo(None).unwrap();
            }
        }
    }

    /// The long search's smarter stages (Ches, 2026-12-20: "more
    /// intelligent, not just brute forcing every combination"): every
    /// unique alone, every pair (noting those worth more together), then
    /// threes from the candidates only, far fewer than every three. The
    /// stages come in that order, the threes number at most C(40, 3), and
    /// a synergy kept is a pair worth more than its two singles.
    #[test]
    #[ignore]
    fn the_long_search_goes_singles_pairs_then_candidates() {
        use pricer_core::long_search::LongAsk;
        use pricer_core::optimize::OptimizeRequest;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        let ask = OptimizeRequest {
            passives: false,
            rares: false,
            ..OptimizeRequest::default()
        };
        let long = LongAsk {
            worker: 0,
            workers: 1,
            tick_seconds: Some(1.0),
            ..LongAsk::default()
        };
        let mut stages: Vec<String> = Vec::new();
        let mut last = Value::Null;
        let started = std::time::Instant::now();
        calc.optimize_long_test(&ask, None, &long, &mut |_| {}, &mut |e| match e {
            LongEvent::Find(_) => true,
            LongEvent::TriedAgain(_) => true,
            LongEvent::Tick { cursor, .. } => {
                let stage = cursor["doing"].as_str().unwrap_or("").to_owned();
                if stages.last() != Some(&stage) {
                    println!("{:>6.1}s {stage} {cursor}", started.elapsed().as_secs_f64());
                    stages.push(stage.clone());
                }
                last = cursor;
                !(stage == "quads" || stage == "explore")
                    && started.elapsed() < Duration::from_secs(1500)
            }
        })
        .unwrap();
        let order = ["seed", "singles", "pairs", "triples"];
        let mut at = 0;
        for s in &stages {
            if let Some(i) = order.iter().position(|o| o == s) {
                assert!(i >= at, "{s} after {}: {stages:?}", order[at]);
                at = i;
            }
        }
        assert!(
            stages
                .iter()
                .any(|s| s == "triples" || s == "quads" || s == "explore"),
            "never got past the pairs: {stages:?}"
        );
        // The synergies: each a pair, worth more together (`extra` > 0).
        if let Some(list) = last["synergy"].as_array() {
            println!("synergies: {}", list.len());
            for e in list {
                assert!(e["extra"].as_f64().unwrap() > 0.0, "{e}");
                assert_ne!(e["a"], e["b"]);
            }
        }
    }

    /// The exploring goes on for days, a few items put in PoB's list by
    /// each try: they're taken out again after it. They stayed until the
    /// search ended, tens of thousands of them after a day, each bought
    /// rare an item of its own.
    #[test]
    #[ignore]
    fn the_long_search_holds_on_to_no_items_it_tried() {
        use pricer_core::long_search::LongAsk;
        use pricer_core::optimize::OptimizeRequest;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        // Uniques alone, straight to the exploring: many tries a minute.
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
        let long = LongAsk {
            worker: 0,
            workers: 1,
            tick_seconds: Some(1.0),
            resume: Some(json!({ "stage": "explore" })),
            ..LongAsk::default()
        };
        let mut held: Vec<u64> = Vec::new();
        let mut steps = 0;
        calc.optimize_long_test(&ask, None, &long, &mut |_| {}, &mut |e| match e {
            LongEvent::Tick { cursor, .. } => {
                if cursor["doing"] == "explore" {
                    held.push(cursor["held"]["items"].as_u64().unwrap());
                    steps = cursor["anneal"]["step"].as_u64().unwrap_or(0);
                }
                steps < 40
            }
            _ => true,
        })
        .unwrap();
        println!("{steps} tries, items held at each tick: {held:?}");
        // A try under way holds its own: a slot's each, at most.
        let (first, last) = (held[0], *held.last().unwrap());
        assert!(last <= first + 20, "{first} items grew to {last}");
    }

    /// A combination's try keeps its uniques when rares are bought around
    /// it, and one listing is one item: never in two slots. The listing in
    /// hand here came with the seed, as for every worker but the first and
    /// for each start again. Until 2026-12-24 a listing better than the
    /// unique being tried took its slot (the find said it held a unique it
    /// didn't), and the seed's listings, unknown to the worker given them,
    /// were bought a second time.
    #[test]
    #[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
    fn a_long_search_buys_rares_around_the_uniques_it_tries() {
        use pricer_core::long_search::{LongAsk, LongSeed};
        use pricer_core::optimize::{Move, OptimizeRequest, RareSource};
        use pricer_core::pob::{Change, NewItem};
        use pricer_core::trade::FetchResult;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        // Two uniques that do nothing for damage, the only ones priced (a
        // budget leaves the rest out): few combinations, quickly tried.
        let ask = OptimizeRequest {
            gems: false,
            passives: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            rares: true,
            rares_from: RareSource::Trade,
            budget: 10.0,
            keep: 0.0,
            keep_resists: false,
            keep_speed: false,
            keep_mana: false,
            prices: [
                ("Doedre's Damning".to_owned(), 1.0),
                ("Candlemaker".to_owned(), 1.0),
            ]
            .into(),
            ..OptimizeRequest::default()
        };
        // A little better than what's worn, so a try stays within the 2% of
        // the best that has rares bought around it.
        let listing = |id: &str, base: &str| -> FetchResult {
            serde_json::from_value(json!({
                "id": id,
                "listing": {
                    "account": { "name": format!("seller-{id}") },
                    "price": { "amount": 5.0, "currency": "exalted", "type": "~price" },
                },
                "item": {
                    "name": format!("Listing {id}"), "typeLine": base, "baseType": base,
                    "rarity": "Rare", "ilvl": 80, "identified": true,
                    "explicitMods": ["Adds 2 to 3 Physical Damage to Attacks"],
                },
            }))
            .unwrap()
        };
        let (ring, gloves) = (
            listing("ring", "Breach Ring"),
            listing("gloves", "Cultist Gauntlets"),
        );
        let on_sale = [ring.clone(), gloves];
        let mut search = |_: &Value, _: Option<f64>| {
            Ok(RareListings {
                listings: on_sale.iter().map(|f| (f.clone(), Some(5.0))).collect(),
                url: "https://example.invalid/search".into(),
            })
        };
        let bought = Move {
            listing: Some(Box::new(pricer_core::optimize::Bought {
                result: ring,
                url: "https://example.invalid/search".into(),
            })),
            ..serde_json::from_value(json!({
                "kind": "rare", "text": "Buy Listing ring for Ring 1", "gain": "", "score_after": 0.0,
                "price": 5.0,
                "change": { "kind": "add_item", "source": "text", "wear": true, "slot": "Ring 1",
                    "item": "Rarity: RARE\nListing ring\nBreach Ring\nItem Level: 80\nImplicits: 0\n\
                             Adds 2 to 3 Physical Damage to Attacks" },
            }))
            .unwrap()
        };
        // The attributes the worn rings gave, so no try is refused for them.
        let belt: Move = serde_json::from_value(json!({
            "kind": "item", "text": "A belt", "gain": "", "score_after": 0.0,
            "change": { "kind": "add_item", "source": "text", "wear": true, "slot": "Belt",
                "item": "Rarity: RARE\nA belt\nLinen Belt\nItem Level: 80\nImplicits: 0\n+100 to all Attributes" },
        }))
        .unwrap();
        let long = LongAsk {
            workers: 1,
            tick_seconds: Some(1.0),
            seed: Some(LongSeed {
                changes: vec![belt.change.clone(), bought.change.clone()],
                moves: vec![belt, bought],
            }),
            ..LongAsk::default()
        };
        let mut finds = Vec::new();
        let started = std::time::Instant::now();
        calc.optimize_long(
            &ask,
            None,
            &long,
            &mut |_| {},
            &mut |e| match e {
                LongEvent::Find(f) => {
                    finds.push(*f);
                    true
                }
                LongEvent::TriedAgain(_) => true,
                LongEvent::Tick { cursor, .. } => {
                    cursor["doing"] != "explore" && started.elapsed() < Duration::from_secs(100)
                }
            },
            Some(&mut search),
        )
        .unwrap();
        assert!(
            finds.iter().any(|f| f.stage == "pairs"),
            "{} finds",
            finds.len()
        );
        let mut around = 0;
        for f in &finds {
            // What each slot ends up with: its last move.
            let mut held: std::collections::BTreeMap<&str, &Move> = Default::default();
            for m in &f.moves {
                if let Change::AddItem { slot: Some(s), .. } = &m.change {
                    held.insert(s, m);
                }
            }
            println!(
                "{} {} {:?} {:?}",
                f.stage,
                f.score,
                f.combo,
                held.iter().map(|(s, m)| (s, &m.text)).collect::<Vec<_>>()
            );
            for (slot, unique) in &f.combo {
                assert!(
                    matches!(&held[slot.as_str()].change,
                        Change::AddItem { item: NewItem::Unique { name }, .. } if name == unique),
                    "{slot} was to hold {unique}: {:#?}",
                    held[slot.as_str()]
                );
            }
            // A bought rare says whose it is, to go and buy it.
            assert!(
                held.values()
                    .all(|m| m.kind != "rare" || m.listing.is_some()),
                "{held:#?}"
            );
            let mut ids: Vec<&str> = held
                .values()
                .filter_map(|m| m.listing.as_ref())
                .map(|l| l.result.id.as_str())
                .collect();
            let all = ids.len();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), all, "one listing worn twice: {held:#?}");
            // The seed's ring, moved over where a unique took its slot.
            if f.combo.contains_key("Ring 1") {
                around += usize::from(ids.contains(&"ring"));
            }
        }
        assert!(around > 0, "no listing bought around a unique");
    }

    /// Weapon set 2's supports go back to the seed's after each try, as
    /// set 1's do: a try's stayed on until 2026-12-24, so every find after
    /// it was scored with supports its plan didn't have. Each find's plan,
    /// put in as edits, gives the damage it said for both sets.
    #[test]
    #[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
    fn a_long_searchs_finds_hold_for_both_weapon_sets() {
        use pricer_core::long_search::{LongAsk, LongSeed};
        use pricer_core::optimize::{Move, OptimizeRequest, WeaponSets};
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let loaded = calc.load(&build).unwrap().clone();
        let set1 = loaded.skill_named("Fragmentation Rounds");
        let set2 = loaded.skill_named("High Velocity Rounds").unwrap();
        // A support for set 2's skill, for the search to change.
        let support: Change = serde_json::from_value(json!({
            "kind": "add_gem", "group": 2, "name": "Knockback",
        }))
        .unwrap();
        calc.edit(&support, set1).unwrap();
        let ask = OptimizeRequest {
            passives: false,
            rares: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            budget: 10.0,
            keep: 0.0,
            keep_resists: false,
            keep_speed: false,
            keep_mana: false,
            prices: [
                ("Andvarius".to_owned(), 1.0),
                ("Painter's Servant".to_owned(), 1.0),
            ]
            .into(),
            weapon_sets: Some(WeaponSets {
                skill: "High Velocity Rounds".into(),
                main: Some(set2),
                goal: "damage".into(),
                weight: 0.5,
            }),
            ..OptimizeRequest::default()
        };
        // A seed handed over whose supports aren't the best: the first try's
        // polish finds better ones for set 2.
        let seed: Move = serde_json::from_value(json!({
            "kind": "item", "text": "A sash", "gain": "", "score_after": 0.0,
            "change": { "kind": "add_item", "source": "text", "wear": true, "slot": "Belt",
                "item": "Rarity: RARE\nA belt\nLinen Belt\nItem Level: 80\nImplicits: 0\n+100 to all Attributes" },
        }))
        .unwrap();
        let long = LongAsk {
            workers: 1,
            tick_seconds: Some(1.0),
            seed: Some(LongSeed {
                changes: vec![seed.change.clone()],
                moves: vec![seed],
            }),
            ..LongAsk::default()
        };
        let mut finds = Vec::new();
        let started = std::time::Instant::now();
        calc.optimize_long_test(&ask, set1, &long, &mut |_| {}, &mut |e| match e {
            LongEvent::Find(f) => {
                finds.push(*f);
                finds.len() < 4
            }
            LongEvent::TriedAgain(_) => true,
            LongEvent::Tick { .. } => {
                finds.len() < 4 && started.elapsed() < Duration::from_secs(100)
            }
        })
        .unwrap();
        assert!(finds.len() >= 3, "{} finds", finds.len());
        for f in &finds[1..] {
            println!(
                "{} {} {:?}",
                f.score,
                f.stage,
                f.moves.iter().map(|m| &m.text).collect::<Vec<_>>()
            );
            for (skill, said) in [
                (set1, f.after.as_ref().unwrap().dps),
                (
                    Some(set2),
                    f.after.as_ref().unwrap().set2.as_ref().unwrap().dps,
                ),
            ] {
                calc.load(&build).unwrap();
                let mut last = None;
                for c in f.info().changes() {
                    last = Some(calc.edit(&c, skill).unwrap());
                }
                let planned = last.unwrap().build.dps.unwrap();
                let said = said.unwrap();
                println!("{skill:?}: {planned} planned, {said} said");
                assert!(
                    (planned - said).abs() < 1e-6 * said,
                    "{planned} vs {said}: {:#?}",
                    f.moves
                );
                for _ in f.info().changes() {
                    calc.undo(None).unwrap();
                }
            }
        }
    }

    /// The long search aiming at the skill rotation's DPS (Ches asked to
    /// search "poison DPS over my skill rotation"): its seed is the
    /// rotation's number, a find beats it, and the optimizer window's own
    /// Stop (optimize.stop) doesn't end it: only its tick's answer does.
    #[test]
    #[ignore]
    fn the_long_search_aims_at_the_skill_rotation() {
        use pricer_core::long_search::LongAsk;
        use pricer_core::optimize::{OptimizeRequest, ROTATION_GOAL};
        use pricer_core::rotation::{Rotation, Step};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let b = calc.load(&build).unwrap().clone();
        let rotation = Rotation {
            steps: vec![
                Step::new("High Velocity Rounds"),
                Step::new("Fragmentation Rounds"),
            ],
            ..Rotation::default()
        };
        let base_dps = calc
            .work_rotation(&b, &rotation, None)
            .unwrap()
            .result
            .unwrap()
            .dps;
        let ask = OptimizeRequest {
            goal: ROTATION_GOAL.into(),
            passives: false,
            rares: false,
            gems: false,
            rotation: Some(rotation),
            ..OptimizeRequest::default()
        };
        let long = LongAsk {
            worker: 0,
            workers: 1,
            tick_seconds: Some(1.0),
            ..LongAsk::default()
        };
        // The window's Stop, pressed: a long search goes on regardless.
        std::fs::write(stop_file(&calc.calc_dir), "stop").unwrap();
        let mut finds = Vec::new();
        let started = std::time::Instant::now();
        let info = calc
            .optimize_long_test(&ask, None, &long, &mut |_| {}, &mut |e| match e {
                LongEvent::Find(f) => {
                    println!("find: {} {} {:?}", f.stage, f.score, f.combo);
                    finds.push(*f);
                    true
                }
                LongEvent::TriedAgain(_) => true,
                LongEvent::Tick { .. } => {
                    finds.iter().filter(|f| f.stage != "seed").count() < 1
                        && started.elapsed() < Duration::from_secs(900)
                }
            })
            .unwrap();
        assert!(info.stopped, "{:?}", info.notes);
        let seed = &finds[0];
        assert_eq!(seed.stage, "seed");
        // The seed is at least the rotation as it is (it can only gain).
        assert!(
            seed.score >= base_dps * (1.0 - 1e-3),
            "{} vs {base_dps}",
            seed.score
        );
        let found = finds.iter().find(|f| f.stage != "seed").expect("no find");
        assert!(found.score > 0.0 && !found.combo.is_empty(), "{found:?}");
    }

    /// Rares: rares alone on the fixture's build. Each rare has at most
    /// three prefixes and three suffixes, no two of a family (its lines
    /// differ), asks for no more than the character's level, reads as
    /// the game's copy, and the plan gives what the search said.
    /// Ches (2026-12-19): hovering a gem's row in the optimizer's change
    /// list shows PoB's own text for the gem, and an item's tooltip says
    /// what PoB finds the item changes. The fixture's skill has no
    /// supports, so one is put in first for the search to replace.
    #[test]
    #[ignore]
    fn the_optimizers_moves_carry_pobs_tooltips() {
        use pricer_core::optimize::{Move, OptimizeRequest};
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        calc.edit(
            &Change::AddGem {
                group: 1,
                name: "Brutality I".into(),
                replace: None,
            },
            None,
        )
        .unwrap();
        let ask = OptimizeRequest {
            points: 0,
            ..OptimizeRequest::default()
        };
        let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        let gems: Vec<&Move> = info.moves.iter().filter(|m| m.kind == "gem").collect();
        assert!(!gems.is_empty(), "{:#?}", info.moves);
        for m in &gems {
            let Change::AddGem { name, .. } = &m.change else {
                panic!("{m:?}")
            };
            println!("{:#?}", m.tip);
            let first = m.tip.first().map(|l| pricer_core::sheet::plain(l));
            assert_eq!(first.as_deref(), Some(name.as_str()), "{:?}", m.tip);
            assert!(m.tip.len() > 3, "{:?}", m.tip);
        }
        let items: Vec<&Move> = info
            .moves
            .iter()
            .filter(|m| pricer_core::inventory::change_item(&m.change).is_some())
            .collect();
        assert!(!items.is_empty(), "{:#?}", info.moves);
        for m in &items {
            assert!(!m.lines.is_empty(), "{m:?}");
            // A unique's mods come with it (the change names it only).
            if matches!(
                &m.change,
                Change::AddItem {
                    item: pricer_core::pob::NewItem::Unique { .. },
                    ..
                }
            ) {
                let shown = pricer_core::inventory::move_item(m).unwrap();
                assert!(!shown.mods.is_empty(), "{m:?}");
            }
        }
        // Neither on a passive's move.
        for m in info.moves.iter().filter(|m| m.is_passive()) {
            assert!(m.lines.is_empty() && m.tip.is_empty(), "{m:?}");
        }
    }

    #[test]
    #[ignore]
    fn the_optimizer_makes_rares() {
        use pricer_core::optimize::OptimizeRequest;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        let facts = calc.optimize_facts(None).unwrap();
        let level = facts.level.unwrap_or(100);
        let ask = OptimizeRequest {
            gems: false,
            items: false,
            rares: true,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            passives: false,
            // The crafted way (bought is the default; see the next test).
            rares_from: pricer_core::optimize::RareSource::Craft,
            ..OptimizeRequest::default()
        };
        let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        let rares: Vec<_> = info.moves.iter().filter_map(|m| m.rare.as_ref()).collect();
        assert!(!rares.is_empty(), "{:#?}", info.moves);
        assert!(info.moves.iter().all(|m| m.kind == "rare"));
        for rare in &rares {
            println!("{}\n", rare.game_text());
            let count = |k: &str| rare.mods.iter().filter(|m| m.kind == k).count();
            assert!(count("prefix") <= 3 && count("suffix") <= 3, "{rare:?}");
            assert!(rare.level <= level, "{rare:?} for level {level}");
            let item = pricer_core::parse(&rare.game_text()).unwrap();
            assert_eq!(item.base_type.as_deref(), Some(rare.base.as_str()));
            assert!(item.unparsed_lines.is_empty(), "{:?}", item.unparsed_lines);
        }
        let after = info.after.as_ref().unwrap().dps.unwrap();
        let mut last = None;
        for change in info.changes() {
            last = Some(calc.edit(&change, None).unwrap());
        }
        let planned = last.unwrap().build.dps.unwrap();
        assert!(
            (planned - after).abs() < 1e-6 * after,
            "{planned} vs {after}"
        );
    }

    /// A bought item gets the worn one's runes and anoint copied onto it
    /// (PoB's Trader's "Copy Current"), but in the game they'd have to be
    /// bought again: their price counts with the listing's against the
    /// slot's budget (Ches, 2026-12-19), and when the two together are
    /// over it, the listing is tried as it comes, without the copies.
    #[test]
    #[ignore]
    fn the_optimizer_counts_what_it_copies_onto_a_bought_item() {
        use pricer_core::optimize::OptimizeRequest;
        use pricer_core::pob::Change;
        use pricer_core::trade::FetchResult;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        // A crossbow far better than the worn one (which has two Greater
        // Iron Runes), its two sockets empty, at 40 exalted.
        let bow: FetchResult = serde_json::from_value(json!({
            "id": "bow",
            "listing": {
                "account": { "name": "seller" },
                "price": { "amount": 40.0, "currency": "exalted", "type": "~price" },
            },
            "item": {
                "name": "Listing bow", "typeLine": "Elegant Crossbow",
                "baseType": "Elegant Crossbow", "rarity": "Rare", "ilvl": 80,
                "identified": true, "sockets": [{"group": 0}, {"group": 1}],
                "explicitMods": ["Adds 80 to 140 Physical Damage",
                                 "300% increased Physical Damage"],
            },
        }))
        .unwrap();
        let ask = |budget: Option<f64>| OptimizeRequest {
            gems: false,
            items: false,
            rares: true,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            passives: false,
            prices: [("Greater Iron Rune".to_owned(), 5.0)].into(),
            slot_budgets: budget
                .map(|b| [("Weapon 1".to_owned(), b)].into())
                .unwrap_or_default(),
            ..OptimizeRequest::default()
        };
        let mut run = |ask: &OptimizeRequest| {
            let mut search = |_: &Value, _: Option<f64>| {
                Ok(RareListings {
                    listings: vec![(bow.clone(), Some(40.0))],
                    url: "https://example.invalid/search".into(),
                })
            };
            let info = calc
                .optimize_with(ask, None, &mut |_| {}, Some(&mut search))
                .unwrap();
            println!("{:#?}", info.moves);
            let m = info
                .moves
                .iter()
                .find(|m| m.kind == "rare")
                .cloned()
                .expect("the crossbow bought");
            let Change::AddItem {
                item: pricer_core::pob::NewItem::Text { item },
                ..
            } = &m.change
            else {
                panic!("{:?}", m.change)
            };
            (m.price, item.clone())
        };
        // No budget: the worn runes copied on, and their price counted.
        let (price, text) = run(&ask(None));
        assert!(text.contains("Rune: Greater Iron Rune"), "{text}");
        assert_eq!(price, Some(50.0));
        // 45 for the slot: 40 + 10 is over, so the crossbow as it comes.
        let (price, text) = run(&ask(Some(45.0)));
        assert!(!text.contains("Greater Iron Rune"), "{text}");
        assert_eq!(price, Some(40.0));
        // 60: room for both.
        let (price, text) = run(&ask(Some(60.0)));
        assert!(text.contains("Rune: Greater Iron Rune"), "{text}");
        assert_eq!(price, Some(50.0));
    }

    /// Bought rares (the default): every slot's search goes to the app
    /// once a run, whatever the rounds; the best listing is bought, said
    /// with its listing; one listing (found by both rings' searches) goes
    /// in one slot only; and the plan gives what the search said. A search
    /// failing for good stops the asking, with a note.
    #[test]
    #[ignore]
    fn the_optimizer_buys_rares() {
        use pricer_core::optimize::OptimizeRequest;
        use pricer_core::trade::FetchResult;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        let ask = OptimizeRequest {
            gems: false,
            items: false,
            rares: true,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            passives: false,
            // A slot's budget goes with its search; a slot left alone
            // isn't searched (the window's inventory, 2026-12-19).
            slot_budgets: [("Weapon 1".to_owned(), 1000.0)].into(),
            skip_slots: vec!["Ring 2".into()],
            ..OptimizeRequest::default()
        };
        // Every search finds the same: a crossbow far better than the one
        // worn, and a ring (either ring slot takes it).
        let listing = |id: &str, base: &str, price: f64, mods: &[&str]| -> FetchResult {
            serde_json::from_value(json!({
                "id": id,
                "listing": {
                    "account": { "name": format!("seller-{id}") },
                    "price": { "amount": price, "currency": "exalted", "type": "~price" },
                },
                "item": {
                    "name": format!("Listing {id}"), "typeLine": base, "baseType": base,
                    "rarity": "Rare", "ilvl": 80, "identified": true, "explicitMods": mods,
                },
            }))
            .unwrap()
        };
        let found = [
            listing(
                "bow",
                "Elegant Crossbow",
                40.0,
                &[
                    "Adds 80 to 140 Physical Damage",
                    "300% increased Physical Damage",
                    // As the worn one has: a level more costs mana, and
                    // since PoB 0.28 (1.0.1 made the fixture's skill
                    // cheaper) the worn one only just keeps up, so the
                    // mana guard would refuse this one.
                    "+6 to Level of all Attack Skills",
                ],
            ),
            listing(
                "ring",
                "Breach Ring",
                5.0,
                &[
                    "Adds 20 to 35 Physical Damage to Attacks",
                    "+60 to all Attributes",
                    "+60% to all Elemental Resistances",
                    "+40% to Chaos Resistance",
                ],
            ),
        ];
        let mut queries = Vec::new();
        let mut budgets = Vec::new();
        let mut search = |q: &Value, budget: Option<f64>| {
            queries.push(q.clone());
            budgets.push(budget);
            Ok(RareListings {
                listings: found.iter().map(|f| (f.clone(), Some(1.0))).collect(),
                url: "https://example.invalid/search".into(),
            })
        };
        let info = calc
            .optimize_with(&ask, None, &mut |_| {}, Some(&mut search))
            .unwrap();
        println!("{:#?}\n{:?}", info.moves, info.notes);
        let bought: Vec<_> = info
            .moves
            .iter()
            .filter_map(|m| m.listing.as_ref())
            .collect();
        assert!(!bought.is_empty(), "{:#?} {:?}", info.moves, info.notes);
        assert!(
            info.moves
                .iter()
                .all(|m| m.kind == "rare" && m.listing.is_some())
        );
        assert!(bought.iter().any(|b| b.result.id == "bow"), "{bought:?}");
        // The ring listing, found by both rings' searches, bought once.
        assert!(bought.iter().filter(|b| b.result.id == "ring").count() <= 1);
        assert!(
            bought
                .iter()
                .all(|b| b.url == "https://example.invalid/search")
        );
        // One search a slot, however many rounds: no slot asked twice.
        let slots = 12;
        assert!(
            !queries.is_empty() && queries.len() <= slots,
            "{}",
            queries.len()
        );
        assert!(queries.iter().all(|q| q["stats"][0]["type"] == "weight"));
        // Weapon 1's search had its budget; the others none.
        assert_eq!(
            budgets.iter().filter(|b| **b == Some(1000.0)).count(),
            1,
            "{budgets:?}"
        );
        assert!(budgets.iter().all(|b| b.is_none() || *b == Some(1000.0)));
        assert!(
            info.moves.iter().all(|m| !matches!(&m.change,
                pricer_core::pob::Change::AddItem { slot: Some(s), .. } if s == "Ring 2")),
            "{:#?}",
            info.moves
        );
        let after = info.after.as_ref().unwrap().dps.unwrap();
        let mut last = None;
        for change in info.changes() {
            last = Some(calc.edit(&change, None).unwrap());
        }
        let planned = last.unwrap().build.dps.unwrap();
        assert!(
            (planned - after).abs() < 1e-6 * after,
            "{planned} vs {after}"
        );
        calc.undo(None).ok();
        // Not signed in (or any failure for good): asked once, then no more.
        calc.load(&build).unwrap();
        let mut asked = 0;
        let mut refused = |_: &Value, _: Option<f64>| {
            asked += 1;
            Err(RareSearchError {
                message: "not signed in".into(),
                again: false,
            })
        };
        let info = calc
            .optimize_with(&ask, None, &mut |_| {}, Some(&mut refused))
            .unwrap();
        assert_eq!(asked, 1);
        assert!(info.moves.is_empty());
        assert!(
            info.notes.iter().any(|n| n.contains("not signed in")),
            "{:?}",
            info.notes
        );
    }

    /// The optimizer's "points unspent" for a character mid-campaign
    /// counts only the books of quests it has reached. Ches (2026-12-18),
    /// level 37 with 46 passives and none left in game, was offered
    /// "all 14 you have unspent": every book of the campaign (24 points)
    /// was counted, not the 10 of the quests up to area level 37.
    #[test]
    #[ignore]
    fn unspent_points_count_only_the_books_reached() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        // The fixture, made a level 37 character with nothing allocated.
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let xml =
            std::fs::read_to_string(fixture)
                .unwrap()
                .replacen(r#"level="90""#, r#"level="37""#, 1);
        let build = cache.path().join("level37.xml");
        std::fs::write(&build, xml).unwrap();
        calc.load(&build).unwrap();
        let facts = calc.optimize_facts(None).unwrap();
        assert_eq!(facts.used_points, Some(0));
        // 36 from levels and the books of the quests reached. PoB 0.26
        // lists each quest's book (QuestRewards): five at area level 37 or
        // below (Crowbell 10, Una's Lute 12, Kabala 25, The Final Letter
        // 28, Mighty Silverfist 34), 10 points. PoB 0.27 dropped that list
        // (quest rewards became tree nodes) and keeps only its acts table
        // (Build.lua `acts`: 8 points by level 33, 12 by 46): 8. Either
        // way the books count: with neither (0.27 read as 0.26) it was 36.
        let books = facts.spare_points.unwrap() as i64 - 36;
        assert!(books == 10 || books == 8, "{books} points from books");

        // Weapon set passives: a point spent in one set buys a node in
        // each, so only the most-used set costs points (PoB's
        // EstimatePlayerProgress). A level 37 Assassin's tree (Ches's, as
        // it was on 2026-12-17) with four of its end passives moved into
        // the weapon sets, two in each: two points fewer spent.
        let xml = std::fs::read_to_string(&build).unwrap().replacen(
            "</PathOfBuilding2>",
            r#"<Tree activeSpec="1"><Spec treeVersion="1_0" classId="4" ascendClassId="1"
                nodes="535,3418,4346,5162,5655,7576,10364,11604,12237,12925,13724,16387,16705,17088,17367,20236,20677,22050,24647,24958,25226,25809,30634,33463,33866,34621,36479,36778,39964,40171,40462,41601,41877,42596,42857,44360,44683,45304,48198,49220,51741,53941,55982,56045,58915,61196,63064,64667,65437">
                <WeaponSet1 nodes="39964,45304"/><WeaponSet2 nodes="40171,53941"/>
            </Spec></Tree></PathOfBuilding2>"#,
            1,
        );
        std::fs::write(&build, xml).unwrap();
        calc.load(&build).unwrap();
        let facts = calc.optimize_facts(None).unwrap();
        let used = facts.used_points.unwrap();
        assert!((40..=48).contains(&used), "{used}");
        assert_eq!(
            facts.spare_points,
            Some((36 + books) as u32 - (used - 2)),
            "{used} allocated"
        );
    }

    /// Swaps: on a tree spent badly (passives far from the skill's
    /// damage), passives only, no points to spend, refunds allowed: it
    /// proposes refunds and passives instead, more than one swap, and the
    /// plan gives what it said.
    #[test]
    #[ignore]
    fn the_optimizer_swaps_passives() {
        use pricer_core::optimize::OptimizeRequest;
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        calc.load(&build).unwrap();
        let only_passives = OptimizeRequest {
            gems: false,
            items: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            // Rares (PR 118, on by default) left out: this test is of the rest.
            rares: false,
            ..OptimizeRequest::default()
        };
        // A tree spent for defence first.
        let defence = calc
            .optimize(
                &OptimizeRequest {
                    goal: "defence".into(),
                    points: 20,
                    respec: 0,
                    ..only_passives.clone()
                },
                None,
                &mut |_| {},
            )
            .unwrap();
        for change in defence.changes() {
            calc.edit(&change, None).unwrap();
        }
        let before = calc.optimize_facts(None).unwrap().build.dps.unwrap();
        // Every allocated passive may go, as the window starts it.
        let used = calc.optimize_facts(None).unwrap().used_points.unwrap();
        assert!(used >= 15, "{used}");
        let ask = OptimizeRequest {
            points: 0,
            respec: used,
            ..only_passives.clone()
        };
        let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        println!("{:#?} {:?}", info.moves, info.notes);
        let refunds = info.moves.iter().filter(|m| m.kind == "respec").count();
        let taken = info.moves.iter().filter(|m| m.kind == "passive").count();
        assert!(
            refunds >= 2 && taken >= 2,
            "{refunds} refunds, {taken} taken"
        );
        assert!(refunds as u32 <= used);
        let after = info.after.as_ref().unwrap().dps.unwrap();
        assert!(after > before, "{after} vs {before}");
        // The tree goes in at once, as the search ended it.
        assert!(
            matches!(info.changes().first(), Some(Change::SetTree { nodes, .. }) if *nodes == info.tree_alloc),
            "{:?}",
            info.changes()
        );
        let mut last = None;
        for change in info.changes() {
            last = Some(calc.edit(&change, None).unwrap());
        }
        let planned = last.unwrap().build.dps.unwrap();
        assert_eq!(calc.tree_alloc(None).unwrap().alloc, info.tree_alloc);
        // Put in the plan, every point is still spent: no passive left out.
        let facts = calc.optimize_facts(None).unwrap();
        assert_eq!(facts.used_points, Some(used), "{:?}", facts.spare_points);
        assert!(
            (planned - after).abs() < 1e-6 * after,
            "{planned} vs {after}"
        );
    }

    /// A passive swap's rows each show their own gain. The search refunds
    /// passives first (the score drops), then buys; a passive bought
    /// through refunded ones ("+6 on the way") took them back inside its
    /// own row, gaining from the low point, while their refund rows were
    /// hidden as undone. Ches (2026-12-18) saw "Allocate Ambush Damage"
    /// at +13,580, +184% of start, for a passive worth +10%. Here a tree
    /// spent for damage is swapped for damage: its refunds cost damage
    /// and the paths go back through them.
    #[test]
    #[ignore]
    fn a_passive_swaps_rows_add_up_to_what_it_gained() {
        use pricer_core::optimize::OptimizeRequest;
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        calc.load(&build).unwrap();
        let only_passives = OptimizeRequest {
            gems: false,
            items: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            rares: false,
            ..OptimizeRequest::default()
        };
        let spent = calc
            .optimize(
                &OptimizeRequest {
                    goal: "damage".into(),
                    points: 20,
                    respec: 0,
                    ..only_passives.clone()
                },
                None,
                &mut |_| {},
            )
            .unwrap();
        for change in spent.changes() {
            calc.edit(&change, None).unwrap();
        }
        let used = calc.optimize_facts(None).unwrap().used_points.unwrap();
        let info = calc
            .optimize(
                &OptimizeRequest {
                    goal: "damage".into(),
                    points: 0,
                    respec: used,
                    ..only_passives.clone()
                },
                None,
                &mut |_| {},
            )
            .unwrap();
        let steps = info.step_gains();
        for (i, m) in info.moves.iter().enumerate() {
            println!(
                "{} {:>10.2} {} {}",
                if info.undone(i) { "hidden" } else { "shown " },
                steps[i],
                m.gain,
                m.text
            );
        }
        assert!(
            info.moves.iter().any(|m| m.kind == "respec"),
            "no swap made"
        );
        // No refund row for a passive the end tree has: it was bought back.
        for m in &info.moves {
            if let Change::Dealloc { node } = m.change {
                assert!(
                    !info.tree_alloc.contains(&node),
                    "{} is in the end tree",
                    m.text
                );
            }
        }
        // The rows shown add up to the whole gain.
        let shown: f64 = (0..info.moves.len())
            .filter(|&i| !info.undone(i))
            .map(|i| steps[i])
            .sum();
        let whole = info.after.as_ref().unwrap().score - info.before.as_ref().unwrap().score;
        assert!(
            (shown - whole).abs() <= 1e-6 * whole.abs().max(1.0),
            "rows shown add up to {shown}, the search gained {whole}"
        );
        // A passive's row is what it adds to the tree as it stood, with
        // the refunds before it: no more than the whole swap's gain plus
        // what the refunds that stand cost (each refund row's loss).
        let lost: f64 = info
            .moves
            .iter()
            .zip(&steps)
            .filter(|(m, _)| m.kind == "respec")
            .map(|(_, s)| -s.min(0.0))
            .sum();
        for (m, s) in info.moves.iter().zip(&steps) {
            if m.kind == "passive" {
                assert!(*s <= whole + lost + 1e-6, "{} gains {s}", m.text);
            }
        }
    }

    /// The optimizer's anoints on PoB's own source: with recipes for every
    /// notable, it anoints the amulet worn, and the edit it gives makes the
    /// same numbers in the plan.
    #[test]
    #[ignore]
    fn the_optimizer_anoints_the_amulet() {
        use pricer_core::optimize::OptimizeRequest;
        use pricer_core::pob::{Change, NewItem};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let calc_dir = cache.path().join("pob-calc");
        std::fs::create_dir_all(&calc_dir).unwrap();
        // A recipe for every node of PoB's tree (only notables are offered).
        let tree =
            std::fs::read_to_string(Path::new(&dir).join("src/TreeData/1_0/tree.lua")).unwrap();
        let recipes: serde_json::Map<String, Value> = tree
            .split("stringId=\"")
            .skip(1)
            .filter_map(|rest| rest.split_once('"').map(|(id, _)| id.to_owned()))
            .map(|id| (id, json!(["Ire", "Guilt", "Greed"])))
            .collect();
        assert!(recipes.len() > 1000, "{}", recipes.len());
        std::fs::write(
            crate::game_data::anoints_file(&calc_dir),
            serde_json::to_vec(&recipes).unwrap(),
        )
        .unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &calc_dir).unwrap();
        calc.load(&build).unwrap();
        let amulet = "Rarity: RARE\nDoom Charm\nCrimson Amulet\n--------\nItem Level: 80\n--------\n+50 to maximum Life\n";
        let worn = calc
            .edit(
                &Change::AddItem {
                    item: NewItem::Text {
                        item: amulet.into(),
                    },
                    wear: true,
                    slot: Some("Amulet".into()),
                    active: false,
                },
                None,
            )
            .unwrap();
        let before = worn.build.dps.unwrap();
        let ask = OptimizeRequest {
            gems: false,
            items: false,
            passives: false,
            jewels: false,
            socketables: false,
            flasks: false,
            // Rares (PR 118, on by default) left out: this test is of the rest.
            rares: false,
            ..OptimizeRequest::default()
        };
        let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        println!("{:#?} {:?}", info.moves, info.notes);
        assert_eq!(info.moves.len(), 1, "{:?}", info.moves);
        let m = &info.moves[0];
        assert_eq!(m.kind, "anoint");
        assert_eq!(m.kind_label(), "Anoint");
        assert!(
            m.text
                .starts_with("Anoint Doom Charm, Crimson Amulet with "),
            "{}",
            m.text
        );
        let Change::EditItem { item, .. } = &m.change else {
            panic!("{:?}", m.change)
        };
        assert!(item.contains("Allocates "), "{item}");
        let after = info.after.as_ref().unwrap().dps.unwrap();
        assert!(after > before, "{after} vs {before}");
        // The anoint's emotions count against the amulet's budget (Ches,
        // 2026-12-19), by poe.ninja's prices: three at 20 is over 50, three
        // at 10 isn't, and unpriced isn't tried. The names are the ones
        // poe.ninja has (checked in its Delirium answer, 2026-12-23): the
        // test had made-up "Distilled Ire"s, and so did the driver, so no
        // anoint was ever priced in the real app.
        let emotions = |each: f64| -> std::collections::BTreeMap<String, f64> {
            [
                "Diluted Liquid Ire",
                "Diluted Liquid Guilt",
                "Diluted Liquid Greed",
            ]
            .iter()
            // The Ancient ones are other items, no anoint's: were they
            // counted, 0.01 each would fit any budget.
            .flat_map(|n| [((*n).to_owned(), each), (format!("Ancient {n}"), 0.01)])
            .collect()
        };
        let budget = || [("Amulet".to_owned(), 50.0)].into();
        let dear = OptimizeRequest {
            currency: "exalted".into(),
            prices: emotions(20.0),
            slot_budgets: budget(),
            ..ask.clone()
        };
        let out = calc.optimize(&dear, None, &mut |_| {}).unwrap();
        assert!(out.moves.is_empty(), "{:#?}", out.moves);
        // Nothing was tried, and it says why, once: Ches (2026-12-23) got
        // 0 calculations and "Nothing it tried gains", as if no anoint
        // were worth having.
        assert_eq!(out.tried, 0);
        assert_eq!(
            out.notes,
            [
                "Anoints weren't tried on Amulet: the cheapest costs 60 exalted, over the slot's \
              budget (50 exalted)."
            ]
        );
        let cheap = OptimizeRequest {
            prices: emotions(10.0),
            slot_budgets: budget(),
            ..ask.clone()
        };
        let out = calc.optimize(&cheap, None, &mut |_| {}).unwrap();
        assert_eq!(out.moves.len(), 1, "{:#?}", out.moves);
        assert_eq!(out.moves[0].price, Some(30.0));
        let unpriced = OptimizeRequest {
            slot_budgets: budget(),
            ..ask.clone()
        };
        let out = calc.optimize(&unpriced, None, &mut |_| {}).unwrap();
        assert!(out.moves.is_empty(), "{:#?}", out.moves);
        assert_eq!(out.notes.len(), 1, "{:?}", out.notes);
        assert!(out.notes[0].contains("prices for them are missing"));
        let left_alone = OptimizeRequest {
            skip_slots: vec!["Amulet".into()],
            ..ask.clone()
        };
        let out = calc.optimize(&left_alone, None, &mut |_| {}).unwrap();
        assert_eq!(
            out.notes,
            ["Anoints weren't tried: the Amulet slot is set to be left alone."]
        );
        let planned = calc.edit(&m.change, None).unwrap().build.dps.unwrap();
        assert!(
            (planned - after).abs() < 1e-6 * after,
            "{planned} vs {after}"
        );
        // Anointed now: the same notable isn't tried again.
        let again = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        assert!(
            again.moves.iter().all(|n| n.text != m.text),
            "{:?}",
            again.moves
        );
    }

    /// With uniques and anoints both searched, a unique amulet the search
    /// puts in is anointed too (its own move carries the anoint), and
    /// playing the moves in order gives the search's numbers.
    #[test]
    #[ignore]
    fn the_optimizer_anoints_a_unique_it_put_in() {
        use pricer_core::optimize::OptimizeRequest;
        use pricer_core::pob::{Change, NewItem};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let calc_dir = cache.path().join("pob-calc");
        std::fs::create_dir_all(&calc_dir).unwrap();
        let tree =
            std::fs::read_to_string(Path::new(&dir).join("src/TreeData/1_0/tree.lua")).unwrap();
        let recipes: serde_json::Map<String, Value> = tree
            .split("stringId=\"")
            .skip(1)
            .filter_map(|rest| rest.split_once('"').map(|(id, _)| id.to_owned()))
            .map(|id| (id, json!(["Ire", "Guilt", "Greed"])))
            .collect();
        std::fs::write(
            crate::game_data::anoints_file(&calc_dir),
            serde_json::to_vec(&recipes).unwrap(),
        )
        .unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &calc_dir).unwrap();
        calc.load(&build).unwrap();
        // A plain amulet worn: a unique beats it, then the unique is anointed.
        let amulet = "Rarity: RARE\nDoom Charm\nCrimson Amulet\n--------\nItem Level: 80\n--------\n+5 to maximum Life\n";
        calc.edit(
            &Change::AddItem {
                item: NewItem::Text {
                    item: amulet.into(),
                },
                wear: true,
                slot: Some("Amulet".into()),
                active: false,
            },
            None,
        )
        .unwrap();
        let ask = OptimizeRequest {
            gems: false,
            passives: false,
            jewels: false,
            socketables: false,
            flasks: false,
            // Rares (PR 118, on by default) left out: this test is of the rest.
            rares: false,
            ..OptimizeRequest::default()
        };
        let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        println!("{:#?} {:?}", info.moves, info.notes);
        let amulet_move = info
            .moves
            .iter()
            .find(|m| matches!(&m.change, Change::AddItem { slot: Some(s), .. } if s == "Amulet"))
            .expect("a unique amulet put in");
        assert!(
            amulet_move.text.contains(", anointed with "),
            "{}",
            amulet_move.text
        );
        let Change::AddItem {
            item: NewItem::Text { item },
            ..
        } = &amulet_move.change
        else {
            panic!("{:?}", amulet_move.change)
        };
        assert!(item.contains("Allocates "), "{item}");
        assert!(
            info.moves.iter().all(|m| m.kind != "anoint"),
            "the anoint is the unique's own move: {:?}",
            info.moves
        );
        let after = info.after.as_ref().unwrap().dps.unwrap();
        let mut planned = 0.0;
        for m in &info.moves {
            planned = calc.edit(&m.change, None).unwrap().build.dps.unwrap();
        }
        assert!(
            (planned - after).abs() < 1e-6 * after,
            "{planned} vs {after}"
        );
    }

    /// A flask or charm put in counted as kept up (the optimizer's flask
    /// moves tick its slot, as PoB's own tick does), then undone: the slot
    /// is as it was. PoB's own undo keeps only the items and their sets,
    /// not the slot's tick, so the item worn there before stayed counted as
    /// kept up after the undo. Eighth audit, finding 4.
    #[test]
    #[ignore]
    fn a_flask_counted_as_kept_up_is_undone_with_it() {
        use pricer_core::optimize::OptimizeRequest;
        use pricer_core::pob::{Change, NewItem};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        // A belt with charm slots (the fixture has none), as in
        // the_optimizer_tries_jewels_and_socketables.
        calc.edit(
            &Change::AddItem {
                item: NewItem::Text {
                    item: "Rarity: RARE\nTest Cord\nRawhide Belt\nImplicits: 2\n\
                           Has 3 Charm Slot\n30% increased Life Recovery from Flasks\n"
                        .into(),
                },
                wear: true,
                slot: Some("Belt".into()),
                active: false,
            },
            None,
        )
        .unwrap();
        // A flask or charm whose being kept up adds to this build's defence.
        let info = calc
            .optimize(
                &OptimizeRequest {
                    gems: false,
                    items: false,
                    anoints: false,
                    passives: false,
                    jewels: false,
                    socketables: false,
                    rares: false,
                    flasks: true,
                    goal: "defence".into(),
                    ..OptimizeRequest::default()
                },
                None,
                &mut |_| {},
            )
            .unwrap();
        let m = info.moves.first().expect("a flask or charm");
        let Change::AddItem {
            item, slot, active, ..
        } = &m.change
        else {
            panic!("{:?}", m.change)
        };
        assert!(*active, "{:?}", m.change);
        // The same item worn first, not ticked.
        let off = calc
            .edit(
                &Change::AddItem {
                    item: item.clone(),
                    wear: true,
                    slot: slot.clone(),
                    active: false,
                },
                None,
            )
            .unwrap()
            .build
            .ehp
            .unwrap();
        let on = calc.edit(&m.change, None).unwrap().build.ehp.unwrap();
        assert!(on > off, "kept up adds: {on} vs {off}");
        let undone = calc.undo(None).unwrap().build.ehp.unwrap();
        assert!(
            (undone - off).abs() <= 1e-6 * off,
            "after the undo the slot is as it was: {undone} vs {off} (kept up: {on})"
        );
        // And the redo ticks it again.
        let redone = calc.redo(None).unwrap().build.ehp.unwrap();
        assert!((redone - on).abs() <= 1e-6 * on, "{redone} vs {on}");
    }

    /// The optimizer's jewels and socketables on PoB's own source: a unique
    /// jewel in an allocated socket, runes in the gloves' empty sockets;
    /// the edits it gives make the same numbers in the plan.
    #[test]
    #[ignore]
    fn the_optimizer_tries_jewels_and_socketables() {
        use pricer_core::optimize::OptimizeRequest;
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        let only = OptimizeRequest {
            gems: false,
            items: false,
            anoints: false,
            passives: false,
            jewels: false,
            socketables: false,
            flasks: false,
            // Rares (PR 118, on by default) left out: this test is of the rest.
            rares: false,
            // The fixture's worn gear only just keeps up its mana since PoB
            // 0.28 (1.0.1 made its skill cheaper), so with this on, every
            // jewel with attack speed would be refused.
            keep_mana: false,
            ..OptimizeRequest::default()
        };
        // No socket allocated: no jewel tried.
        let none = calc
            .optimize(
                &OptimizeRequest {
                    jewels: true,
                    ..only.clone()
                },
                None,
                &mut |_| {},
            )
            .unwrap();
        assert!(none.moves.is_empty(), "{:?}", none.moves);
        calc.edit(
            &Change::Alloc {
                node: 60735,
                attribute: None,
                weapon_set: None,
            },
            None,
        )
        .unwrap();
        let info = calc
            .optimize(
                &OptimizeRequest {
                    jewels: true,
                    ..only.clone()
                },
                None,
                &mut |_| {},
            )
            .unwrap();
        println!("{:#?} {:?}", info.moves, info.notes);
        let m = info.moves.first().expect("a jewel");
        assert_eq!(m.kind, "jewel");
        assert!(m.text.ends_with(" in the jewel socket 60735"), "{}", m.text);
        assert!(
            matches!(&m.change, Change::AddItem { slot: Some(s), .. } if s == "Jewel 60735"),
            "{:?}",
            m.change
        );
        let mut last = None;
        for change in info.changes() {
            last = Some(calc.edit(&change, None).unwrap());
        }
        let after = info.after.as_ref().unwrap().dps.unwrap();
        let planned = last.unwrap().build.dps.unwrap();
        assert!(
            (planned - after).abs() < 1e-6 * after,
            "{planned} vs {after}"
        );

        // Unique flasks and charms, counted as kept up; the plan the same.
        // A belt with charm slots first (the fixture has none); none adds
        // to this build's damage, so its defence is asked.
        calc.edit(
            &Change::AddItem {
                item: pricer_core::pob::NewItem::Text {
                    item: "Rarity: RARE\nTest Cord\nRawhide Belt\nImplicits: 2\n\
                           Has 3 Charm Slot\n30% increased Life Recovery from Flasks\n"
                        .into(),
                },
                wear: true,
                slot: Some("Belt".into()),
                active: false,
            },
            None,
        )
        .unwrap();
        let info = calc
            .optimize(
                &OptimizeRequest {
                    flasks: true,
                    goal: "defence".into(),
                    ..only.clone()
                },
                None,
                &mut |_| {},
            )
            .unwrap();
        println!("{:#?} {:?}", info.moves, info.notes);
        let m = info.moves.first().expect("a flask or charm");
        assert_eq!(m.kind, "flask");
        assert!(m.text.ends_with("(counted as kept up)"), "{}", m.text);
        assert!(
            matches!(&m.change, Change::AddItem { active: true, slot: Some(s), .. }
                if s.starts_with("Flask") || s.starts_with("Charm")),
            "{:?}",
            m.change
        );
        let mut last = None;
        for change in info.changes() {
            last = Some(calc.edit(&change, None).unwrap());
        }
        let after = info.after.as_ref().unwrap().ehp.unwrap();
        let planned = last.unwrap().build.ehp.unwrap();
        assert!(
            (planned - after).abs() < 1e-6 * after,
            "{planned} vs {after}"
        );

        // The gloves with two empty sockets: runes put in.
        let items = calc.items(None).unwrap();
        let gloves = items.items.iter().find(|i| i.id == 11).unwrap();
        let empty =
            pricer_core::pob_items::set_sockets(&gloves.raw, &["None".into(), "None".into()]);
        let empty = calc.item_text(&empty).unwrap();
        calc.edit(
            &Change::EditItem {
                id: 11,
                item: empty,
                slot: None,
            },
            None,
        )
        .unwrap();
        let info = calc
            .optimize(
                &OptimizeRequest {
                    socketables: true,
                    ..only.clone()
                },
                None,
                &mut |_| {},
            )
            .unwrap();
        println!("{:#?} {:?}", info.moves, info.notes);
        assert!(!info.moves.is_empty());
        assert!(
            info.moves.iter().all(|m| m.kind == "socket"),
            "{:?}",
            info.moves
        );
        // The gloves' empty sockets filled (and others' runes changed too,
        // the fixture's crossbow's).
        assert!(
            info.moves.iter().any(|m| m
                .text
                .contains("in an empty socket of Grim Grasp, Cultist Gauntlets")
                && matches!(m.change, Change::EditItem { id: 11, .. })),
            "{:?}",
            info.moves
        );
        let mut last = None;
        for change in info.changes() {
            last = Some(calc.edit(&change, None).unwrap());
        }
        let after = info.after.as_ref().unwrap().dps.unwrap();
        let planned = last.unwrap().build.dps.unwrap();
        assert!(
            (planned - after).abs() < 1e-6 * after,
            "{planned} vs {after}"
        );
        let items = calc.items(None).unwrap();
        let gloves = items.items.iter().find(|i| i.id == 11).unwrap();
        assert!(
            pricer_core::pob_items::sockets(&gloves.raw)
                .iter()
                .any(|r| r != "None"),
            "{}",
            gloves.raw
        );
    }

    /// Radius jewels where they're worth most (Ches, 2026-12-19: "a big
    /// deal for late game optimization"), on PoB's own source. A radius
    /// jewel's worth is the passives around its socket, so the search
    /// tries every socket the points can reach, not only the ones the tree
    /// has, and moves the build's own radius jewels: here a spare one (in
    /// the build's items, worn nowhere) with no socket allocated. Before,
    /// the search tried jewels only in allocated sockets and never the
    /// build's own, so this found nothing. The plan, replayed as edits,
    /// gives the DPS the search says.
    #[test]
    #[ignore]
    fn the_optimizer_puts_radius_jewels_in_sockets_it_reaches() {
        use pricer_core::optimize::OptimizeRequest;
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        // A Time-Lost jewel whose radius gives the small passives around
        // it attack damage: worth something only where the tree has small
        // passives near a socket.
        let spark = Change::AddItem {
                item: pricer_core::pob::NewItem::Text {
                    item: "Rarity: RARE\nTest Spark\nTime-Lost Emerald\nRadius: Large\n\
                           Small Passive Skills in Radius also grant 2% increased Attack Damage\n\
                           Notable Passive Skills in Radius also grant 15% increased Attack Damage\n"
                        .into(),
                },
                wear: false,
                slot: None,
                active: false,
            };
        calc.edit(&spark, None).unwrap();
        let ask = OptimizeRequest {
            gems: false,
            items: false,
            anoints: false,
            socketables: false,
            flasks: false,
            rares: false,
            jewels: true,
            passives: true,
            points: 60,
            respec: 0,
            // (Mana: see the_optimizer_tries_jewels_and_socketables.)
            keep_mana: false,
            ..OptimizeRequest::default()
        };
        let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        println!("{:#?} {:?}", info.moves, info.notes);
        let at = info
            .moves
            .iter()
            .position(|m| m.kind == "jewel" && m.text.contains("in a new jewel socket"))
            .expect("the jewel in a socket the search allocated");
        let m = &info.moves[at];
        assert!(
            m.text.starts_with("Test Spark (from the build's items)"),
            "{}",
            m.text
        );
        let Change::Wear { slot, .. } = &m.change else {
            panic!("{:?}", m.change)
        };
        // The socket's own row just before, an allocation of that node.
        let node: u32 = slot.trim_start_matches("Jewel ").parse().unwrap();
        let socket = &info.moves[at - 1];
        assert!(
            matches!(socket.change, Change::Alloc { node: n, .. } if n == node),
            "{:?}",
            socket.change
        );
        assert!(
            socket.text.ends_with("for the jewel below"),
            "{}",
            socket.text
        );
        assert!(info.tree_alloc.contains(&node), "{:?}", info.tree_alloc);
        let mut last = None;
        for change in info.changes() {
            last = Some(calc.edit(&change, None).unwrap());
        }
        let after = info.after.as_ref().unwrap().dps.unwrap();
        let planned = last.unwrap().build.dps.unwrap();
        assert!(
            (planned - after).abs() < 1e-6 * after,
            "{planned} vs {after}"
        );

        // Swapping passives with the jewel in: refunds and spending again,
        // sockets and jewels among what's bought (a batch kept is worked
        // out again row by row, one given up undone, jewels and all). The
        // plan still gives what the search says.
        let used = calc.optimize_facts(None).unwrap().used_points.unwrap();
        let info = calc
            .optimize(
                &OptimizeRequest {
                    points: 0,
                    respec: used.min(30),
                    ..ask.clone()
                },
                None,
                &mut |_| {},
            )
            .unwrap();
        println!("{:#?} {:?}", info.moves, info.notes);
        let mut last = None;
        for change in info.changes() {
            last = Some(calc.edit(&change, None).unwrap());
        }
        if let Some(last) = last {
            let after = info.after.as_ref().unwrap().dps.unwrap();
            let planned = last.build.dps.unwrap();
            assert!(
                (planned - after).abs() < 1e-6 * after,
                "{planned} vs {after}"
            );
        }

        // A socket the tree has, empty: the spare jewel goes in it without
        // spending points (jewels asked, passives not), and moves on to a
        // better socket the tree has when one is allocated empty.
        calc.load(&build).unwrap();
        calc.edit(&spark, None).unwrap();
        calc.edit(
            &Change::Alloc {
                node: 60735,
                attribute: None,
                weapon_set: None,
            },
            None,
        )
        .unwrap();
        // PoB's uniques kept out (a budget, and no prices: none is tried),
        // so the socket is left for the build's own jewel.
        let only_jewels = OptimizeRequest {
            passives: false,
            points: 0,
            slot_budgets: [("Jewels".to_string(), 1.0)].into_iter().collect(),
            ..ask.clone()
        };
        let info = calc.optimize(&only_jewels, None, &mut |_| {}).unwrap();
        println!("{:#?} {:?}", info.moves, info.notes);
        let m = info
            .moves
            .iter()
            .find(|m| m.text.starts_with("Test Spark"))
            .expect("the spare jewel put in");
        assert_eq!(
            m.text,
            "Test Spark (from the build's items) in the jewel socket 60735"
        );
        for change in info.changes() {
            calc.edit(&change, None).unwrap();
        }
    }

    /// Socketables with a limit ("Limited to: 1": one per character, across
    /// everything worn) kept to it by the optimizer, on PoB's own source.
    /// Found by Ches (2026-12-19): before, the fixture's crossbow got
    /// Farrul's Rune of the Hunt (limited to 1) in both its sockets. What
    /// PoB's lists say of each one's limit, and how many the other worn
    /// items hold, is checked too (the Items window's socket picker goes
    /// by them).
    #[test]
    #[ignore]
    fn the_optimizer_keeps_socketables_to_their_limits() {
        use pricer_core::optimize::OptimizeRequest;
        use pricer_core::pob::Change;
        use std::collections::BTreeMap;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        // The gloves' two sockets emptied: more places for a limited one.
        let items = calc.items(None).unwrap();
        let gloves = items.items.iter().find(|i| i.id == 11).unwrap();
        let empty =
            pricer_core::pob_items::set_sockets(&gloves.raw, &["None".into(), "None".into()]);
        let empty = calc.item_text(&empty).unwrap();
        calc.edit(
            &Change::EditItem {
                id: 11,
                item: empty,
                slot: None,
            },
            None,
        )
        .unwrap();
        let only = OptimizeRequest {
            gems: false,
            items: false,
            anoints: false,
            passives: false,
            jewels: false,
            socketables: true,
            flasks: false,
            rares: false,
            ..OptimizeRequest::default()
        };
        let info = calc.optimize(&only, None, &mut |_| {}).unwrap();
        println!(
            "{:#?}",
            info.moves.iter().map(|m| &m.text).collect::<Vec<_>>()
        );
        assert!(!info.moves.is_empty(), "some socketable gains");
        for change in info.changes() {
            calc.edit(&change, None).unwrap();
        }
        // Every limited socketable worn, counted by what its limit counts.
        let items = calc.items(None).unwrap();
        let mut worn: BTreeMap<String, (u32, u32, Vec<String>)> = BTreeMap::new();
        let mut limited = 0;
        for slot in &items.slots {
            let Some(item) = &slot.item else { continue };
            if slot.slot.contains("Swap") {
                continue;
            }
            let full = items.items.iter().find(|i| i.id == item.id).unwrap();
            let runes = calc.item_runes(&full.raw, None).unwrap();
            for name in pricer_core::pob_items::sockets(&full.raw) {
                let Some(r) = runes.runes.iter().find(|r| r.name == name) else {
                    continue;
                };
                if let (Some(key), Some(limit)) = (&r.limit_key, r.limit) {
                    limited += 1;
                    let e = worn.entry(key.clone()).or_insert((0, limit, Vec::new()));
                    e.0 += 1;
                    e.2.push(format!("{name} in {}", slot.slot));
                }
            }
        }
        println!("{worn:#?}");
        assert!(limited > 0, "the test needs a limited one placed");
        for (key, (n, limit, where_)) in &worn {
            assert!(
                n <= limit,
                "{key}: {n} worn, limited to {limit}: {where_:?}"
            );
        }

        // The Items window's list for the gloves: a limited one worn in
        // another item says so (`elsewhere`), the gloves' own not counted.
        let gloves = items.items.iter().find(|i| i.id == 11).unwrap();
        let runes = calc.item_runes(&gloves.raw, Some(11)).unwrap();
        for r in &runes.runes {
            let Some(key) = &r.limit_key else {
                assert_eq!(r.elsewhere, None, "{r:?}");
                continue;
            };
            let in_gloves = pricer_core::pob_items::sockets(&gloves.raw)
                .iter()
                .filter(|n| {
                    runes
                        .runes
                        .iter()
                        .any(|o| &o.name == *n && o.limit_key.as_ref() == Some(key))
                })
                .count() as u32;
            let total = worn.get(key).map_or(0, |w| w.0);
            assert_eq!(r.elsewhere, Some(total - in_gloves), "{r:?}");
        }
    }

    /// Jewels' "Limited to" reported with the tree's jewels, on PoB's own
    /// source, so the tree window's socket picker can grey one out past
    /// its limit (Ches, 2026-12-19): Timeless jewels share "Historic",
    /// Grand Spectrum counts by name (3), a jewel without a limit has none.
    #[test]
    #[ignore]
    fn the_trees_jewels_say_their_limits() {
        use pricer_core::pob::{Change, NewItem};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        calc.load(&build).unwrap();
        calc.edit(
            &Change::Alloc {
                node: 60735,
                attribute: None,
                weapon_set: None,
            },
            None,
        )
        .unwrap();
        for text in [
            "Rarity: UNIQUE\nHeroic Tragedy\nTimeless Jewel\nLimited to: 1 Historic\n\
             Radius: Very Large\nPassives in radius are Conquered by the Kalguur\nHistoric\n",
            "Rarity: UNIQUE\nGrand Spectrum\nRuby\nLimited to: 3\n\
             2% increased Maximum Life per socketed Grand Spectrum\n",
            "Rarity: RARE\nGlowing Eye\nRuby\n+10 to Strength\n",
        ] {
            calc.edit(
                &Change::AddItem {
                    item: NewItem::Text { item: text.into() },
                    wear: false,
                    slot: None,
                    active: false,
                },
                None,
            )
            .unwrap();
        }
        let tree = calc.tree_alloc(None).unwrap();
        let of = |name: &str| {
            let j = tree
                .jewels
                .iter()
                .find(|j| j.name.contains(name))
                .unwrap_or_else(|| panic!("{name} in {:?}", tree.jewels));
            (j.limit, j.limit_key.clone())
        };
        assert_eq!(of("Heroic Tragedy"), (Some(1), Some("Historic".into())));
        assert_eq!(
            of("Grand Spectrum"),
            (Some(3), Some("Grand Spectrum".into()))
        );
        assert_eq!(of("Glowing Eye"), (None, None));
    }

    /// The optimizer aiming at the skill rotation's DPS, on PoB's own
    /// source: it starts from the rotation's own number (as the Skill
    /// rotation window works it out), and its changes, made in the build,
    /// give the rotation the DPS it says.
    #[test]
    #[ignore]
    fn the_optimizer_aims_at_the_skill_rotation() {
        use pricer_core::optimize::{OptimizeRequest, ROTATION_GOAL};
        use pricer_core::rotation::{Rotation, Step};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let b = calc.load(&build).unwrap().clone();
        let rotation = Rotation {
            steps: vec![
                Step::new("High Velocity Rounds"),
                Step::new("Fragmentation Rounds"),
            ],
            ..Rotation::default()
        };
        let base = calc.work_rotation(&b, &rotation, None).unwrap();
        let base_dps = base.result.as_ref().unwrap().dps;
        assert!(base_dps > 0.0);
        let ask = OptimizeRequest {
            goal: ROTATION_GOAL.into(),
            items: false,
            points: 2,
            rotation: Some(rotation.clone()),
            ..OptimizeRequest::default()
        };
        let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        println!("{:#?} {:?}", info.moves, info.summary());
        let before = info.before.as_ref().unwrap().score;
        let after = info.after.as_ref().unwrap().score;
        assert!(
            (before - base_dps).abs() <= 1e-3 * base_dps,
            "{before} vs the window's {base_dps}"
        );
        assert!(
            !info.moves.is_empty() && after > before,
            "{after} vs {before}"
        );
        // No rotation: refused, plainly.
        let none = OptimizeRequest {
            rotation: None,
            ..ask.clone()
        };
        let e = calc.optimize(&none, None, &mut |_| {}).unwrap_err();
        assert!(format!("{e:#}").contains("rotation"), "{e:#}");
        // Stop pressed while the search was still starting (the rotation
        // being settled): kept, so the search stops at once. It was lost
        // when the search cleared the stop file as it began (on Ches's PC
        // the harness's quick Stop left a search running for good).
        std::fs::write(stop_file(&calc.calc_dir), "stop").unwrap();
        let quick = OptimizeRequest {
            seconds: 30,
            ..ask.clone()
        };
        let stopped = calc.optimize(&quick, None, &mut |_| {}).unwrap();
        assert!(stopped.stopped, "{:?}", stopped.notes);
        // Made in the build, the changes give the rotation what it said.
        let mut last = None;
        for change in info.changes() {
            last = Some(calc.edit(&change, None).unwrap());
        }
        let edited = last.unwrap().build;
        let worked = calc.work_rotation(&edited, &rotation, None).unwrap();
        let dps = worked.result.unwrap().dps;
        assert!((dps - after).abs() <= 1e-3 * after, "{dps} vs {after}");
    }

    /// A seed found once and put in by another worker (LongAsk::seed) is
    /// the same answer, at a fraction of the calculations. Run as the
    /// tests below.
    #[test]
    #[ignore]
    fn a_long_search_seed_is_put_in_not_searched_again() {
        use pricer_core::long_search::{LongAsk, LongSeed};
        use pricer_core::optimize::OptimizeRequest;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        // Gems, uniques and passives (a few points and one swap: the
        // fixture has 113 to spend, and everything on takes the greedy
        // most of an hour in a debug build): the seed's tree goes in as
        // one edit.
        let ask = OptimizeRequest {
            rares: false,
            jewels: false,
            anoints: false,
            socketables: false,
            flasks: false,
            points: 4,
            respec: 1,
            ..OptimizeRequest::default()
        };
        let seed_of = |long: LongAsk| {
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
            calc.load(&fixture).unwrap();
            let mut seed = None;
            // A find's answer isn't read: the next tick's stops it.
            calc.optimize_long_test(&ask, None, &long, &mut |_| {}, &mut |e| match e {
                LongEvent::Find(f) if f.stage == "seed" => {
                    seed = Some(*f);
                    true
                }
                LongEvent::Find(_) => true,
                LongEvent::TriedAgain(_) => true,
                LongEvent::Tick { .. } => seed.is_none(),
            })
            .unwrap();
            seed.expect("a seed")
        };
        let quick = LongAsk {
            worker: 0,
            workers: 1,
            tick_seconds: Some(1.0),
            ..LongAsk::default()
        };
        let searched = seed_of(quick.clone());
        let given = LongSeed::of(&searched);
        let put_in = seed_of(LongAsk {
            seed: Some(given),
            ..quick
        });
        println!(
            "searched: {} in {} calculations; put in: {} in {}",
            searched.score, searched.tried, put_in.score, put_in.tried
        );
        let off = (put_in.score - searched.score).abs() / searched.score.abs().max(1.0);
        assert!(off < 0.01, "{} vs {}", put_in.score, searched.score);
        assert!(
            put_in.tried * 10 < searched.tried.max(10),
            "{} calculations",
            put_in.tried
        );
        assert_eq!(put_in.moves.len(), searched.moves.len());
    }

    /// The DPS to EHP slider (Ches, 2026-12-24): full DPS ends with the
    /// most damage, full EHP with the most EHP, the middle between them on
    /// both; the numbers shown are damage's and EHP's own, and the moves'
    /// two sides end where the build does. Run as the tests below.
    #[test]
    #[ignore]
    fn the_balance_trades_damage_for_ehp() {
        use pricer_core::optimize::{OptimizeInfo, OptimizeRequest};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        calc.load(&fixture).unwrap();
        // Uniques alone: quick, and they move both damage and EHP.
        let mut at = |share: f64| -> OptimizeInfo {
            let ask = OptimizeRequest {
                gems: false,
                passives: false,
                rares: false,
                anoints: false,
                jewels: false,
                socketables: false,
                flasks: false,
                keep: 0.0,
                // Free to drop: held, this bare build has so little to
                // spend that the steps stop early wherever the slider is,
                // and the trade doesn't show.
                keep_resists: false,
                balance: Some(share),
                ..OptimizeRequest::default()
            };
            calc.optimize(&ask, None, &mut |_| {}).unwrap()
        };
        let both = |o: &OptimizeInfo| {
            let n = o.after.as_ref().unwrap();
            (n.dps.unwrap(), n.ehp.unwrap())
        };
        let (dps, half, ehp) = (at(1.0), at(0.5), at(0.0));
        println!(
            "dps {:?} half {:?} ehp {:?}",
            both(&dps),
            both(&half),
            both(&ehp)
        );
        assert!(both(&dps).0 >= both(&half).0 * 0.999 && both(&half).0 >= both(&ehp).0 * 0.999);
        assert!(both(&dps).1 <= both(&half).1 * 1.001 && both(&half).1 <= both(&ehp).1 * 1.001);
        // A real trade, not three times the same answer.
        assert!(both(&dps).0 > both(&ehp).0 * 1.1 && both(&ehp).1 > both(&dps).1 * 1.1);
        // Every move says what it did to both sides, adding up.
        let before = half.before.as_ref().unwrap();
        let last = half.moves.last().unwrap().sides.unwrap();
        assert!((last.goal - both(&half).0 / before.dps.unwrap()).abs() < 1e-6);
        assert!((last.ehp - both(&half).1 / before.ehp.unwrap()).abs() < 1e-6);
        assert!(
            half.moves[0].gain.contains("EHP "),
            "{}",
            half.moves[0].gain
        );
    }

    /// A weapon slot locked to kinds (Ches, 2026-12-19: main hand
    /// daggers only, the off-hand free): the fixture's crossbow hand,
    /// locked to bows, gets nothing but bows (crafted or unique), not even
    /// its own crossbow's base; left as it is, it keeps to crossbows. Run
    /// as the test below.
    #[test]
    #[ignore]
    fn a_weapon_slot_locked_to_kinds() {
        use pricer_core::optimize::{OptimizeRequest, RareSource};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        // PoB's own lists: a base's name -> its type; uniques by file.
        let bases_of = |file: &str| -> Vec<String> {
            let text = std::fs::read_to_string(pob.join("Data/Bases").join(file)).unwrap();
            text.lines()
                .filter_map(|l| l.trim().strip_prefix("name = \""))
                .map(|n| n.trim_end_matches("\",").to_owned())
                .collect()
        };
        let bows = bases_of("bow.lua");
        let crossbows = bases_of("crossbow.lua");
        let bow_uniques = std::fs::read_to_string(pob.join("Data/Uniques/bow.lua")).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        calc.load(&fixture).unwrap();
        // Only Weapon 1 searched: every other slot left alone.
        let others: Vec<String> = [
            "Helmet",
            "Body Armour",
            "Gloves",
            "Boots",
            "Amulet",
            "Ring 1",
            "Ring 2",
            "Ring 3",
            "Belt",
            "Weapon 2",
            "Jewels",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let weapon_moves = |ask: &OptimizeRequest, calc: &mut Calc| {
            let out = calc.optimize(ask, None, &mut |_| {}).unwrap();
            out.moves
                .into_iter()
                .filter(|m| {
                    matches!(&m.change, pricer_core::pob::Change::AddItem { slot: Some(s), .. }
                        if s.starts_with("Weapon 1"))
                })
                .collect::<Vec<_>>()
        };
        let rares = OptimizeRequest {
            gems: false,
            passives: false,
            items: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            rares: true,
            rares_from: RareSource::Craft,
            skip_slots: others.clone(),
            ..OptimizeRequest::default()
        };
        let locked = OptimizeRequest {
            slot_kinds: [("Weapon 1".to_owned(), vec!["Bow".to_owned()])].into(),
            ..rares.clone()
        };
        // (Its skills need a crossbow, so a bow rarely gains: what's
        // checked is that nothing but a bow goes in.)
        let moves = weapon_moves(&locked, &mut calc);
        for m in &moves {
            let base = &m.rare.as_ref().expect("a crafted rare").base;
            assert!(bows.contains(base), "{base} isn't a bow");
        }
        let moves = weapon_moves(&rares, &mut calc);
        for m in &moves {
            let base = &m.rare.as_ref().expect("a crafted rare").base;
            assert!(crossbows.contains(base), "{base} isn't a crossbow");
        }
        // Uniques: bows only.
        let uniques = OptimizeRequest {
            rares: false,
            items: true,
            higher_level: true,
            ..locked.clone()
        };
        for m in weapon_moves(&uniques, &mut calc) {
            let name = m.text.split(" in ").next().unwrap();
            assert!(
                bow_uniques.contains(&format!("[[\n{name}\n")),
                "{name} isn't a unique bow"
            );
        }
    }

    /// Crafted rares a character can wear as it is (Ches's long search,
    /// 2026-12-19, picked a dagger asking for level 50 at level 46, with
    /// three runes in a one-handed weapon): on a level 30 character, every
    /// item the search puts in asks for level 30 at most, runes included
    /// (PoB raises an item's requirement to its runes' own), and has the
    /// sockets the game gives its kind uncorrupted: 2 on a two-handed
    /// weapon (the fixture's crossbow), 1 on gloves, not PoB's
    /// socketLimit (3 or 4, its most with a corruption and more).
    #[test]
    #[ignore]
    fn crafted_rares_keep_to_the_level_and_the_sockets() {
        use pricer_core::optimize::{OptimizeRequest, RareSource};
        use pricer_core::pob::{Change, NewItem};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        calc.load(&fixture).unwrap();
        calc.edit(&Change::Level { level: 30 }, None).unwrap();
        // Its own gloves (level 75) out, so a rare there surely gains.
        calc.edit(
            &Change::Unequip {
                slot: "Gloves".to_owned(),
            },
            None,
        )
        .unwrap();
        let others: Vec<String> = [
            "Helmet",
            "Body Armour",
            "Boots",
            "Amulet",
            "Ring 1",
            "Ring 2",
            "Ring 3",
            "Belt",
            "Weapon 2",
            "Jewels",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let ask = OptimizeRequest {
            gems: false,
            passives: false,
            items: false,
            anoints: false,
            jewels: false,
            socketables: true,
            flasks: false,
            rares: true,
            rares_from: RareSource::Craft,
            skip_slots: others,
            ..OptimizeRequest::default()
        };
        let out = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        let mut seen = 0;
        for m in &out.moves {
            let Change::AddItem {
                item: NewItem::Text { item },
                slot: Some(slot),
                ..
            } = &m.change
            else {
                continue;
            };
            seen += 1;
            let level: u32 = item
                .lines()
                .find_map(|l| l.strip_prefix("LevelReq: "))
                .and_then(|n| n.trim().parse().ok())
                .unwrap_or(0);
            assert!(level <= 30, "{slot} asks for level {level}:\n{item}");
            let sockets = item
                .lines()
                .find_map(|l| l.strip_prefix("Sockets: "))
                .map_or(0, |s| s.split_whitespace().count());
            let most = if slot.starts_with("Weapon") { 2 } else { 1 };
            assert!(sockets <= most, "{slot} has {sockets} sockets:\n{item}");
        }
        assert!(seen > 0, "nothing crafted: {:#?}", out.moves);
    }

    /// The optimizer on PoB's own source, the slots picked on the window's
    /// inventory (Ches, 2026-12-19): a slot left alone gets nothing; a
    /// slot's budget holds its unique; the runes put in a slot count
    /// against its budget too; a Bejewelled item (jewel sockets: no
    /// augments) gets no runes.
    #[test]
    #[ignore]
    fn the_optimizers_slots_and_their_budgets() {
        use pricer_core::optimize::OptimizeRequest;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        calc.load(&fixture).unwrap();
        let none = OptimizeRequest {
            gems: false,
            passives: false,
            items: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            rares: false,
            ..OptimizeRequest::default()
        };
        let slot_of = |m: &pricer_core::optimize::Move| match &m.change {
            pricer_core::pob::Change::AddItem { slot, .. } => slot.clone(),
            _ => None,
        };
        // Uniques: the first pick's slot left alone, then held to 10 there.
        let uniques = OptimizeRequest {
            items: true,
            ..none.clone()
        };
        let free = calc.optimize(&uniques, None, &mut |_| {}).unwrap();
        let first = free.moves.first().expect("a unique picked");
        let slot = slot_of(first).expect("worn in a slot");
        let name = first.text.split(" in ").next().unwrap().to_owned();
        let left = OptimizeRequest {
            skip_slots: vec![slot.clone()],
            ..uniques.clone()
        };
        let out = calc.optimize(&left, None, &mut |_| {}).unwrap();
        assert!(
            out.moves
                .iter()
                .all(|m| slot_of(m).as_deref() != Some(&slot)),
            "{:#?}",
            out.moves
        );
        let mut prices = std::collections::BTreeMap::new();
        prices.insert(name.clone(), 500.0);
        let held = OptimizeRequest {
            prices,
            slot_budgets: [(slot.clone(), 10.0)].into(),
            ..uniques.clone()
        };
        let out = calc.optimize(&held, None, &mut |_| {}).unwrap();
        assert!(
            out.moves
                .iter()
                .all(|m| slot_of(m).as_deref() != Some(&slot)),
            "{:#?}",
            out.moves
        );
        // The same unique elsewhere, without a budget, is still fine.
        assert!(
            out.moves
                .iter()
                .all(|m| !m.text.starts_with(&name) || slot_of(m).as_deref() != Some(&slot))
        );

        // Runes: the crossbow's (Weapon 1's); the gloves left alone, so
        // only the crossbow's count.
        let runes = OptimizeRequest {
            socketables: true,
            skip_slots: vec!["Gloves".into()],
            ..none.clone()
        };
        let free = calc.optimize(&runes, None, &mut |_| {}).unwrap();
        println!("{:#?}", free.moves);
        assert!(!free.moves.is_empty(), "the crossbow's sockets get runes");
        assert!(
            free.moves
                .iter()
                .all(|m| m.text.contains("Elegant Crossbow")),
            "{:#?}",
            free.moves
        );
        let rune_names: Vec<String> = free
            .moves
            .iter()
            .map(|m| m.text.split(" in ").next().unwrap().to_owned())
            .collect();
        let priced = |each: f64| -> std::collections::BTreeMap<String, f64> {
            rune_names.iter().map(|n| (n.clone(), each)).collect()
        };
        // Each dearer than the slot's budget: none.
        let dear = OptimizeRequest {
            prices: priced(100.0),
            slot_budgets: [("Weapon 1".to_owned(), 50.0)].into(),
            ..runes.clone()
        };
        let out = calc.optimize(&dear, None, &mut |_| {}).unwrap();
        assert!(out.moves.is_empty(), "{:#?}", out.moves);
        // 30 each, 50 for the slot: one fits, not two.
        let one = OptimizeRequest {
            prices: priced(30.0),
            slot_budgets: [("Weapon 1".to_owned(), 50.0)].into(),
            ..runes.clone()
        };
        let out = calc.optimize(&one, None, &mut |_| {}).unwrap();
        assert_eq!(out.moves.len(), 1, "{:#?}", out.moves);
        assert_eq!(out.moves[0].price, Some(30.0));
        // Without a price, under a budget: not tried.
        let unpriced = OptimizeRequest {
            slot_budgets: [("Weapon 1".to_owned(), 50.0)].into(),
            ..runes.clone()
        };
        let out = calc.optimize(&unpriced, None, &mut |_| {}).unwrap();
        assert!(out.moves.is_empty(), "{:#?}", out.moves);

        // A Bejewelled sword in its place: no runes at all, where a sword
        // that isn't (Montante, the same kind) gets some. The crossbow
        // skill does no damage with a sword, so the goal is defence.
        let text = std::fs::read_to_string(&fixture).unwrap();
        let sword = |base: &str, implicit: &str| {
            let out = text
                .replace("Elegant Crossbow", base)
                .replace("Rune: Greater Iron Rune\n", "")
                .replace(
                    "LevelReq: 78\nImplicits: 3",
                    &format!("LevelReq: 78\nImplicits: 4\n{implicit}"),
                );
            assert_ne!(out, text);
            out
        };
        let defence = OptimizeRequest {
            goal: "defence".into(),
            ..runes.clone()
        };
        let path = cache.path().join("sword.xml");
        std::fs::write(
            &path,
            sword("Montante", "15% increased Area of Effect for Attacks"),
        )
        .unwrap();
        calc.load(&path).unwrap();
        let out = calc.optimize(&defence, None, &mut |_| {}).unwrap();
        println!("{:#?}", out.moves);
        assert!(
            out.moves.iter().any(|m| m.text.contains("Montante")),
            "{:#?}",
            out.moves
        );
        // A file of its own: the same path would read as the build loaded.
        let path = cache.path().join("bejewelled.xml");
        std::fs::write(&path, sword("Twilight Longsword", "Bejewelled")).unwrap();
        calc.load(&path).unwrap();
        let out = calc.optimize(&defence, None, &mut |_| {}).unwrap();
        println!("TWILIGHT {:?}", out.notes);
        assert!(
            out.moves.iter().all(|m| !m.text.contains("Twilight")),
            "{:#?}",
            out.moves
        );
    }

    /// The optimizer on PoB's own source: a unique over the budget (or
    /// with no price) isn't picked; a passive asked for is taken first,
    /// and one allocated is never refunded.
    #[test]
    #[ignore]
    fn the_optimizers_budget_and_passives_always_had() {
        use pricer_core::optimize::OptimizeRequest;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        calc.load(&build).unwrap();
        let facts = calc.optimize_facts(None).unwrap();
        assert!(facts.passives.len() > 100, "{}", facts.passives.len());
        let uniques_only = OptimizeRequest {
            gems: false,
            passives: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            // Rares (PR 118, on by default) left out: this test is of the rest.
            rares: false,
            ..OptimizeRequest::default()
        };
        let free = calc.optimize(&uniques_only, None, &mut |_| {}).unwrap();
        let picked: Vec<String> = free
            .moves
            .iter()
            .map(|m| m.text.split(" in ").next().unwrap().to_owned())
            .collect();
        assert!(!picked.is_empty());
        // The first pick too dear, the rest cheap: never the first.
        let mut prices = std::collections::BTreeMap::new();
        prices.insert(picked[0].clone(), 500.0);
        for name in &picked[1..] {
            prices.insert(name.clone(), 5.0);
        }
        let budgeted = OptimizeRequest {
            prices,
            budget: 10.0,
            ..uniques_only.clone()
        };
        let cheap = calc.optimize(&budgeted, None, &mut |_| {}).unwrap();
        println!("{:#?}", cheap.moves);
        assert!(cheap.moves.iter().all(|m| !m.text.starts_with(&picked[0])));
        assert!(cheap.moves.iter().all(|m| m.price == Some(5.0)));
        // A notable not had, and every allocated one kept.
        let want = facts
            .passives
            .iter()
            .find(|p| !p.alloc && p.kind == "Notable")
            .unwrap();
        let had: Vec<u32> = facts
            .passives
            .iter()
            .filter(|p| p.alloc)
            .map(|p| p.id)
            .collect();
        let mut always = had.clone();
        always.push(want.id);
        let ask = OptimizeRequest {
            gems: false,
            items: false,
            jewels: false,
            socketables: false,
            flasks: false,
            // Rares (PR 118, on by default) left out: this test is of the rest.
            rares: false,
            points: 60,
            respec: 5,
            always,
            ..OptimizeRequest::default()
        };
        let info = calc.optimize(&ask, None, &mut |_| {}).unwrap();
        println!("{:#?} {:?}", info.moves, info.notes);
        let first = &info.moves[0];
        assert!(first.wanted, "{first:?}");
        let alloc_want = pricer_core::pob::Change::Alloc {
            node: want.id,
            attribute: None,
            weapon_set: None,
        };
        assert_eq!(first.change, alloc_want);
        for m in &info.moves {
            if let pricer_core::pob::Change::Dealloc { node } = m.change {
                assert!(!had.contains(&node), "{} refunded", m.text);
            }
        }
    }

    /// The glory patch. Zerphi's Infamy needs 50 Glory and builds it only
    /// from Life spent on skills. PoB has no Glory, so it scored the gem's
    /// 50% more damage as if the skill could always be used: on Ches's
    /// Viper Strike (a Mana cost) the gem list and the optimizer put it
    /// first (2026-12-18). With the patch, a skill that spends no Life
    /// never has the Glory: no damage. Glory from the other skills (the option) lets Zerphi's skill
    /// be used that often. With the patch off, PoB's own number is back.
    #[test]
    #[ignore]
    fn glory_limits_how_often_a_glory_skill_is_used() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let with_gem = |off: &[&str], gem: &str, other: Option<f64>| {
            set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            let b = calc.load(&build).unwrap().clone();
            // The fixture's main skill, Fragmentation Rounds, costs Mana.
            let gems = calc.gems(None, None).unwrap();
            let c = gems
                .candidates
                .iter()
                .find(|c| c.name == gem)
                .unwrap_or_else(|| panic!("{gem} not tried"));
            let place = c.tries[0].target;
            let mut e = calc
                .edit(
                    &Change::AddGem {
                        group: gems.group.unwrap(),
                        name: gem.into(),
                        replace: (Some(place) != gems.new_socket).then_some(place),
                    },
                    None,
                )
                .unwrap();
            if let Some(v) = other {
                e = calc
                    .edit(
                        &Change::Config {
                            var: "gloryFromOtherSkills".into(),
                            value: Some(json!(v)),
                        },
                        None,
                    )
                    .unwrap();
            }
            (b.dps.unwrap(), e.build.dps.unwrap_or(0.0))
        };
        let (base, pob_zerphi) = with_gem(&["glory"], "Zerphi's Infamy", None);
        let (_, zerphi) = with_gem(&[], "Zerphi's Infamy", None);
        let (_, fed) = with_gem(&[], "Zerphi's Infamy", Some(25.0));
        set_patches_off(&[]);
        println!(
            "base {base:.1}; Zerphi's PoB {pob_zerphi:.1}, patched {zerphi:.4}, fed 25/s {fed:.1}"
        );
        assert!(pob_zerphi > 0.5 * base, "{pob_zerphi} vs {base}");
        assert!(zerphi < 0.001 * base, "Zerphi's on a Mana skill: {zerphi}");
        // 25 Glory a second, 50 a use: half a use a second, far below the
        // skill's own speed.
        assert!(fed > 0.0 && fed < pob_zerphi, "{fed} vs {pob_zerphi}");
        // The rotation: Zerphi's skill beside one that also costs Mana is
        // never used (nothing builds its Glory), and the rotation says so.
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        let gems = calc.gems(None, None).unwrap();
        let place = gems
            .candidates
            .iter()
            .find(|c| c.name == "Zerphi's Infamy")
            .unwrap()
            .tries[0]
            .target;
        let e = calc
            .edit(
                &Change::AddGem {
                    group: gems.group.unwrap(),
                    name: "Zerphi's Infamy".into(),
                    replace: (Some(place) != gems.new_socket).then_some(place),
                },
                None,
            )
            .unwrap();
        use pricer_core::rotation::{Rotation, Step};
        let rot = Rotation {
            steps: vec![
                Step::new("Fragmentation Rounds"),
                Step::new("High Velocity Rounds"),
            ],
            ..Rotation::default()
        };
        let worked = calc.work_rotation(&e.build, &rot, None).unwrap();
        let r = worked.result.expect("a result");
        println!("{:?}", r.notes);
        assert!(
            r.notes
                .iter()
                .any(|n| n.starts_with("Fragmentation Rounds was left out")),
            "{:?}",
            r.notes
        );
    }

    /// The withered patch. PoB knows Withered (5% increased Damage over
    /// Time taken a stack) and that Withering Presence Withers, but the
    /// enemy's stacks came only from "# of Withered Stacks", empty by
    /// default, so the gem added nothing (Ches's rotation, 2026-12-18).
    /// With the patch, the stacks it keeps up count: as much as typing that
    /// many in the option with the patch off. A count typed in wins.
    #[test]
    #[ignore]
    fn withering_presence_keeps_withered_stacks_on_the_enemy() {
        use pricer_core::rotation::{Rotation, Step};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        // Damage over time on the main target: the fixture's skill used
        // alone, with an ignite/poison or none; and its rotation's DoT.
        let dot_with = |off: &[&str], stacks: Option<f64>| {
            set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            calc.load(&build).unwrap();
            // Poison on every hit, so the skill deals damage over time.
            calc.edit(
                &Change::CustomMods {
                    groups: vec![pricer_core::pob::CustomModGroup {
                        title: "Poison".into(),
                        enabled: true,
                        text: "100% chance to Poison on Hit".into(),
                    }],
                },
                None,
            )
            .unwrap();
            let mut e = calc
                .edit(
                    &Change::AddGem {
                        group: 0,
                        name: "Withering Presence".into(),
                        replace: None,
                    },
                    None,
                )
                .unwrap();
            if let Some(n) = stacks {
                e = calc
                    .edit(
                        &Change::Config {
                            var: "multiplierWitheredStackCount".into(),
                            value: Some(json!(n)),
                        },
                        None,
                    )
                    .unwrap();
            }
            let skill = e.build.skill.clone().unwrap();
            let one = Rotation {
                steps: vec![Step::new(&skill)],
                ..Rotation::default()
            };
            let r = calc
                .work_rotation(&e.build, &one, None)
                .unwrap()
                .result
                .unwrap();
            r.ailment_dps.values().sum::<f64>()
        };
        let pob_none = dot_with(&["withered"], None);
        let patched = dot_with(&[], None);
        // Withering Presence level 20 or so: 6 s over about 1.4 s, capped
        // at 10; the same count typed in with the patch off.
        let typed_3 = dot_with(&["withered"], Some(3.0));
        let patched_typed_3 = dot_with(&[], Some(3.0));
        set_patches_off(&[]);
        println!(
            "DoT: PoB {pob_none:.2}, patched {patched:.2}, 3 typed {typed_3:.2} / patched {patched_typed_3:.2}"
        );
        assert!(pob_none > 0.0, "no damage over time to compare");
        assert!(patched > pob_none * 1.1, "{patched} vs {pob_none}");
        // A typed count wins over the patch's.
        assert!(
            (patched_typed_3 - typed_3).abs() < 1e-6 * typed_3,
            "{patched_typed_3} vs {typed_3}"
        );
    }

    /// Grim Bargain (the darkness patch): "Skills count as consuming X%
    /// more Darkness" makes an Ambushing hit's Darkness more damage (2% a
    /// Darkness) count X% more. PoB maps its stat to nothing (Ches asked
    /// for it, 2026-12-18). With the patch, the gem raises an Ambushing
    /// hit by (1 + 0.6 (1 + X/100)) / 1.6 (30 Darkness), and nothing when
    /// the hit isn't Ambushing.
    #[test]
    #[ignore]
    fn grim_bargain_makes_darkness_count_more() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let dps = |ambushing: bool, grim: bool| {
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            let mut last = calc.load(&build).unwrap().dps.unwrap();
            if ambushing {
                last = calc
                    .edit(
                        &Change::Config {
                            var: "conditionAmbushing".into(),
                            value: Some(json!(true)),
                        },
                        None,
                    )
                    .unwrap()
                    .build
                    .dps
                    .unwrap();
            }
            if grim {
                last = calc
                    .edit(
                        &Change::AddGem {
                            group: 0,
                            name: "Grim Bargain".into(),
                            replace: None,
                        },
                        None,
                    )
                    .unwrap()
                    .build
                    .dps
                    .unwrap();
            }
            last
        };
        let plain = dps(false, false);
        let plain_grim = dps(false, true);
        let ambush = dps(true, false);
        let ambush_grim = dps(true, true);
        println!(
            "plain {plain:.2} / with Grim {plain_grim:.2}; ambush {ambush:.2} / with Grim {ambush_grim:.2}"
        );
        assert!(
            (plain_grim - plain).abs() < 1e-6 * plain,
            "{plain_grim} vs {plain}"
        );
        // X is 3% to 36% by gem level: between those bounds.
        let ratio = ambush_grim / ambush;
        let at = |x: f64| (1.0 + 0.6 * (1.0 + x / 100.0)) / 1.6;
        assert!(ratio > at(3.0) - 1e-6 && ratio < at(36.0) + 1e-6, "{ratio}");
    }

    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_answers_on_any_system() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let b = calc.load(&build).unwrap().clone();
        println!("{b:?}");
        assert!(b.dps.unwrap_or(0.0) > 0.0 && b.life.unwrap_or(0.0) > 0.0);
        let ring = "Item Class: Rings\nRarity: Rare\nGlyph Loop\nAmethyst Ring\n--------\n\
                    Item Level: 80\n--------\n+12% to Chaos Resistance (implicit)\n--------\n\
                    +80 to maximum Life\n+40% to Fire Resistance\n+20 to Dexterity";
        let (slots, _) = calc.compare(ring, None).unwrap();
        println!("{slots:?}");
        assert!(slots.iter().any(|s| s.slot.starts_with("Ring")));
        let passives = calc.passives(3, None).unwrap();
        assert!(!passives.nodes.is_empty());
        let gems = calc.gems(None, None).unwrap();
        assert!(!gems.candidates.is_empty());
        // PoB's sidebar: its life line says what the build's facts do.
        let sheet = calc.sheet(None).unwrap();
        let plain = pricer_core::sheet::plain;
        let life = sheet
            .lines
            .iter()
            .find(|l| plain(&l.label) == "Total Life:")
            .and_then(|l| l.value.as_deref())
            .map(|v| plain(v).replace(',', ""));
        assert_eq!(life, Some(format!("{}", b.life.unwrap())));
        assert_eq!(
            sheet
                .lines
                .iter()
                .find(|l| plain(&l.label) == "Total Life:")
                .unwrap()
                .breakdown
                .as_deref(),
            Some("Life")
        );
        assert_eq!(sheet.title(), "Level 90 Ranger");
        assert!(!sheet.warnings.is_empty());
        // Its breakdown, as hovering it in PoB shows: base, increased,
        // total, and the table of where the base comes from. PoB writes
        // the formula only when something scales the base (CalcDefence:
        // increased, more, converted...). On PoB 0.26 the fixture's quest
        // rewards (Configuration options then) gave "5% increased maximum
        // Life"; PoB 0.27 made quest rewards tree nodes, the fixture has
        // none allocated, and its Life is the plain sum of its bases: no
        // formula, only the table, as PoB itself shows it.
        let life_breakdown = calc.breakdown("Life", Some("player"), None).unwrap();
        let lines = life_breakdown.plain_lines();
        println!("{lines:#?}");
        assert!(lines.iter().any(|l| l == "Total Base:"), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("| Base |")), "{lines:?}");
        if lines.iter().any(|l| l.ends_with("(base)")) {
            assert!(
                lines.contains(&format!("= {}", b.life.unwrap())),
                "{lines:?}"
            );
        }
        assert!(calc.breakdown("NoSuchStat", None, None).is_err());
        // The Calcs tab: its Life box, and a cell's breakdown.
        // The skill rotation: the main skill alone, used over and over, is
        // PoB's own damage for it; a skill the build lacks is a problem.
        {
            use pricer_core::rotation::{Rotation, Step};
            let name = b.skill.clone().unwrap();
            let one = Rotation {
                steps: vec![Step::new(&name)],
                ..Rotation::default()
            };
            let worked = calc.work_rotation(&b, &one, None).unwrap();
            let dps = worked.result.as_ref().unwrap().dps;
            let pob = b.dps.unwrap();
            assert!((dps - pob).abs() <= 0.01 * pob, "{dps} vs PoB's {pob}");
            let missing = Rotation {
                steps: vec![Step::new("No Such Skill")],
                ..Rotation::default()
            };
            let worked = calc.work_rotation(&b, &missing, None).unwrap();
            assert!(worked.result.is_none());
            assert!(worked.problem.unwrap().contains("No Such Skill"));
            // The build's own numbers are back as they were.
            let again = calc.load(&build).unwrap().clone();
            assert_eq!(again.dps, b.dps);
        }
        let calcs = calc.calcs(None).unwrap();
        let life_box = calcs.sections.iter().find(|s| s.id == "Life").unwrap();
        let total_base = life_box.subsections[0]
            .rows
            .iter()
            .find(|r| r.label.as_deref() == Some("Total Base"))
            .unwrap();
        let at = total_base.cells[0].at.unwrap();
        let lines = calc.calc_breakdown(at, None).unwrap().plain_lines();
        assert!(lines.iter().any(|l| l.contains("Strength")), "{lines:?}");
        assert!(calc.calc_breakdown([999, 1, 1, 1], None).is_err());
        // A stat the sidebar names no breakdown for: the Calcs tab's, by
        // the main hand's numbers.
        let average = sheet
            .lines
            .iter()
            .find(|l| plain(&l.label) == "Average Damage:")
            .unwrap();
        assert_eq!(average.breakdown.as_deref(), Some("MainHand.AverageDamage"));
        let lines = calc
            .breakdown("MainHand.AverageDamage", Some("player"), None)
            .unwrap()
            .plain_lines();
        assert_eq!(
            lines.last().map(String::as_str),
            Some("= 140.1"),
            "{lines:?}"
        );
        // Nothing of PoB's is written but under the cache folder.
        assert!(calc.alive());
    }

    /// A character's first build: a new, empty build with the character
    /// imported into it. Run by hand like the test above.
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_makes_a_characters_first_build() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let answer = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/character.json"),
        )
        .unwrap();
        let character = pricer_core::account::read_character(&answer).unwrap();
        let name = character["name"].as_str().unwrap().to_owned();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        let made = calc.import_new(&name, &character, true).unwrap();
        println!("{} {:?} {:?}", made.status, made.messages, made.build);
        let build = pricer_core::pob::read(&made.xml).unwrap();
        assert_eq!(
            build.character_hash.as_deref(),
            Some(pricer_net::account::character_hash(&name).as_str())
        );
        assert!(!build.equipped().is_empty());
        assert!(made.build.life.unwrap_or(0.0) > 0.0);
        // Then it loads from its file like any build.
        let builds = tempfile::tempdir().unwrap();
        let path = builds.path().join(format!("{name}.xml"));
        std::fs::write(&path, &made.xml).unwrap();
        let loaded = calc.load(&path).unwrap().clone();
        assert_eq!(loaded.life, made.build.life);
    }

    /// (Ches, 2026-12-20: "I have set my resistance penalty to act 4
    /// multiple times now and it says endgame again") PoB's own import of
    /// the passive tree sets "Elemental Resistance penalty" from its guess
    /// at the character's act (ImportTab: EstimatePlayerProgress, by points
    /// spent), and the app imports the character again every 15 minutes:
    /// each import put Endgame back over the Act 4 Ches had picked in the
    /// Configuration window. An import now keeps the penalty the build has.
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_keeps_the_resistance_penalty_through_an_import() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = cache.path().join("build.xml");
        std::fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/pob/build.xml"),
            &build,
        )
        .unwrap();
        let answer = include_str!("../../../../fixtures/pob/character.json");
        let character = pricer_core::account::read_character(answer).unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("calc")).unwrap();
        calc.load(&build).unwrap();
        calc.set_config(
            &Change::Config {
                var: "resistancePenalty".into(),
                value: Some(json!(-30)),
            },
            None,
        )
        .unwrap();
        let saved = std::fs::read_to_string(&build).unwrap();
        assert!(
            saved.contains(r#"<Input name="resistancePenalty" number="-30"/>"#),
            "not saved"
        );
        let imported = calc.import(&build, &character, true).unwrap();
        assert!(
            imported
                .xml
                .contains(r#"<Input name="resistancePenalty" number="-30"/>"#),
            "the import put back its own guess: {}",
            imported
                .xml
                .lines()
                .find(|l| l.contains("resistancePenalty"))
                .unwrap_or("(none)")
        );
    }

    /// A plan (edits not saved) outlives the helper and a switch to another
    /// build, and goes only when saved or dropped. Run by hand like the
    /// tests above.
    /// The Configuration tab: an option set is saved to the build at once
    /// (kept for good), unless a plan is open, which it then joins.
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_reads_ambush_lines_with_the_patches() {
        use pricer_core::pob::{Change, CustomModGroup};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let lines = "50% increased Damage with Ambushing Skills\n+5 to Maximum Darkness";
        let ambush = |off: &[&str]| {
            set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            let base = calc.load(&build).unwrap().dps.unwrap();
            calc.edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "Ambush".into(),
                        enabled: true,
                        text: lines.into(),
                    }],
                },
                None,
            )
            .unwrap();
            let info = calc.config(None).unwrap();
            let set = calc.edit(
                &Change::Config {
                    var: "conditionAmbushing".into(),
                    value: Some(json!(true)),
                },
                None,
            );
            // With the ambush patch off, PoB has no such option.
            let dps = match set {
                Ok(e) => e.build.dps.unwrap(),
                Err(e) if off.contains(&"ambush") => {
                    assert!(e.to_string().contains("no setting"), "{e}");
                    info.build.dps.unwrap()
                }
                Err(e) => panic!("{e}"),
            };
            (base, dps, info)
        };
        // On: both lines read, an Ambushing hit gets 50% increased and
        // Darkness's 2% more per 35 expended (70% more); the enemy's
        // armour stops less of a bigger hit, so it's more than 2.55x.
        let (base, hit, info) = ambush(&[]);
        let unread: Vec<&str> = info.custom_mods[0].unread().collect();
        assert!(unread.is_empty(), "{unread:?}");
        let used = |name: &str| {
            info.patches
                .iter()
                .find(|p| p.name == name)
                .map(|p| p.lines.clone())
                .unwrap()
        };
        assert_eq!(
            used("ambush"),
            ["50% increased Damage with Ambushing Skills"]
        );
        assert_eq!(used("darkness"), ["+5 to Maximum Darkness"]);
        assert!(hit > base * 2.55, "{base} -> {hit}");
        // Darkness off: its line isn't read, its more damage gone.
        let (_, no_dark, info) = ambush(&["darkness"]);
        assert!(no_dark < hit / 1.5 && no_dark > base * 1.5, "{no_dark}");
        let unread: Vec<&str> = info.custom_mods[0].unread().collect();
        assert_eq!(unread, ["+5 to Maximum Darkness"]);
        // Both off: PoB as it is, the ambush line unread.
        let (_, plain, info) = ambush(&["ambush", "darkness"]);
        assert!(info.custom_mods[0].unread().count() == 2);
        set_patches_off(&[]);
        assert!((plain - base).abs() < 0.01, "{base} {plain}");
    }

    /// The Configuration window leaves out PoB's options that only Path of
    /// Exile 1 can make true (Chaotic Might, Adrenaline, Unnerve, Covered
    /// in Ash or Frost): PoB-PoE2 shows them to every build, yet nothing in
    /// PoE2 (gear, passives, skills) gives them. One set anyway (a build
    /// from before, or a by-hand test) still shows, so it can be cleared.
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_leaves_out_poe1_only_options() {
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        let listed = |calc: &mut Calc| -> Vec<String> {
            let info = calc.config(None).unwrap();
            info.sections
                .iter()
                .flat_map(|s| s.options.iter().map(|o| o.var.clone()))
                .collect()
        };
        let vars = listed(&mut calc);
        for gone in POE1_ONLY_OPTIONS {
            assert!(!vars.iter().any(|v| v == gone), "{gone} listed");
        }
        // PoE2's own buffs PoB shows the same way are still there.
        for kept in [
            "buffOnslaught",
            "buffArcaneSurge",
            "conditionEnemyIntimidated",
        ] {
            assert!(vars.iter().any(|v| v == kept), "{kept} missing");
        }
        // Set, it shows (as PoB's red "set but unused" options do).
        calc.edit(
            &Change::Config {
                var: "buffChaoticMight".into(),
                value: Some(json!(true)),
            },
            None,
        )
        .unwrap();
        assert!(listed(&mut calc).iter().any(|v| v == "buffChaoticMight"));
    }

    /// PoB's options the Configuration window leaves out (driver.lua's
    /// POE1_ONLY), as the test above checks them.
    const POE1_ONLY_OPTIONS: [&str; 5] = [
        "buffChaoticMight",
        "buffAdrenaline",
        "conditionEnemyUnnerved",
        "conditionEnemyCoveredInAsh",
        "conditionEnemyCoveredInFrost",
    ];

    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_stacks_necrotic_poison_with_the_patch() {
        use pricer_core::pob::{Change, CustomModGroup};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let poison = "100% chance to Poison on Hit\n50% increased Poison Duration";
        let dps = |off: &[&str], extra: &str| {
            set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            calc.load(&build).unwrap();
            let e = calc
                .edit(
                    &Change::CustomMods {
                        groups: vec![CustomModGroup {
                            title: "Poison".into(),
                            enabled: true,
                            text: format!("{poison}{extra}"),
                        }],
                    },
                    None,
                )
                .unwrap();
            e.build.dps.unwrap()
        };
        let plain = dps(&[], "");
        // Necrotic: no stack limit, so more poisons count.
        let necrotic = dps(&[], "\nPoison you inflict is Necrotic");
        assert!(necrotic > plain * 1.2, "{plain} -> {necrotic}");
        // Re-inflicted as Necrotic on expiry: more poisons too.
        let again = dps(
            &[],
            "\nNon-Necrotic Poison you inflict has 50% chance to be re-inflicted as \
             Necrotic Poison after expiring, with an unscalable duration of 16 seconds",
        );
        assert!(again > plain * 1.2, "{plain} -> {again}");
        // The patch off: as PoB has it.
        let off = dps(&["necrotic"], "\nPoison you inflict is Necrotic");
        set_patches_off(&[]);
        assert!((off - plain).abs() < 0.01, "{plain} {off}");
    }

    /// The Character window's "Elemental DPS", checked against PoB itself:
    /// PoB's Hit DPS once the build can "Deal no Non-Elemental Damage" is
    /// the elemental part of the hits, whatever way we split them. With one
    /// weapon, with two (each hand its own damage), with crits. Ignite is
    /// counted while it's Fire, and not once it deals Chaos.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_tells_elemental_dps() {
        use pricer_core::pob::CustomModGroup;
        use pricer_core::sheet::plain;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        // The elemental line, the note under it, PoB's ignite and raw hit
        // DPS, with these custom modifiers.
        let look = |calc: &mut Calc, text: &str, main: Option<SkillAt>| {
            calc.edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "Test".into(),
                        enabled: true,
                        text: text.into(),
                    }],
                },
                None,
            )
            .unwrap();
            let sheet = calc.sheet(main).unwrap();
            let number = |label: &str| -> Option<f64> {
                let l = sheet.lines.iter().find(|l| plain(&l.label) == label)?;
                plain(l.value.as_deref()?).replace(',', "").parse().ok()
            };
            let at = (sheet.lines.iter()).position(|l| plain(&l.label) == "Elemental DPS:");
            let note = at.map(|i| plain(&sheet.lines[i + 1].label));
            println!("{text:?}: {:?} {note:?}", number("Elemental DPS:"));
            (
                number("Elemental DPS:"),
                note.unwrap_or_default(),
                number("Ignite DPS:").unwrap_or(0.0),
                number("Hit DPS:"),
            )
        };
        let close = |a: f64, b: f64| (a - b).abs() < 0.11 + b.abs() * 1e-4;
        let mods = "Adds 100 to 200 Cold Damage to Attacks\n\
                    Adds 10 to 300 Lightning Damage to Attacks\n\
                    +30% to Critical Hit Chance";
        let (elemental, note, _, all) = look(&mut calc, mods, None);
        let (_, _, _, only) = look(
            &mut calc,
            &format!("{mods}\nDeal no Non-Elemental Damage"),
            None,
        );
        let (elemental, all, only) = (elemental.unwrap(), all.unwrap(), only.unwrap());
        assert!(close(elemental, only), "{elemental} {only}");
        assert!(elemental < all, "the crossbow's Physical isn't in it");
        assert_eq!(note, "hits only");
        // Its hover: each element, the total, and what isn't counted.
        look(&mut calc, mods, None);
        let lines = calc
            .breakdown("Pricer.ElementalDPS", Some("player"), None)
            .unwrap()
            .plain_lines();
        println!("{lines:#?}");
        assert!(lines.iter().any(|l| l.contains("Cold hits")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("Not poison")), "{lines:?}");
        // Ignite: in it while it's Fire damage.
        let fire = "Adds 500 to 900 Fire Damage to Attacks\n100% chance to Ignite";
        let (with, note, ignite, _) = look(&mut calc, fire, None);
        assert!(ignite > 0.0 && note.contains("ignite"), "{ignite} {note}");
        let chaos = format!("{fire}\nIgnite you inflict deals Chaos Damage instead of Fire Damage");
        let (without, note, _, _) = look(&mut calc, &chaos, None);
        assert_eq!(note, "hits only");
        assert!(close(with.unwrap() - ignite, without.unwrap()));
        // None: no line.
        assert_eq!(look(&mut calc, "Deal no Elemental Damage", None).0, None);
        // Two daggers of unlike damage, for a skill told by its average hit:
        // PoB lists no Hit DPS then, so its raw number is asked for.
        for (slot, added) in [("Weapon 1", ""), ("Weapon 2", "Adds 50 to 90 Cold Damage")] {
            let item = format!(
                "Rarity: RARE\nTest Fang\nGlass Shank\n--------\nItem Level: 80\n--------\n\
                 Adds 20 to 30 Physical Damage\n{added}\n"
            );
            let slot = slot.into();
            calc.edit(&Change::Equip { slot, item }, None).unwrap();
        }
        let e = calc
            .edit(
                &Change::AddGem {
                    group: 0,
                    name: "Viper Strike".into(),
                    replace: None,
                },
                None,
            )
            .unwrap();
        let at = e.build.skill_named("Viper Strike").expect("Viper Strike");
        let at = Some(SkillAt {
            group: at.group,
            active: at.active,
        });
        let (elemental, ..) = look(&mut calc, mods, at);
        look(
            &mut calc,
            &format!("{mods}\nDeal no Non-Elemental Damage"),
            at,
        );
        let (_, only) = calc.output(&["TotalDPS".to_owned()], false, at).unwrap();
        let only = only["TotalDPS"].as_f64().unwrap();
        assert!(close(elemental.unwrap(), only), "{elemental:?} {only}");
    }

    /// Viper Strike's "+1 Poisons from this Skill at the same time while
    /// you are Dual Wielding" (the viper_dual patch; PoB-PoE2 0.26 maps
    /// only the gem's 30% less while dual wielding). Two daggers: its
    /// poison limit is 2 with the patch, PoB's 1 without; one dagger: 1
    /// either way; Lethal Venom's one regular poison: 1 even dual wielding.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_gives_viper_strike_a_second_poison_dual_wielding() {
        use pricer_core::pob::CustomModGroup;
        use pricer_core::rotation::{Settings, StepAsk};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let dagger = "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n";
        // Viper Strike's poison limit, as the rotation is given it.
        let limit = |off: &[&str], daggers: usize, extra: &str| {
            set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            calc.load(&build).unwrap();
            for slot in ["Weapon 1", "Weapon 2"].iter().take(daggers) {
                calc.edit(
                    &Change::Equip {
                        slot: (*slot).into(),
                        item: dagger.into(),
                    },
                    None,
                )
                .unwrap();
            }
            // One dagger: the fixture's Weapon 2 is empty (its crossbow
            // takes both hands), so Weapon 1's dagger is wielded alone.
            calc.edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "Poison".into(),
                        enabled: true,
                        text: format!("100% chance to Poison on Hit{extra}"),
                    }],
                },
                None,
            )
            .unwrap();
            let e = calc
                .edit(
                    &Change::AddGem {
                        group: 0,
                        name: "Viper Strike".into(),
                        replace: None,
                    },
                    None,
                )
                .unwrap();
            let at = e.build.skill_named("Viper Strike").expect("Viper Strike");
            let answer = calc
                .rotation(
                    &[StepAsk {
                        group: at.group,
                        active: at.active,
                        part: None,
                        variants: vec![Settings::new()],
                    }],
                    None,
                    None,
                )
                .unwrap();
            let poison = answer.steps[0].variants[0]
                .ailments
                .iter()
                .find(|a| a.kind == "Poison")
                .cloned()
                .expect("a poison");
            poison.limit.unwrap_or(f64::INFINITY)
        };
        let dual = limit(&[], 2, "");
        let dual_pob = limit(&["viper_dual"], 2, "");
        let one = limit(&[], 1, "");
        let lethal = limit(
            &[],
            2,
            "\nCannot inflict non-Necrotic Poison on targets already inflicted with \
             non-Necrotic Poison",
        );
        set_patches_off(&[]);
        // Two poisons with two daggers, never three: PoB 0.27 maps the
        // gem's "+1 Poisons ... while Dual Wielding" itself, and the patch
        // then adds nothing (a skill stat PoB maps is PoB's alone). PoB
        // 0.26 maps nothing: there the patch gives the second.
        assert_eq!(dual, 2.0, "two daggers, patched");
        assert!(
            dual_pob == 1.0 || dual_pob == 2.0,
            "two daggers, PoB as it is: {dual_pob}"
        );
        assert_eq!(one, 1.0, "one dagger");
        assert_eq!(lethal, 1.0, "Lethal Venom's one regular poison");
    }

    /// Bursting Plague (the plague patch): Viper Strike with the support
    /// tells the rotation its poisons build Plague (100%, up to 20% of
    /// life), and the support's Plague Burst comes as damage for one
    /// Plague, worked out at 20% of a normal monster's life or at the
    /// Plague the step asks for; every answer has that life.
    #[test]
    #[ignore = "needs a PathOfBuilding-PoE2 clone in POE2_PRICER_POB_DIR"]
    fn a_copy_of_pobs_source_gives_the_rotation_bursting_plague() {
        use pricer_core::rotation::{PLAGUE_BURST, PLAGUE_STORED, Settings, StepAsk};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let dagger = "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n";
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        calc.edit(
            &Change::Equip {
                slot: "Weapon 1".into(),
                item: dagger.into(),
            },
            None,
        )
        .unwrap();
        calc.edit(
            &Change::AddGem {
                group: 0,
                name: "Viper Strike".into(),
                replace: None,
            },
            None,
        )
        .unwrap();
        let b = calc.config(None).unwrap().build;
        let strike = b.skill_named("Viper Strike").expect("Viper Strike");
        assert!(b.skill_named(PLAGUE_BURST).is_none());
        calc.edit(
            &Change::AddGem {
                group: strike.group,
                name: "Bursting Plague".into(),
                replace: None,
            },
            None,
        )
        .unwrap();
        let b = calc.config(None).unwrap().build;
        let burst = b
            .skill_named(PLAGUE_BURST)
            .unwrap_or_else(|| panic!("no Plague Burst in {:?}", b.skills));
        assert_eq!(burst.group, strike.group);
        let mut at_1000 = Settings::new();
        at_1000.insert(PLAGUE_STORED.into(), json!(1000));
        let answer = calc
            .rotation(
                &[
                    StepAsk {
                        group: strike.group,
                        active: strike.active,
                        part: None,
                        variants: vec![Settings::new()],
                    },
                    StepAsk {
                        group: burst.group,
                        active: burst.active,
                        part: None,
                        variants: vec![Settings::new(), at_1000],
                    },
                ],
                None,
                None,
            )
            .unwrap();
        let vs = &answer.steps[0].variants[0];
        let plague = vs.plague.as_ref().expect("Viper Strike's plague facts");
        assert!((plague.share - 1.0).abs() < 1e-9, "{plague:?}");
        assert!((plague.cap - 0.2).abs() < 1e-9, "{plague:?}");
        let life = vs.enemy_life.expect("the enemy's life");
        assert!(life > 10.0, "{life}");
        let pb = &answer.steps[1].variants;
        let per = pb[0].plague_burst.expect("Plague Burst's damage a Plague");
        let per_1000 = pb[1].plague_burst.expect("at 1000 Plague");
        // The build's physical modifiers, its crits and the enemy's armour
        // move it from 1, not by orders of magnitude.
        assert!(per > 0.2 && per < 20.0, "{per}");
        assert!(per_1000 > 0.2 && per_1000 < 20.0, "{per_1000}");
        // Its hit isn't the step's own: the rotation makes it of Plague.
        assert!(pb[0].hit.unwrap_or(0.0) == 0.0, "{:?}", pb[0].hit);
        eprintln!("life {life}, burst per Plague {per} (at 20%), {per_1000} (at 1000)");
        // The whole rotation, Viper Strike on a pack of 5 that dies: the
        // enemies are killed, some burst, and the burst has its row.
        use pricer_core::rotation::{Rotation, Step};
        let rotation = Rotation {
            steps: vec![Step::new("Viper Strike")],
            pack: 5,
            kills: true,
            // Low enough for the fixture's Viper Strike to kill.
            enemy_life: Some(2000.0),
            ..Rotation::default()
        };
        let worked = calc.work_rotation(&b, &rotation, None).unwrap();
        let r = worked
            .result
            .unwrap_or_else(|| panic!("{:?}", worked.problem));
        let k = r.kills.clone().expect("kills");
        eprintln!("{k:?}\n{:#?}", r.steps);
        assert!(k.killed_per_second > 0.0, "{k:?}");
        assert!(k.bursts_per_pack.unwrap_or(0.0) > 0.0, "{k:?}");
        assert!(
            r.steps
                .iter()
                .any(|s| s.name == PLAGUE_BURST && s.pack_dps > 0.0)
        );
    }

    /// The Trader on weapon set II (Ches, 2026-12-21: a build with other
    /// weapons on each set must let one pick the set): set II's weapon
    /// slots are listed, PoB's numbers are worked out in set II, a search
    /// for its weapon slot is made, and afterwards the build is back on
    /// the set it had in use (the helper keeps the build between asks).
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_trades_in_another_weapon_set() {
        use pricer_core::trader::{Augments, SearchOptions};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        let slots = |info: &TraderInfo| -> Vec<String> {
            info.slots.iter().map(|s| s.slot.clone()).collect()
        };
        let one = calc.trader(None, None).unwrap();
        assert!(
            slots(&one).contains(&"Weapon 1".to_owned()),
            "{:?}",
            slots(&one)
        );
        assert_eq!(one.weapon_set_in_use, Some(1));
        assert!(one.weapon_sets.unwrap_or(0) >= 2, "{:?}", one.weapon_sets);
        let two = calc.trader(None, Some(2)).unwrap();
        eprintln!("set II: {:?}, worked in {:?}", slots(&two), two.weapon_set);
        assert!(
            !slots(&two).contains(&"Weapon 1".to_owned()),
            "{:?}",
            slots(&two)
        );
        assert!(
            slots(&two).contains(&"Weapon 1 Swap".to_owned()),
            "{:?}",
            slots(&two)
        );
        assert!(slots(&two).contains(&"Helmet".to_owned()));
        assert_eq!(two.weapon_set, Some(2));
        let options = SearchOptions {
            status: "securable".into(),
            weights: pricer_core::trader::default_weights(),
            corrupted: false,
            mirrored: false,
            augments: Augments::Remove,
            max_price: None,
            max_price_type: None,
            max_level: None,
            weapon_set: Some(2),
            rotation: None,
            jewel: None,
            kind: None,
        };
        let query = calc
            .trade_query("Weapon 1 Swap", &options, None, None)
            .unwrap();
        assert_eq!(query["stats"][0]["type"], "weight", "{query}");
        // Put back: set I's slots again.
        let again = calc.trader(None, None).unwrap();
        assert_eq!(slots(&again), slots(&one));
        assert_eq!(again.weapon_set, one.weapon_set);
    }

    /// The fixture with a claw in its main hand and `off_hand` (an item's
    /// text; none: empty) beside it: a build that can hold a shield, a
    /// buckler, a focus or a sceptre, which the fixture's crossbow can't.
    fn one_handed(off_hand: Option<&str>) -> (Calc, tempfile::TempDir) {
        use pricer_core::pob::{Change, NewItem};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        calc.load(&fixture).unwrap();
        let knife =
            "Rarity: RARE\nGale Bite\nGlass Shank\nImplicits: 0\n40% increased Attack Speed";
        // In both weapon sets: the fixture's skills need its crossbow, and
        // the search follows them to whichever set still holds one.
        for (slot, item) in [
            ("Weapon 1", Some(knife)),
            ("Weapon 2", off_hand),
            ("Weapon 1 Swap", Some(knife)),
            ("Weapon 2 Swap", off_hand),
        ] {
            let Some(item) = item else { continue };
            calc.edit(
                &Change::AddItem {
                    item: NewItem::Text { item: item.into() },
                    wear: true,
                    slot: Some(slot.into()),
                    active: false,
                },
                None,
            )
            .unwrap();
        }
        (calc, cache)
    }

    const A_SHIELD: &str = "Rarity: RARE\nDoom Ward\nSplintered Tower Shield\nImplicits: 0\n+60 to maximum Life\n+20% to Fire Resistance";
    const A_BUCKLER: &str =
        "Rarity: RARE\nGale Guard\nLeather Buckler\nImplicits: 0\n+60 to maximum Life";

    /// The trade site's category a weighted search looks in.
    fn category(query: &Value) -> &str {
        query
            .pointer("/filters/type_filters/filters/category/option")
            .and_then(Value::as_str)
            .unwrap_or("none")
    }

    /// Bucklers are Shields to PoB up to 0.27 (its bases' type), but a category of
    /// their own on the trade site: a worn buckler was searched for among
    /// the shields, where the site lists none (2026-12-24, from Ches's "I
    /// wonder if I should expand to focus' and other offhands?").
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_worn_buckler_is_searched_among_the_bucklers() {
        let options = crate::trader::options(&pricer_core::Config::default(), None);
        for (worn, wanted) in [(A_SHIELD, "armour.shield"), (A_BUCKLER, "armour.buckler")] {
            let (mut calc, _cache) = one_handed(Some(worn));
            let query = calc.trade_query("Weapon 2", &options, None, None).unwrap();
            assert_eq!(category(&query), wanted);
        }
    }

    /// The off-hand's other kinds: which it can hold, a search for each in
    /// its own category with mods that kind has, and a listing scored there.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn an_off_hand_is_searched_for_other_kinds() {
        let options = |kind: Option<&str>| pricer_core::trader::SearchOptions {
            kind: kind.map(str::to_owned),
            max_level: Some(90),
            ..crate::trader::options(&pricer_core::Config::default(), None)
        };
        let (mut calc, _cache) = one_handed(Some(A_SHIELD));
        let info = calc.trader(None, None).unwrap();
        let hand = |info: &TraderInfo, slot: &str| {
            info.slots
                .iter()
                .find(|s| s.slot == slot)
                .and_then(|s| s.hand.clone())
        };
        let held = hand(&info, "Weapon 2").expect("an off-hand");
        assert_eq!(held.worn, "Shield");
        assert_eq!(held.every, ["Shield", "Buckler", "Focus", "Sceptre"]);
        assert!(held.kinds.iter().any(|k| k == "Dagger"), "{held:?}");
        assert!(!held.kinds.iter().any(|k| k == "Quiver"), "{held:?}");
        // The main hand keeps to the kind the build's skills use.
        assert_eq!(hand(&info, "Weapon 1"), None);
        let before = calc.build_code().unwrap();
        let mut mods = |kind| -> (String, f64, Vec<String>) {
            let q = calc
                .trade_query("Weapon 2", &options(kind), None, None)
                .unwrap();
            let ids = q["stats"][0]["filters"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f["id"].as_str().unwrap().to_owned())
                .collect();
            (
                category(&q).to_owned(),
                pricer_core::trader::min_weight(&q),
                ids,
            )
        };
        let (worn, _, _) = mods(None);
        assert_eq!(worn, "armour.shield");
        assert_eq!(mods(Some("Buckler")).0, "armour.buckler");
        let (focus, min, ids) = mods(Some("Focus"));
        assert_eq!(focus, "armour.focus");
        assert!(ids.len() > 3, "{ids:?}");
        // Something has to be beaten: the worn shield's 60 life and block.
        assert!(min > 0.0, "{min}");
        assert_eq!(mods(Some("Sceptre")).0, "weapon.sceptre");
        // The stand-in item isn't left in the build.
        assert_eq!(calc.build_code().unwrap(), before);
        let err = calc
            .trade_query("Weapon 2", &options(Some("Quiver")), None, None)
            .unwrap_err();
        assert!(err.to_string().contains("Quiver"), "{err}");
        let focus = "Rarity: RARE\nMind Song\nTwig Focus\nImplicits: 0\n+90 to maximum Life";
        let scores = calc
            .trade_score("Weapon 2", &[focus.into()], &options(None), None, None)
            .unwrap();
        assert!(
            scores[0].error.is_none() && scores[0].score.is_some(),
            "{scores:?}"
        );
        // Nothing worn: the first kind it can hold, not a wand's mods.
        let (mut calc, _cache) = one_handed(None);
        let info = calc.trader(None, None).unwrap();
        assert_eq!(hand(&info, "Weapon 2").unwrap().worn, "Shield");
        let q = calc
            .trade_query("Weapon 2", &options(None), None, None)
            .unwrap();
        assert_eq!(category(&q), "armour.shield");
    }

    /// A search weighs the ordinary mods of what it looks for. PoB
    /// 0.28.0's Trader lost every one a shield can have, and most of a
    /// quarterstaff's, when it split up its kinds (2026-12-24): a search
    /// for a shield was made of runes alone. The app puts them back
    /// (driver.lua, hands.restore_trade_mods), and leaves 0.27's be.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn shields_and_quarterstaves_are_searched_by_their_own_mods() {
        // The explicit mods a search weighs, by trade id.
        let weighed = |slot: &str, main: Option<SkillAt>, calc: &mut Calc| {
            let options = pricer_core::trader::SearchOptions {
                max_level: Some(90),
                ..crate::trader::options(&pricer_core::Config::default(), None)
            };
            let q = calc.trade_query(slot, &options, main, None).unwrap();
            let ids: Vec<String> = q["stats"][0]["filters"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|f| f["id"].as_str())
                .filter(|id| id.starts_with("explicit."))
                .map(str::to_owned)
                .collect();
            (category(&q).to_owned(), ids)
        };
        // "+# to maximum Life", which each of these can have.
        const LIFE: &str = "explicit.stat_3299347043";
        for (worn, wanted) in [
            (A_SHIELD, "armour.shield"),
            (
                "Rarity: RARE\nDoom Ward\nHardwood Targe\nImplicits: 0\n+10 to maximum Life",
                "armour.shield",
            ),
            (A_BUCKLER, "armour.buckler"),
        ] {
            let (mut calc, _cache) = one_handed(Some(worn));
            let (found, ids) = weighed("Weapon 2", None, &mut calc);
            println!("{wanted}: {ids:?}");
            assert_eq!(found, wanted);
            assert!(ids.iter().any(|id| id == LIFE), "{wanted}: {ids:?}");
            assert!(ids.len() > 5, "{wanted}: {ids:?}");
        }
        let (mut calc, _cache) = one_handed(None);
        // For a skill used with one, or no weapon mod is worth a thing.
        for slot in ["Weapon 1", "Weapon 1 Swap"] {
            let item = "Rarity: RARE\nGale Song\nWrapped Quarterstaff\nImplicits: 0\nAdds 5 to 9 Physical Damage";
            calc.edit(
                &Change::Equip {
                    slot: slot.into(),
                    item: item.into(),
                },
                None,
            )
            .unwrap();
        }
        let strike = Change::AddGem {
            group: 0,
            name: "Falling Thunder".into(),
            replace: None,
        };
        let build = calc.edit(&strike, None).unwrap().build;
        let at = build.skill_named("Falling Thunder").unwrap();
        let main = SkillAt {
            group: at.group,
            active: at.active,
        };
        let (found, ids) = weighed("Weapon 1", Some(main), &mut calc);
        println!("quarterstaff: {ids:?}");
        assert_eq!(found, "weapon.warstaff");
        // "#% increased Attack Speed" and "Adds # to # Physical Damage"
        // (a weapon's own).
        for id in ["explicit.stat_210067635", "explicit.stat_1940865751"] {
            assert!(ids.iter().any(|i| i == id), "{id}: {ids:?}");
        }
    }

    /// The item editor's essences: the game's name for the kind
    /// ("Warstaff", "TowerShield") is neither PoB 0.27's nor 0.28's.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn shields_and_quarterstaves_take_essences() {
        let (mut calc, _cache) = one_handed(None);
        for base in [
            "Splintered Tower Shield",
            "Hardwood Targe",
            "Leather Buckler",
            "Wrapped Quarterstaff",
            "Ashen Staff",
        ] {
            let item = format!("Rarity: RARE\nDoom Ward\n{base}\nImplicits: 0");
            let mods = calc.item_mods(&item).unwrap();
            let essence = mods.sources.iter().find(|s| s.id == "ESSENCE");
            let first = essence.map(|s| s.mods[0].id.clone());
            let first = first.unwrap_or_else(|| panic!("{base}: no essences"));
            calc.item_add_mod(&item, "ESSENCE", &first).unwrap();
        }
    }

    /// Patch 1.0.1 in the rotation's numbers (PoB's data from 0.28):
    /// Herald of Plague spreads each poison to a number of enemies, and
    /// Multitrap deals 20% less damage and takes a cooldown use (its two
    /// more traps land apart, so they add nothing on one enemy). On an
    /// older PoB none of it is there, and nothing changes.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_counts_patch_1_0_1() {
        use pricer_core::rotation::{Settings, StepAsk};
        let dir = PathBuf::from(std::env::var("POE2_PRICER_POB_DIR").unwrap());
        let gems = std::fs::read_to_string(dir.join("src/Data/Skills/sup_dex.lua")).unwrap();
        let since_1_0_1 = gems.contains("support_multithrow_damage_+%_final");
        // The Herald first, with the claw (it can't be up with a trap).
        let (mut calc, _cache) = one_handed(None);
        for name in ["Herald of Plague", "Viper Strike"] {
            let change = Change::AddGem {
                group: 0,
                name: name.into(),
                replace: None,
            };
            calc.edit(&change, None).unwrap();
        }
        let build = calc.config(None).unwrap().build;
        let at = build.skill_named("Viper Strike").unwrap();
        let ask = StepAsk {
            group: at.group,
            active: at.active,
            part: None,
            variants: vec![Settings::new()],
        };
        let answer = calc.rotation(&[ask], None, None).unwrap();
        let strike = &answer.steps[0].variants[0];
        println!("{strike:?}");
        assert!(strike.poison_spread_on_kill.is_some());
        let most = strike.poison_spread_targets;
        if since_1_0_1 {
            assert!((3.0..=7.0).contains(&most.unwrap()), "{most:?}");
        } else {
            assert_eq!(most, None);
        }
        // Traps are thrown with a trap in hand.
        for slot in ["Weapon 1", "Weapon 1 Swap"] {
            let item =
                "Rarity: RARE\nDoom Snare\nLead Trap\nImplicits: 0\nAdds 20 to 34 Physical Damage";
            calc.edit(
                &Change::Equip {
                    slot: slot.into(),
                    item: item.into(),
                },
                None,
            )
            .unwrap();
        }
        let add = |calc: &mut Calc, group: u32, name: &str| {
            let change = Change::AddGem {
                group,
                name: name.into(),
                replace: None,
            };
            calc.edit(&change, None).unwrap().build
        };
        let mut group = 0;
        let mut numbers = |support: Option<&str>| {
            let b = match support {
                Some(name) => add(&mut calc, group, name),
                None => add(&mut calc, 0, "Fire Trap"),
            };
            let at = b.skill_named("Fire Trap").unwrap();
            group = at.group;
            let ask = StepAsk {
                group: at.group,
                active: at.active,
                part: None,
                variants: vec![Settings::new()],
            };
            calc.rotation(&[ask], None, None).unwrap().steps[0].variants[0].clone()
        };
        let plain = numbers(None);
        let multi = numbers(Some("Multitrap"));
        println!("{plain:?}\n{multi:?}");
        assert!(plain.trap);
        let gain = multi.hit.unwrap() / plain.hit.unwrap();
        if since_1_0_1 {
            assert!((gain - 0.8).abs() < 0.02, "{gain}");
            assert_eq!(
                multi.stored_uses.unwrap_or(1.0),
                plain.stored_uses.unwrap() - 1.0
            );
        } else {
            assert!((gain - 1.0).abs() < 1e-6, "{gain}");
        }
    }

    /// The Trader's uniques (Ches, 2026-12-24), on PoB's own source: the
    /// ones that gain most in the slot, best first, and none left in the
    /// build; for an off-hand, of the kinds asked; none too dear or above
    /// the character.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn the_uniques_that_help_a_slot_most_are_picked() {
        let options = |max_level| pricer_core::trader::SearchOptions {
            max_level,
            ..crate::trader::options(&pricer_core::Config::default(), None)
        };
        let (mut calc, _cache) = one_handed(Some(A_SHIELD));
        let before = calc.build_code().unwrap();
        let mut picks = |slot: &str, kinds: &[&str], skip: &[String], level| {
            let kinds: Vec<String> = kinds.iter().map(|k| (*k).to_owned()).collect();
            let picks = calc
                .trade_uniques(slot, &kinds, skip, &options(level), None, None)
                .unwrap();
            eprintln!("{slot} {kinds:?} {level:?}: {picks:?}");
            picks
        };
        for slot in ["Ring 1", "Helmet", "Body Armour", "Belt"] {
            let best = picks(slot, &[], &[], None);
            assert_eq!(best.len(), pricer_core::trader::UNIQUES_LOOKED_UP, "{slot}");
            assert!(best.is_sorted_by(|a, b| a.score >= b.score), "{best:?}");
            assert!(best.iter().all(|u| u.score > 0.0 && !u.base.is_empty()));
            // Too dear: the next best moves up.
            let without = picks(slot, &[], &[best[0].name.clone()], None);
            assert_eq!(without[0].name, best[1].name);
        }
        // A level 1 character can wear next to none of them.
        let low = picks("Body Armour", &[], &[], Some(1));
        let any = picks("Body Armour", &[], &[], None);
        assert_ne!(low, any);
        // An off-hand's: the kind worn, or those asked.
        let shields = picks("Weapon 2", &[], &[], None);
        assert_eq!(shields, picks("Weapon 2", &["Shield"], &[], None));
        assert_eq!(calc.build_code().unwrap(), before);
        // Nothing worn: no kind to go by, so only the kinds asked. (Beside
        // the shield no unique focus gains anything.)
        let (mut calc, _cache) = one_handed(None);
        let mut picks = |kinds: &[String]| {
            calc.trade_uniques("Weapon 2", kinds, &[], &options(None), None, None)
                .unwrap()
        };
        assert_eq!(picks(&[]), []);
        let foci = picks(&["Focus".to_owned()]);
        assert!(!foci.is_empty());
        assert!(foci.iter().all(|u| u.base.ends_with("Focus")), "{foci:?}");
    }

    /// The optimizer told the off-hand may be any kind buys from more than
    /// the kind worn: its search was of the worn kind alone, so "Any kind"
    /// found no focus and no buckler, and a slot locked to a focus with a
    /// shield worn threw every listing away.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn the_optimizer_buys_the_kinds_a_weapon_slot_may_take() {
        use pricer_core::optimize::{ANY_KIND, OptimizeRequest, RareSource};
        let skip = [
            "Helmet",
            "Body Armour",
            "Gloves",
            "Boots",
            "Amulet",
            "Ring 1",
            "Ring 2",
            "Ring 3",
            "Belt",
            "Weapon 1",
            "Jewels",
        ];
        let asked_for = |kinds: &[&str]| -> Vec<String> {
            let (mut calc, _cache) = one_handed(Some(A_SHIELD));
            let ask = OptimizeRequest {
                goal: "TotalEHP".into(),
                gems: false,
                items: false,
                passives: false,
                anoints: false,
                jewels: false,
                socketables: false,
                flasks: false,
                rares: true,
                rares_from: RareSource::Trade,
                skip_slots: skip.iter().map(|s| (*s).to_owned()).collect(),
                slot_kinds: [(
                    "Weapon 2".to_owned(),
                    kinds.iter().map(|k| (*k).to_owned()).collect(),
                )]
                .into(),
                ..OptimizeRequest::default()
            };
            let mut seen = Vec::new();
            let mut search = |q: &Value, _: Option<f64>| {
                seen.push(category(q).to_owned());
                Ok(RareListings::default())
            };
            let info = calc
                .optimize_with(&ask, None, &mut |_| {}, Some(&mut search))
                .unwrap();
            eprintln!("{kinds:?}: {seen:?} {:?}", info.notes);
            seen
        };
        // The kind worn: one search, as ever.
        assert_eq!(asked_for(&[]), ["armour.shield"]);
        assert_eq!(asked_for(&["Focus"]), ["armour.focus"]);
        // PoB's Shield is two of the site's categories.
        assert_eq!(asked_for(&["Shield"]), ["armour.shield", "armour.buckler"]);
        let any = asked_for(&[ANY_KIND]);
        assert_eq!(any[0], "armour.shield", "the kind worn first");
        for wanted in ["armour.buckler", "armour.focus"] {
            assert!(any.iter().any(|c| c == wanted), "{any:?}");
        }
        // The trade site's limits: never every kind there is.
        assert!(any.len() <= 5, "{any:?}");
    }

    /// The Trader's jewel sockets (Ches, 2026-12-23), on PoB's own source:
    /// an allocated socket is listed with the kinds it takes and which one
    /// it is, each kind makes a search of its own (its mods, or the unique
    /// by name), a listing is scored in the socket, and "Put in build"
    /// puts it there. An item's own jewel socket (a weapon's, which PoB's
    /// Trader takes for the weapon) is searched for jewels too.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_trades_for_jewels() {
        use pricer_core::trader::{Augments, JewelKind, SearchOptions};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        let sockets = |info: &TraderInfo| -> Vec<pricer_core::trader::TraderSlot> {
            info.slots
                .iter()
                .filter(|s| s.jewel.is_some())
                .cloned()
                .collect()
        };
        // No socket allocated: none listed.
        assert_eq!(sockets(&calc.trader(None, None).unwrap()), vec![]);
        calc.edit(
            &Change::Alloc {
                node: 60735,
                attribute: None,
                weapon_set: None,
            },
            None,
        )
        .unwrap();
        let listed = sockets(&calc.trader(None, None).unwrap());
        eprintln!("{listed:#?}");
        assert_eq!(listed.len(), 1);
        let jewel = listed[0].jewel.clone().unwrap();
        assert_eq!(listed[0].slot, "Jewel 60735");
        assert_eq!(listed[0].name(), "Jewel 1");
        assert_eq!(jewel.kinds, JewelKind::ALL);
        assert!(jewel.near.is_some_and(|n| !n.is_empty()));
        let options = |kind: JewelKind| SearchOptions {
            status: "securable".into(),
            weights: pricer_core::trader::default_weights(),
            corrupted: true,
            mirrored: false,
            augments: Augments::CopyCurrent,
            max_price: None,
            max_price_type: None,
            max_level: None,
            weapon_set: None,
            rotation: None,
            jewel: Some(kind),
            kind: None,
        };
        let mods = |q: &Value| -> Vec<String> {
            q["stats"][0]["filters"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f["id"].as_str().unwrap().to_owned())
                .collect()
        };
        let category = "/filters/type_filters/filters/category/option";
        let mut asked = std::collections::HashMap::new();
        for kind in JewelKind::ALL {
            let started = std::time::Instant::now();
            // What a unique adds may be nothing to the fixture's build:
            // then PoB says it found no mods, not a search of nothing.
            match calc.trade_query("Jewel 60735", &options(kind), None, None) {
                Ok(q) => {
                    eprintln!(
                        "{kind:?}: {} mods in {:.1}s, min {}",
                        mods(&q).len(),
                        started.elapsed().as_secs_f64(),
                        q["stats"][0]["value"]["min"]
                    );
                    match kind {
                        JewelKind::Regular | JewelKind::TimeLost => {
                            assert_eq!(q.pointer(category), Some(&json!("jewel")), "{q}");
                        }
                        _ => assert_eq!(q["name"], kind.label(), "{q}"),
                    }
                    asked.insert(kind.label(), mods(&q));
                }
                Err(e) => {
                    eprintln!("{kind:?}: {e:#}");
                    assert!(!matches!(
                        kind,
                        JewelKind::Regular | JewelKind::Megalomaniac
                    ));
                    assert!(e.to_string().contains("helps the build"), "{e:#}");
                }
            }
        }
        if let Some(lost) = asked.get("Time-Lost") {
            assert_ne!(&asked["Regular"], lost);
        }
        // Scored in the socket, and put in it.
        let ruby = |line: &str| {
            format!("Rarity: RARE\nTest Spark\nRuby\n--------\nItem Level: 80\n--------\n{line}\n")
        };
        let good = ruby("20% increased Projectile Damage");
        let scores = calc
            .trade_score(
                "Jewel 60735",
                &[good.clone(), ruby("10% increased Light Radius")],
                &options(JewelKind::Regular),
                None,
                None,
            )
            .unwrap();
        eprintln!("{scores:#?}");
        assert!(scores.iter().all(|s| s.error.is_none()), "{scores:?}");
        assert!(scores[0].score > scores[1].score, "{scores:?}");
        // A Megalomaniac's notables aren't weighed up by what the jewel
        // worn already gives. Weights are shares of the build's numbers, so
        // a better build makes them all smaller; what must stay is how the
        // least of them compares with the best (PoB's own way added the
        // worn jewel's worth to each, which brings them together).
        let spread = |c: &mut Calc| {
            let q = c
                .trade_query("Jewel 60735", &options(JewelKind::Megalomaniac), None, None)
                .unwrap();
            let weights = q["stats"][0]["filters"].as_array().unwrap().clone();
            let of = |i: usize| weights[i]["value"]["weight"].as_f64().unwrap();
            of(weights.len() - 1) / of(0)
        };
        let empty = spread(&mut calc);
        calc.edit(
            &Change::Equip {
                slot: "Jewel 60735".into(),
                item: ruby("200% increased Projectile Damage"),
            },
            None,
        )
        .unwrap();
        let worn = spread(&mut calc);
        eprintln!("least / best notable: {empty} with the socket empty, {worn} with a jewel in");
        assert!((worn - empty).abs() < 0.1, "{empty} {worn}");
        let listed = sockets(&calc.trader(None, None).unwrap());
        assert!(listed[0].item.as_deref().unwrap().contains("Test Spark"));

        // A weapon with a jewel socket of its own (weapon set I asked for:
        // the Trader opens on the main skill's set, and this bow isn't it).
        calc.edit(
            &Change::Equip {
                slot: "Weapon 1".into(),
                item: "Rarity: RARE\nTest Bow\nCrude Bow\nItem Level: 80\nSockets: J\n\
                       Implicits: 0\n"
                    .into(),
            },
            None,
        )
        .unwrap();
        let info = calc.trader(None, Some(1)).unwrap();
        let inside = sockets(&info)
            .into_iter()
            .find(|s| s.slot.starts_with("Weapon 1 Jewel Socket"));
        eprintln!("{inside:?}");
        let inside = inside.expect("the bow's jewel socket");
        assert_eq!(inside.jewel.unwrap().kinds, [JewelKind::Regular]);
        let in_set_one = |kind| SearchOptions {
            weapon_set: Some(1),
            ..options(kind)
        };
        let q = calc
            .trade_query(&inside.slot, &in_set_one(JewelKind::Regular), None, None)
            .unwrap();
        assert_eq!(q.pointer(category), Some(&json!("jewel")), "{q}");
        let e = calc
            .trade_query(&inside.slot, &in_set_one(JewelKind::TimeLost), None, None)
            .unwrap_err();
        assert!(e.to_string().contains("doesn't take"), "{e:#}");
    }

    /// The Trader with the main skill kept to weapon set II while the build
    /// is on set I (Ches, 2026-12-23, a Duelist's Cyclone: "no skill of the
    /// build can be used in set I: numbers are for set II"). It opens on
    /// the skill's own set, with that set's weapons; set I picked by hand
    /// takes a skill that can be used there; both say which set the build
    /// keeps the skill to. Set I used to list set I's weapons with set
    /// II's numbers. Afterwards the build is on set I again.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_trades_with_a_skill_kept_to_the_other_set() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = set_locked_fixture(cache.path());
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let hv = calc
            .load(&build)
            .unwrap()
            .skill_named("High Velocity Rounds");
        assert!(hv.is_some());
        let weapon = |info: &TraderInfo| {
            info.slots
                .iter()
                .find(|s| s.slot.starts_with("Weapon 1"))
                .map(|s| s.slot.clone())
        };
        for _ in 0..2 {
            // Twice: the first ask must leave the build as it was.
            let opened = calc.trader(hv, None).unwrap();
            assert_eq!(opened.weapon_set_in_use, Some(1));
            assert_eq!(opened.weapon_set, Some(2));
            assert_eq!(weapon(&opened).as_deref(), Some("Weapon 1 Swap"));
            assert_eq!(opened.build.main_name(), Some("High Velocity Rounds"));
            let kept = opened.skill_sets.as_ref().unwrap();
            assert_eq!(
                (kept.skill.as_str(), &kept.sets[..]),
                ("High Velocity Rounds", &[2][..])
            );
            let one = calc.trader(hv, Some(1)).unwrap();
            assert_eq!(one.weapon_set, Some(1), "worked out in the set picked");
            assert_eq!(weapon(&one).as_deref(), Some("Weapon 1"));
            // The skill only set I has: the crossbow's own attack.
            assert_eq!(one.build.main_name(), Some("Crossbow Shot"));
            assert_eq!(one.skill_sets, opened.skill_sets);
        }
        // A skill used in both sets has nothing to say.
        let frag = calc
            .build
            .as_ref()
            .unwrap()
            .skill_named("Fragmentation Rounds");
        assert_eq!(calc.trader(frag, None).unwrap().skill_sets, None);
    }

    /// The Trader by the skill rotation's DPS (Ches, 2026-12-21: "give you
    /// the option to search by skill rotation dps"): with "RotationDPS" in
    /// the weights, PoB's own Trader weighs the slot's mods and scores the
    /// listings by the rotation the app plays out for each calculation. A
    /// ring adding attack damage raises the rotation (Viper Strike on a
    /// dagger) and says so in its lines; a ring of life doesn't; asked
    /// without a rotation, the search is refused with what to do.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_trades_by_the_rotations_dps() {
        use pricer_core::rotation::{Rotation, Step};
        use pricer_core::trader::{Augments, ROTATION_STAT, SearchOptions, StatWeight};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let dagger = "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n";
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        calc.edit(
            &Change::Equip {
                slot: "Weapon 1".into(),
                item: dagger.into(),
            },
            None,
        )
        .unwrap();
        calc.edit(
            &Change::AddGem {
                group: 0,
                name: "Viper Strike".into(),
                replace: None,
            },
            None,
        )
        .unwrap();
        let b = calc.config(None).unwrap().build;
        let strike = b.skill_named("Viper Strike").expect("Viper Strike");
        let main = Some(strike);
        let rotation = Rotation {
            steps: vec![Step::new("Viper Strike")],
            ..Rotation::default()
        };
        let options = SearchOptions {
            status: "securable".into(),
            weights: vec![StatWeight {
                stat: ROTATION_STAT.into(),
                weight: 1.0,
            }],
            corrupted: false,
            mirrored: false,
            augments: Augments::Remove,
            max_price: None,
            max_price_type: None,
            max_level: None,
            weapon_set: None,
            rotation: None,
            jewel: None,
            kind: None,
        };
        // No rotation: refused, saying where to make one.
        let e = calc
            .trade_query("Ring 1", &options, main, None)
            .unwrap_err()
            .to_string();
        assert!(e.contains("Skill rotation window"), "{e}");
        // PoB's search, weighted by the rotation.
        let started = std::time::Instant::now();
        let query = calc
            .trade_query("Ring 1", &options, main, Some(&rotation))
            .unwrap();
        let filters = query["stats"][0]["filters"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        eprintln!(
            "{} mods weighed in {:.1}s",
            filters.len(),
            started.elapsed().as_secs_f64()
        );
        assert_eq!(query["stats"][0]["type"], "weight", "{query}");
        assert!(!filters.is_empty(), "{query}");
        // The listings, scored by it.
        let attack = "Rarity: RARE\nTest Loop\nRuby Ring\n--------\nItem Level: 80\n--------\n\
                      Adds 10 to 20 Physical Damage to Attacks\n";
        let life = "Rarity: RARE\nTest Band\nRuby Ring\n--------\nItem Level: 80\n--------\n\
                    +50 to maximum Life\n";
        let scores = calc
            .trade_score(
                "Ring 1",
                &[attack.to_owned(), life.to_owned()],
                &options,
                main,
                Some(&rotation),
            )
            .unwrap();
        eprintln!("{scores:#?}");
        let (a, l) = (&scores[0], &scores[1]);
        assert!(a.error.is_none() && l.error.is_none(), "{scores:?}");
        let gain = |s: &Score| {
            s.details
                .iter()
                .find(|d| d.stat == ROTATION_STAT)
                .map(|d| d.change)
                .expect("the rotation's change")
        };
        assert!(gain(a) > 1.0, "{a:?}");
        assert!(gain(l).abs() < 0.5, "{l:?}");
        assert!(gain(a) > gain(l));
        assert!(
            a.lines
                .iter()
                .any(|x| x.text.contains("Skill rotation DPS") && x.good),
            "{:?}",
            a.lines
        );
        // The helper is still in step: PoB's own weights work after.
        let plain = SearchOptions {
            weights: pricer_core::trader::default_weights(),
            ..options
        };
        calc.trade_query("Ring 1", &plain, main, None).unwrap();
        // A jewel socket by the rotation: Megalomaniac's notables are
        // worked out by allocating each, which the rotation must play out
        // too, not only an item put in a slot.
        calc.edit(
            &Change::Alloc {
                node: 60735,
                attribute: None,
                weapon_set: None,
            },
            None,
        )
        .unwrap();
        use pricer_core::trader::JewelKind;
        for kind in [JewelKind::Regular, JewelKind::Megalomaniac] {
            let by_rotation = SearchOptions {
                weights: vec![StatWeight {
                    stat: ROTATION_STAT.into(),
                    weight: 1.0,
                }],
                jewel: Some(kind),
                ..plain.clone()
            };
            let started = std::time::Instant::now();
            let q = calc
                .trade_query("Jewel 60735", &by_rotation, main, Some(&rotation))
                .unwrap();
            let filters = q["stats"][0]["filters"].as_array().map_or(0, Vec::len);
            eprintln!(
                "{kind:?} by the rotation: {filters} mods in {:.1}s",
                started.elapsed().as_secs_f64()
            );
            assert!(filters > 0, "{q}");
        }
    }

    /// Darkness for the skill rotation (the darkness patch, Ches asked
    /// 2026-12-20): the pool's facts come with each step's numbers (the
    /// maximum with "+N to Maximum Darkness", Dark Fortune's regeneration,
    /// Dark Torture's cost, Conceal's gain), and Dark Torture's "30% less effect of
    /// Darkness" makes an Ambushing hit's 30 Darkness 42% more instead of
    /// 60%: its rotation numbers fall by 1.42 / 1.6. "Darkness expended by
    /// the hit" set to 0 leaves no Darkness more damage at all.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_tells_the_rotation_its_darkness() {
        use pricer_core::pob::CustomModGroup;
        use pricer_core::rotation::{Settings, StepAsk, StepNumbers};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let dagger = "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n";
        // Viper Strike's numbers (with Dark Torture or not) under these
        // Darkness settings, Ambushing.
        let run = |torture: bool, expended: &[i64]| -> Vec<StepNumbers> {
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            calc.load(&build).unwrap();
            calc.edit(
                &Change::Equip {
                    slot: "Weapon 1".into(),
                    item: dagger.into(),
                },
                None,
            )
            .unwrap();
            calc.edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "Darkness".into(),
                        enabled: true,
                        text: "Regenerate 3 Darkness per second\n+5 to Maximum Darkness".into(),
                    }],
                },
                None,
            )
            .unwrap();
            // Viper Strike in a group of its own (group 0: a new one),
            // Dark Torture put in that group.
            calc.edit(
                &Change::AddGem {
                    group: 0,
                    name: "Viper Strike".into(),
                    replace: None,
                },
                None,
            )
            .unwrap();
            let b = calc.config(None).unwrap().build;
            let at = b.skill_named("Viper Strike").expect("Viper Strike");
            if torture {
                calc.edit(
                    &Change::AddGem {
                        group: at.group,
                        name: "Dark Torture".into(),
                        replace: None,
                    },
                    None,
                )
                .unwrap();
            }
            let variants = expended
                .iter()
                .map(|d| {
                    let mut s = Settings::new();
                    s.insert("conditionAmbushing".into(), json!(true));
                    s.insert("darknessExpended".into(), json!(d));
                    s
                })
                .collect();
            let answer = calc
                .rotation(
                    &[StepAsk {
                        group: at.group,
                        active: at.active,
                        part: None,
                        variants,
                    }],
                    None,
                    None,
                )
                .unwrap();
            // Shroud with Conceal: 10 Darkness on entering Stealth.
            calc.edit(
                &Change::AddGem {
                    group: 0,
                    name: "Shroud".into(),
                    replace: None,
                },
                None,
            )
            .unwrap();
            let b = calc.config(None).unwrap().build;
            let shroud = b.skill_named("Shroud").expect("Shroud");
            calc.edit(
                &Change::AddGem {
                    group: shroud.group,
                    name: "Conceal".into(),
                    replace: None,
                },
                None,
            )
            .unwrap();
            let concealed = calc
                .rotation(
                    &[StepAsk {
                        group: shroud.group,
                        active: shroud.active,
                        part: None,
                        variants: vec![Settings::new()],
                    }],
                    None,
                    None,
                )
                .unwrap();
            let d = concealed.steps[0].variants[0].darkness.clone();
            assert_eq!(d.map(|d| d.on_stealth), Some(10.0), "Conceal");
            answer.steps[0].variants.clone()
        };
        let plain = run(false, &[0, 30]);
        let torture = run(true, &[0, 30]);
        let facts = plain[0]
            .darkness
            .clone()
            .expect("the darkness patch's facts");
        println!("{facts:?} / {:?}", torture[0].darkness);
        assert_eq!(facts.max, 35.0);
        assert_eq!(facts.regen, 3.0);
        assert_eq!(facts.cost, None);
        assert_eq!(
            torture[0].darkness.as_ref().and_then(|d| d.cost),
            Some(30.0)
        );
        let hit = |n: &StepNumbers| n.hit.unwrap_or(0.0);
        // No Darkness expended: the gem changes nothing.
        assert!(
            (hit(&torture[0]) / hit(&plain[0]) - 1.0).abs() < 1e-6,
            "{} vs {}",
            hit(&torture[0]),
            hit(&plain[0])
        );
        // 30 expended: 60% more plain, 42% with Dark Torture (before the
        // enemy's armour, which takes a little more off bigger hits).
        let more_plain = hit(&plain[1]) / hit(&plain[0]);
        let more_torture = hit(&torture[1]) / hit(&torture[0]);
        println!("30 Darkness: x{more_plain:.3} plain, x{more_torture:.3} with Dark Torture");
        assert!(more_plain > 1.45 && more_plain < 1.61, "{more_plain}");
        assert!(more_torture > 1.3 && more_torture < 1.43, "{more_torture}");
        assert!(more_torture < more_plain - 0.1);
    }

    /// The impale patch's lines (PoB gap scan, 2026-12-19: every Impale
    /// line on the tree, coins and jewels was unread). With them, Ethereal
    /// Knives' Impales are 50% stronger and 25 can stay on an enemy, a
    /// dagger attack hit Extracts 1.5, and Festering Wounds' poison
    /// magnitude counts per Impale on the enemy; with the patch off the
    /// lines are unread, as PoB has them.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_reads_impale_lines_with_the_patch() {
        use pricer_core::pob::CustomModGroup;
        use pricer_core::rotation::{Settings, StepAsk, StepNumbers};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let dagger = "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n";
        let lines = "50% increased Impale Magnitude\n\
                     You can apply +5 Maximum Impales on targets\n\
                     50% Surpassing chance to extract an additional Impale\n\
                     Impales inflicted are Spectral\n\
                     10% increased Magnitude of Poison you inflict per Impale on target";
        // The knives' and the strike's rotation numbers, and what PoB's
        // Configuration window says of the custom lines.
        let run = |off: &[&str], text: &str| {
            set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            calc.load(&build).unwrap();
            for slot in ["Weapon 1", "Weapon 2"] {
                calc.edit(
                    &Change::Equip {
                        slot: slot.into(),
                        item: dagger.into(),
                    },
                    None,
                )
                .unwrap();
            }
            calc.edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "Impale".into(),
                        enabled: true,
                        text: format!("100% chance to Poison on Hit\n{text}"),
                    }],
                },
                None,
            )
            .unwrap();
            for gem in ["Ethereal Knives", "Viper Strike"] {
                calc.edit(
                    &Change::AddGem {
                        group: 0,
                        name: gem.into(),
                        replace: None,
                    },
                    None,
                )
                .unwrap();
            }
            let info = calc.config(None).unwrap();
            let b = info.build.clone();
            let ask = |name: &str| {
                let at = b.skill_named(name).expect(name);
                StepAsk {
                    group: at.group,
                    active: at.active,
                    part: None,
                    variants: vec![Settings::new()],
                }
            };
            let answer = calc
                .rotation(&[ask("Ethereal Knives"), ask("Viper Strike")], None, None)
                .unwrap();
            let first = |i: usize| -> StepNumbers { answer.steps[i].variants[0].clone() };
            (first(0), first(1), info, calc, cache)
        };
        let (plain_k, plain_s, _, _, _) = run(&[], "");
        // Festering Wounds' line with no Impales set: nothing (PoB's own
        // count would have taken PoE1's 5).
        let (_, festering, _, _, _) = run(
            &[],
            "10% increased Magnitude of Poison you inflict per Impale on target",
        );
        let (k, s, info, mut calc, _keep) = run(&[], lines);
        let unread: Vec<&str> = info.custom_mods[0].unread().collect();
        assert!(unread.is_empty(), "{unread:?}");
        let pk = plain_k.impales.clone().expect("Ethereal Knives Impale");
        let ik = k.impales.clone().expect("Ethereal Knives Impale");
        println!("plain {pk:?} / {plain_s:?}\npatched {ik:?} / {s:?}");
        assert!(
            (ik.magnitude / pk.magnitude - 1.5).abs() < 0.01,
            "{} -> {}",
            pk.magnitude,
            ik.magnitude
        );
        assert_eq!(pk.limit, None);
        assert_eq!(ik.limit, Some(25.0));
        assert!(!pk.spectral && ik.spectral);
        assert!(plain_s.attack_hit && s.attack_hit);
        assert_eq!(plain_s.extracts, None);
        assert_eq!(s.extracts, Some(1.5));
        // What an Extracted Impale's damage is worth to the strike's Poison:
        // one application over the damage PoB worked it out from. Poison is
        // 20% of the hit a second, times the build's Poison magnitude
        // (Viper Strike's own more is why it is past 0.2).
        let worth = plain_s
            .ailments
            .iter()
            .find(|a| a.kind == "Poison")
            .and_then(|a| a.per_damage)
            .expect("the Poison's worth per point of damage");
        println!("poison a second per point of damage: {worth}");
        assert!(worth > 0.2 && worth < 2.0, "{worth}");
        // Festering Wounds' line: more poison with Impales on the enemy.
        let poison = |n: &StepNumbers| -> f64 {
            n.ailments
                .iter()
                .find(|a| a.kind == "Poison")
                .map(|a| a.each_dps)
                .unwrap_or(0.0)
        };
        assert!(
            (poison(&festering) - poison(&plain_s)).abs() < 1e-9,
            "no Impales set: {} vs {}",
            poison(&festering),
            poison(&plain_s)
        );
        let before = poison(&s);
        calc.edit(
            &Change::Config {
                var: "impalesOnEnemyPatched".into(),
                value: Some(json!(10)),
            },
            None,
        )
        .unwrap();
        let b = calc.config(None).unwrap().build;
        let at = b.skill_named("Viper Strike").unwrap();
        let again = calc
            .rotation(
                &[StepAsk {
                    group: at.group,
                    active: at.active,
                    part: None,
                    variants: vec![Settings::new()],
                }],
                None,
                None,
            )
            .unwrap();
        let after = poison(&again.steps[0].variants[0]);
        assert!(
            after > before * 1.3,
            "10 Impales x 10% more poison: {before} -> {after}"
        );
        // The patch off: the lines unread, as PoB has them.
        let (_, _, info, _, _) = run(&["impale"], lines);
        set_patches_off(&[]);
        assert_eq!(info.custom_mods[0].unread().count(), 5);
    }

    /// The cooldown_uses, critical_weakness and withered patches' new
    /// pieces (PoB gap scan, 2026-12-19): Expert Planning's and
    /// Engineering Enigma's cooldown uses, Find Weakness showing PoB's
    /// "Is the enemy Critically Weak", Cospri's infinite Withered.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_reads_cooldown_weakness_and_withered_lines() {
        use pricer_core::pob::CustomModGroup;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let lines = "Non-Instant Skills with Cooldowns have +1 Cooldown Use\n\
                     Skills which Throw Traps have +1 Cooldown Use\n\
                     Parrying applies 10 Stacks of Critical Weakness\n\
                     Withered you inflict has infinite Duration";
        let start = |off: &[&str], text: &str, gems: &[&str]| {
            set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            let base = calc.load(&build).unwrap().clone();
            let main = base.skill_named(base.skill.as_deref().unwrap()).unwrap();
            calc.edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "Lines".into(),
                        enabled: true,
                        text: format!("100% chance to Poison on Hit\n{text}"),
                    }],
                },
                None,
            )
            .unwrap();
            for gem in gems {
                // Supports go in the main skill's group; others alone.
                let group = if gem.contains("Weakness") {
                    main.group
                } else {
                    0
                };
                calc.edit(
                    &Change::AddGem {
                        group,
                        name: (*gem).into(),
                        replace: None,
                    },
                    None,
                )
                .unwrap();
            }
            (calc.config(None).unwrap(), calc, cache)
        };
        let vars = |info: &ConfigInfo| -> Vec<String> {
            info.sections
                .iter()
                .flat_map(|s| s.options.iter().map(|o| o.var.clone()))
                .collect()
        };
        // Every line read.
        let (info, _, _) = start(&[], lines, &[]);
        let unread: Vec<&str> = info.custom_mods[0].unread().collect();
        assert!(unread.is_empty(), "{unread:?}");
        // Find Weakness: PoB's Critical Weakness option shows (it didn't).
        let (info, _, _) = start(&[], "", &["Find Weakness"]);
        assert!(
            vars(&info)
                .iter()
                .any(|v| v == "conditionEnemyCriticalWeakness"),
            "patched: the option shows"
        );
        let (info, _, _) = start(&["critical_weakness"], "", &["Find Weakness"]);
        assert!(
            !vars(&info)
                .iter()
                .any(|v| v == "conditionEnemyCriticalWeakness"),
            "PoB as it is: no option"
        );
        // Cospri's: Withering Presence's stacks at the cap of 10, so the
        // poison (damage over time) build does more than with the aura's
        // own few stacks.
        let dot = |text: &str| {
            let (info, _, _keep) = start(&[], text, &["Withering Presence"]);
            info.build.dps.unwrap()
        };
        let plain = dot("");
        let infinite = dot("Withered you inflict has infinite Duration");
        set_patches_off(&[]);
        println!("Withering Presence: {plain} -> infinite {infinite}");
        assert!(infinite > plain * 1.02, "{plain} -> {infinite}");
    }

    /// Pure Brutality's "30% more Physical Damage" counts (the
    /// pure_brutality patch). Ches's friend, an all-physical Cyclone with
    /// extra damage gained as Physical on the weapon, was told Pure
    /// Brutality adds +0.0% and Brutality II is worth +25% in its place
    /// (2026-12-24): PoB 0.27.0 lost the gem's reading of its one damage
    /// stat. This sets up the same thing (no elemental damage, 20% gained
    /// as extra Physical, Pure Brutality in the group) and asks the same
    /// list. 1.2 x 1.3 = 1.56 beats Brutality II's 1.2 + 0.3 = 1.5.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_counts_pure_brutality() {
        use pricer_core::pob::CustomModGroup;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        // DPS with Pure Brutality in; without it; with Brutality II in its
        // place.
        let numbers = |off: &[&str]| {
            set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            calc.load(&build).unwrap();
            calc.edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "All physical".into(),
                        enabled: true,
                        text: "Deal no Elemental Damage\n\
                               Gain 20% of Damage as Extra Physical Damage"
                            .into(),
                    }],
                },
                None,
            )
            .unwrap();
            let config = calc.config(None).unwrap();
            let unread: Vec<&str> = config.custom_mods[0].unread().collect();
            assert!(unread.is_empty(), "{unread:?}");
            let group = calc.gems(None, None).unwrap().group.unwrap();
            calc.edit(
                &Change::AddGem {
                    group,
                    name: "Pure Brutality".into(),
                    replace: None,
                },
                None,
            )
            .unwrap();
            let gems = calc.gems(None, None).unwrap();
            let worn = gems
                .supports
                .iter()
                .find(|s| s.name == "Pure Brutality")
                .unwrap();
            let two = gems
                .candidates
                .iter()
                .find(|c| c.name == "Brutality II")
                .unwrap();
            // One of the family per skill: only ever in Pure's place.
            assert_eq!(two.tries.len(), 1);
            assert_eq!(two.tries[0].target, worn.index);
            (
                gems.build.dps.unwrap(),
                worn.without.as_ref().unwrap().dps_after.unwrap(),
                two.tries[0].outcome.dps_after.unwrap(),
            )
        };
        let (pure, none, two) = numbers(&[]);
        // PoB's own reading, whatever it is: shows when the patch has
        // nothing left to do.
        let (bare, _, _) = numbers(&["pure_brutality"]);
        set_patches_off(&[]);
        println!("Pure {pure} (unpatched {bare}), none {none}, Brutality II {two}");
        // At least 30%: a bigger hit also loses less to armour.
        assert!(pure >= none * 1.299, "{none} -> {pure}");
        assert!(pure > two, "Pure {pure} should beat Brutality II {two}");
        // Never counted twice, whichever of PoB and the patch reads it. A
        // hit works out to between its gain (1.3) and, where armour stops
        // nearly all of it, that gain squared; twice over it starts at 1.69.
        assert!(pure < none * 1.69, "{none} -> {pure}");
    }

    /// Lucky damage feeds the poison (the lucky_ailments patch; Ches asked
    /// 2026-12-19 while comparing dagger bases, the Engraved Knife's
    /// "Damage of Ambushing Hits with this weapon is Lucky" against his
    /// Mail Breaker). PoB-PoE2 0.26 makes the hit's average Lucky but
    /// works ailments out from the unchanged min and max, so a Lucky hit's
    /// poison was no stronger. In the game the poison's magnitude comes
    /// from the hit's damage, Lucky roll included.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_makes_lucky_hits_poison_harder() {
        use pricer_core::pob::CustomModGroup;
        use pricer_core::rotation::{Settings, StepAsk};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        // Viper Strike's hit (PoB's average hit) and its poison (one
        // application's DPS, as the rotation counts one poison), with a dagger base, the
        // lines, and the hit Ambushing or not.
        let run = |off: &[&str], base: &str, text: &str, ambushing: bool| {
            set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            calc.load(&build).unwrap();
            calc.edit(
                &Change::Equip {
                    slot: "Weapon 1".into(),
                    item: format!("Rarity: NORMAL\n{base}\n--------\nItem Level: 80\n"),
                },
                None,
            )
            .unwrap();
            calc.edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "Lucky".into(),
                        enabled: true,
                        text: format!("100% chance to Poison on Hit\n{text}"),
                    }],
                },
                None,
            )
            .unwrap();
            calc.edit(
                &Change::AddGem {
                    group: 0,
                    name: "Viper Strike".into(),
                    replace: None,
                },
                None,
            )
            .unwrap();
            // (The option is the ambush patch's: gone with it off.)
            if ambushing && !off.contains(&"ambush") {
                calc.edit(
                    &Change::Config {
                        var: "conditionAmbushing".into(),
                        value: Some(json!(true)),
                    },
                    None,
                )
                .unwrap();
            }
            let info = calc.config(None).unwrap();
            let unread: Vec<&str> = info.custom_mods[0].unread().collect();
            assert!(unread.is_empty(), "{unread:?}");
            let b = info.build;
            let at = b.skill_named("Viper Strike").unwrap();
            let answer = calc
                .rotation(
                    &[StepAsk {
                        group: at.group,
                        active: at.active,
                        part: None,
                        variants: vec![Settings::new()],
                    }],
                    None,
                    None,
                )
                .unwrap();
            let n = answer.steps[0].variants[0].clone();
            let poison = n
                .ailments
                .iter()
                .find(|a| a.kind == "Poison")
                .and_then(|a| a.single_dps)
                .expect("Viper Strike poisons");
            let bleed = n
                .ailments
                .iter()
                .find(|a| a.kind == "Bleed")
                .map(|a| a.each_dps);
            (n.hit.expect("Viper Strike hits"), poison, bleed)
        };
        // Every hit Lucky: the hit and its poison both go up, by the same
        // share for a dagger that deals only physical damage (Glass Shank
        // 4-7: (4/3 + 14/3) / 5.5 = 1.09 on the weapon's own damage).
        let (hit, poison, _) = run(&[], "Glass Shank", "", false);
        let (lucky_hit, lucky_poison, _) = run(
            &[],
            "Glass Shank",
            "100% chance for Damage with Hits to be Lucky",
            false,
        );
        println!("hit {hit} -> {lucky_hit}, poison {poison} -> {lucky_poison}");
        assert!(lucky_hit > hit * 1.02, "{hit} -> {lucky_hit}");
        assert!(
            lucky_poison > poison * 1.02,
            "Lucky hits poison harder: {poison} -> {lucky_poison}"
        );
        // PoB as it is: the hit Lucky, the poison not.
        let (off_hit, off_poison, _) = run(
            &["lucky_ailments"],
            "Glass Shank",
            "100% chance for Damage with Hits to be Lucky",
            false,
        );
        assert!((off_hit - lucky_hit).abs() < 1e-6 * lucky_hit.max(1.0));
        assert!(
            (off_poison - poison).abs() < 1e-6 * poison.max(1.0),
            "PoB's own: {poison} vs {off_poison}"
        );
        // The Engraved Knife's implicit (the ambush patch reads it): its
        // Ambushing poison goes up with this patch, and only when Ambushing.
        // (Pasted item text carries its implicit only with "Implicits:".)
        let knife_base =
            "Engraved Knife\nImplicits: 1\nDamage of Ambushing Hits with this weapon is Lucky";
        let (_, knife, _) = run(&["lucky_ailments"], knife_base, "", true);
        let (_, knife_lucky, _) = run(&[], knife_base, "", true);
        let (_, knife_plain, _) = run(&[], knife_base, "", false);
        let (_, knife_plain_off, _) = run(&["lucky_ailments"], knife_base, "", false);
        set_patches_off(&[]);
        println!("Engraved Knife ambushing poison {knife} -> {knife_lucky}");
        assert!(knife_lucky > knife * 1.05, "{knife} -> {knife_lucky}");
        assert!((knife_plain - knife_plain_off).abs() < 1e-6 * knife_plain.max(1.0));
        // The Obsidian Dagger's implicit: Ambushing Hits Bleed (the ambush
        // patch reads it), only while Ambushing.
        let obsidian =
            "Obsidian Dagger\nImplicits: 1\nAmbushing Hits with this weapon inflict Bleeding";
        let (_, _, bleed) = run(&[], obsidian, "", true);
        let (_, _, no_ambush) = run(&[], obsidian, "", false);
        let (_, _, unread) = run(&["ambush"], obsidian, "", true);
        set_patches_off(&[]);
        println!("Obsidian Dagger ambushing bleed {bleed:?}");
        assert!(bleed.is_some_and(|b| b > 0.0), "{bleed:?}");
        assert_eq!(no_ambush, None);
        assert_eq!(unread, None);
    }

    /// The Assassin's nodes PoB doesn't read (PoB gap scan, 2026-12-19):
    /// Elusive Shade's "Deflect all Hits while in Stealth" (deflect chance
    /// 100 once "Are you in Stealth?" is ticked) and Soul Collector's
    /// Killstreak (its milestones: 25 more Evasion and ES, 150 Damage,
    /// 250 Skill Speed; the option empty counts 250).
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_reads_the_assassins_deflect_and_killstreak() {
        use pricer_core::pob::CustomModGroup;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let lines = "Deflect all Hits while in Stealth\n\
                     Gain 1 Killstreak per Power of slain enemies";
        let keys: Vec<String> = ["DeflectChance", "Evasion", "Speed", "TotalDPS"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        // The stats with the lines (or none) and these settings.
        let run = |off: &[&str], text: &str, config: &[(&str, Value)]| {
            set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            calc.load(&build).unwrap();
            calc.edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "Lines".into(),
                        enabled: true,
                        // Some Evasion, so "more Evasion" shows.
                        text: format!("+500 to Evasion Rating\n{text}"),
                    }],
                },
                None,
            )
            .unwrap();
            for (var, value) in config {
                calc.edit(
                    &Change::Config {
                        var: (*var).into(),
                        value: Some(value.clone()),
                    },
                    None,
                )
                .unwrap();
            }
            let info = calc.config(None).unwrap();
            let (_, values) = calc.output(&keys, false, None).unwrap();
            let num = |k: &str| values.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            (
                info.custom_mods[0].unread().count(),
                num("DeflectChance"),
                num("Evasion"),
                num("Speed"),
                num("TotalDPS"),
            )
        };
        let (unread, plain_deflect, plain_evasion, plain_speed, plain_dps) = run(&[], "", &[]);
        assert_eq!(unread, 0);
        // Both lines read; out of Stealth the deflect chance is PoB's own.
        let (unread, deflect, evasion, speed, dps) = run(&[], lines, &[]);
        assert_eq!(unread, 0);
        assert!(
            (deflect - plain_deflect).abs() < 1e-6,
            "{plain_deflect} -> {deflect}"
        );
        // Killstreak empty: 250 counted, so 15% more Evasion and 8% speed.
        assert!(
            (evasion / plain_evasion - 1.15).abs() < 0.01,
            "{plain_evasion} -> {evasion}"
        );
        assert!(
            (speed / plain_speed - 1.08).abs() < 0.01,
            "{plain_speed} -> {speed}"
        );
        // And 30% increased Damage from 150 (patch 1.0.1): more DPS than
        // the 8% speed alone gives.
        assert!(dps > plain_dps * 1.10, "{plain_dps} -> {dps}");
        // In Stealth: every hit deflected.
        let (_, deflect, _, _, _) = run(&[], lines, &[("conditionInStealth", json!(true))]);
        assert_eq!(deflect, 100.0);
        // A streak of 30: only the first milestone.
        let (_, _, evasion, speed, dps) = run(&[], lines, &[("multiplierKillstreak", json!(30))]);
        assert!((evasion / plain_evasion - 1.15).abs() < 0.01);
        assert!(
            (speed - plain_speed).abs() < 1e-6,
            "{plain_speed} -> {speed}"
        );
        assert!((dps - plain_dps).abs() < 1e-6, "{plain_dps} -> {dps}");
        // A streak of 0: nothing.
        let (_, _, evasion, _, _) = run(&[], lines, &[("multiplierKillstreak", json!(0))]);
        assert!((evasion - plain_evasion).abs() < 1e-6);
        // The patches off: the lines unread, as PoB has them.
        let (unread, _, _, _, _) = run(&["elusive_shade", "killstreak"], lines, &[]);
        set_patches_off(&[]);
        assert_eq!(unread, 2);
    }

    /// The Poison Shadow uniques the unique review found PoB blind to
    /// (2026-12-20, Ches said go ahead): Atsak's Sight's "Ambushing Hits
    /// inflict Poison" (the ambush patch), Fidelio's Lucky Deflect after
    /// Stealth breaks (lucky_deflect: PoB's own DeflectIsLucky, under
    /// "Has Stealth broken Recently?" or "Is the hit Ambushing?"),
    /// Sorrowshroud's infinite Shades (shade: the option left empty counts
    /// the Shade Limit, 3 plus "+N to Shade Limit"), and Killjoy's and Grip
    /// of Kulemak's doubled Killstreak (killstreak: empty counts 500 with
    /// one, 1000 with both, so Culling Strike against a Unique).
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_reads_the_poison_shadow_uniques() {
        use pricer_core::pob::CustomModGroup;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let keys: Vec<String> = ["DeflectChance", "Evasion", "CullPercent"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        // The unread lines and these stats, with the lines and settings.
        let run = |off: &[&str], text: &str, config: &[(&str, Value)]| {
            set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            calc.load(&build).unwrap();
            calc.edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "Lines".into(),
                        enabled: true,
                        // Some Deflection Rating, so a deflect chance shows;
                        // an Ambushing line, so the ambush option shows.
                        text: format!(
                            "+800 to Deflection Rating\n\
                             1% increased Damage with Ambushing Skills\n{text}"
                        ),
                    }],
                },
                None,
            )
            .unwrap();
            for (var, value) in config {
                calc.edit(
                    &Change::Config {
                        var: (*var).into(),
                        value: Some(value.clone()),
                    },
                    None,
                )
                .unwrap();
            }
            let info = calc.config(None).unwrap();
            let unread: Vec<String> = info.custom_mods[0].unread().map(String::from).collect();
            let (_, values) = calc.output(&keys, false, None).unwrap();
            let num = |k: &str| values.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            (
                unread,
                num("DeflectChance"),
                num("Evasion"),
                num("CullPercent"),
            )
        };

        // Fidelio: Lucky only once Stealth has broken (or the hit ambushes).
        let fidelio = "Chance to Deflect Hits is Lucky if Stealth has broken Recently";
        let (unread, plain, _, _) = run(&[], fidelio, &[]);
        assert!(unread.is_empty(), "{unread:?}");
        assert!(plain > 0.0 && plain < 100.0, "{plain}");
        let lucky = 100.0 * (1.0 - (1.0 - plain / 100.0).powi(2));
        for var in ["conditionStealthBrokenRecently", "conditionAmbushing"] {
            let (_, deflect, _, _) = run(&[], fidelio, &[(var, json!(true))]);
            assert!(
                (deflect - lucky).abs() < 1e-6,
                "{var}: {plain} -> {deflect}, not {lucky}"
            );
        }
        let (unread, deflect, _, _) = run(
            &["lucky_deflect"],
            fidelio,
            &[("conditionStealthBrokenRecently", json!(true))],
        );
        assert_eq!(unread, [fidelio]);
        assert!((deflect - plain).abs() < 1e-6);

        // Atsak's Sight: read (by the ambush patch); unread without it.
        let atsak = "Ambushing Hits inflict Poison";
        let (unread, _, _, _) = run(&[], atsak, &[]);
        assert!(unread.is_empty(), "{unread:?}");
        let (unread, _, _, _) = run(&["ambush"], atsak, &[]);
        assert!(unread.contains(&atsak.to_string()), "{unread:?}");

        // Sorrowshroud: +10 Evasion per Shade shows how many are counted.
        let per_shade = "+10 to Evasion Rating per Shade you have";
        let (unread, _, none, _) = run(&[], per_shade, &[]);
        assert!(unread.is_empty(), "{unread:?}");
        let evasion = |text: &str, config: &[(&str, Value)]| {
            let (unread, _, e, _) = run(&[], &format!("{per_shade}\n{text}"), config);
            assert!(unread.is_empty(), "{unread:?}");
            e
        };
        let shades = |e: f64| e - none;
        // (Evasion has increases on the fixture: compare ratios to one Shade.)
        let one = shades(evasion("", &[("multiplierShade", json!(1))]));
        assert!(one > 0.0);
        let infinite = shades(evasion("Shade duration is infinite", &[]));
        assert!((infinite / one - 3.0).abs() < 1e-6, "{infinite} vs {one}");
        let raised = shades(evasion(
            "Shade duration is infinite\n+1 to Shade Limit",
            &[],
        ));
        assert!((raised / one - 4.0).abs() < 1e-6, "{raised} vs {one}");
        // A count typed in wins.
        let typed = shades(evasion(
            "Shade duration is infinite",
            &[("multiplierShade", json!(1))],
        ));
        assert!((typed / one - 1.0).abs() < 1e-6, "{typed} vs {one}");

        // Killjoy and Grip of Kulemak: both double the streak to 1000,
        // Culling Strike against a Unique (a boss). One alone: 500, no cull.
        let soul = "Gain 1 Killstreak per Power of slain enemies";
        let killjoy = "On-Kill Effects happen twice";
        let grip = "Targets affected by Abyssal Wasting in your Presence have double Power";
        let boss = [("enemyIsBoss", json!("Boss"))];
        let (unread, _, _, cull) = run(&[], &format!("{soul}\n{killjoy}"), &boss);
        assert!(unread.is_empty(), "{unread:?}");
        assert_eq!(cull, 0.0);
        let (unread, _, _, cull) = run(&[], &format!("{soul}\n{killjoy}\n{grip}"), &boss);
        assert!(unread.is_empty(), "{unread:?}");
        assert!(cull > 0.0, "{cull}");
        // A streak typed in wins over the doublings.
        let (_, _, _, cull) = run(
            &[],
            &format!("{soul}\n{killjoy}\n{grip}"),
            &[boss[0].clone(), ("multiplierKillstreak", json!(300))],
        );
        assert_eq!(cull, 0.0);
        set_patches_off(&[]);
    }

    /// Viper's Pledge's (and the Bloodletting Dagger's) implicit: an
    /// Ambushing hit stores Corrupted Blood worth X% of its damage, paid
    /// out by the hits after it (corrupted_blood: X% more hit damage while
    /// Ambushing, worked out after the ailments, so the poison is the same).
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_reads_ambush_corrupted_blood_and_poison() {
        use pricer_core::pob::CustomModGroup;
        use pricer_core::rotation::{Settings, StepAsk};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        // Viper Strike's hit and its poison (None if it doesn't poison),
        // with the dagger, the lines, and the hit Ambushing or not.
        let run = |off: &[&str], dagger: &str, text: &str, ambushing: bool| {
            set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            calc.load(&build).unwrap();
            calc.edit(
                &Change::Equip {
                    slot: "Weapon 1".into(),
                    item: format!("Rarity: NORMAL\n{dagger}\n--------\nItem Level: 80\n"),
                },
                None,
            )
            .unwrap();
            calc.edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "Lines".into(),
                        enabled: true,
                        text: format!("1% increased Damage with Ambushing Skills\n{text}"),
                    }],
                },
                None,
            )
            .unwrap();
            calc.edit(
                &Change::AddGem {
                    group: 0,
                    name: "Viper Strike".into(),
                    replace: None,
                },
                None,
            )
            .unwrap();
            if ambushing && !off.contains(&"ambush") {
                calc.edit(
                    &Change::Config {
                        var: "conditionAmbushing".into(),
                        value: Some(json!(true)),
                    },
                    None,
                )
                .unwrap();
            }
            let info = calc.config(None).unwrap();
            let b = info.build;
            let at = b.skill_named("Viper Strike").unwrap();
            let answer = calc
                .rotation(
                    &[StepAsk {
                        group: at.group,
                        active: at.active,
                        part: None,
                        variants: vec![Settings::new()],
                    }],
                    None,
                    None,
                )
                .unwrap();
            let n = answer.steps[0].variants[0].clone();
            let poison = n
                .ailments
                .iter()
                .find(|a| a.kind == "Poison")
                .and_then(|a| a.single_dps);
            (n.hit.expect("Viper Strike hits"), poison)
        };
        // PoB's data splits the implicit in two; a copied item has it whole.
        let split = "Bloodletting Dagger\nImplicits: 2\n\
                     Ambushing Hits with this Weapon inflict Corrupted Blood on\n\
                     Hit equal to 30% of Damage dealt";
        let whole = "Bloodletting Dagger\nImplicits: 1\n\
                     Ambushing Hits with this Weapon inflict Corrupted Blood on Hit \
                     equal to 30% of Damage dealt";
        for dagger in [split, whole] {
            let (hit, poison) = run(&[], dagger, "", false);
            let (cb_hit, cb_poison) = run(&[], dagger, "", true);
            let (off_hit, off_poison) = run(&["corrupted_blood"], dagger, "", true);
            println!("Corrupted Blood: {hit} / {off_hit} -> {cb_hit}");
            // The ambush's own 1% (and the hit's Ambushing lines) aside, the
            // patch adds 30% of the Ambushing hit.
            assert!(off_hit > hit, "{hit} -> {off_hit}");
            assert!(
                (cb_hit / off_hit - 1.3).abs() < 1e-6,
                "{off_hit} -> {cb_hit}"
            );
            // The poison isn't fed by it.
            let (p, q) = (cb_poison.unwrap(), off_poison.unwrap());
            assert!((p - q).abs() < 1e-6 * q.max(1.0), "{q} -> {p}");
            assert!(poison.is_some());
        }

        set_patches_off(&[]);
    }

    /// Jagged Edge and Ghost Dance (PoB gap scan, 2026-12-19: PoB maps
    /// none of their stats). Jagged Edge's shards add damage to a dagger's
    /// Viper Strike only once the build can Impale (the shards come from
    /// extracting Impales), or as many as the option says; Ghost Dance
    /// regenerates Energy Shield from Evasion once you've been Hit
    /// Recently.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_counts_jagged_edge_and_ghost_dance() {
        use pricer_core::pob::{CustomModGroup, SkillAt};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let dagger = "Rarity: NORMAL\nGlass Shank\n--------\nItem Level: 80\n";
        let keys: Vec<String> = ["TotalDPS", "EnergyShieldRegenRecovery"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        // Viper Strike's average hit and the ES regeneration, with these
        // lines, the Spirit gem (or none) and these settings.
        let run = |off: &[&str], text: &str, gem: Option<&str>, config: &[(&str, Value)]| {
            set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            calc.load(&build).unwrap();
            calc.edit(
                &Change::Equip {
                    slot: "Weapon 1".into(),
                    item: dagger.into(),
                },
                None,
            )
            .unwrap();
            calc.edit(
                &Change::CustomMods {
                    groups: vec![CustomModGroup {
                        title: "Lines".into(),
                        enabled: true,
                        text: format!("+2000 to Evasion Rating\n{text}"),
                    }],
                },
                None,
            )
            .unwrap();
            let mut e = calc
                .edit(
                    &Change::AddGem {
                        group: 0,
                        name: "Viper Strike".into(),
                        replace: None,
                    },
                    None,
                )
                .unwrap();
            if let Some(gem) = gem {
                e = calc
                    .edit(
                        &Change::AddGem {
                            group: 0,
                            name: gem.into(),
                            replace: None,
                        },
                        None,
                    )
                    .unwrap();
            }
            for (var, value) in config {
                calc.edit(
                    &Change::Config {
                        var: (*var).into(),
                        value: Some(value.clone()),
                    },
                    None,
                )
                .unwrap();
            }
            let at = e.build.skill_named("Viper Strike").expect("Viper Strike");
            let main = SkillAt {
                group: at.group,
                active: at.active,
            };
            let (_, values) = calc.output(&keys, false, Some(main)).unwrap();
            let num = |k: &str| values.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            (num("TotalDPS"), num("EnergyShieldRegenRecovery"))
        };
        let impale = "25% chance to Impale Enemies on Hit";
        let (plain, _) = run(&[], impale, None, &[]);
        let (no_impale, _) = run(&[], "", None, &[]);
        let (jagged_no_impale, _) = run(&[], "", Some("Jagged Edge"), &[]);
        let (jagged, _) = run(&[], impale, Some("Jagged Edge"), &[]);
        let (jagged_none, _) = run(
            &[],
            impale,
            Some("Jagged Edge"),
            &[("jaggedEdgeShards", json!(0))],
        );
        let (jagged_off, _) = run(&["jagged_edge"], impale, Some("Jagged Edge"), &[]);
        let (_, regen_plain) = run(&[], "", Some("Ghost Dance"), &[]);
        let (_, regen_hit) = run(
            &[],
            "",
            Some("Ghost Dance"),
            &[("conditionBeenHitRecently", json!(true))],
        );
        let (_, regen_off) = run(
            &["ghost_dance"],
            "",
            Some("Ghost Dance"),
            &[("conditionBeenHitRecently", json!(true))],
        );
        set_patches_off(&[]);
        println!(
            "Jagged Edge: {plain} -> {jagged} (no impale {no_impale} -> {jagged_no_impale}); \
             Ghost Dance regen {regen_plain} -> {regen_hit} (off {regen_off})"
        );
        assert!(jagged > plain * 1.05, "{plain} -> {jagged}");
        assert!((jagged_no_impale - no_impale).abs() < 1e-6);
        assert!((jagged_none - plain).abs() < 1e-6);
        assert!((jagged_off - plain).abs() < 1e-6);
        // 2% of 2000+ Evasion a second, at least.
        assert!(
            regen_hit >= regen_plain + 40.0,
            "{regen_plain} -> {regen_hit}"
        );
        assert!((regen_off - regen_plain).abs() < 1e-6);
    }

    /// The skill rotation audit (2026-12-18): PoB's poison DPS for a skill
    /// used over and over is the strongest of the poisons overlapping (past
    /// the limit, PoB shifts each one's roll towards the top), but a poison
    /// that always counts (Necrotic) is one application at the average
    /// roll. The rotation's numbers carry that one application
    /// (`single_dps`): it must be what PoB itself gives each poison once
    /// they are all Necrotic. And the necrotic patch's re-inflicted poisons
    /// add that much each, not the top-shifted number (they added ~1.5x).
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_gives_one_poisons_own_damage() {
        use pricer_core::pob::{Change, CustomModGroup};
        use pricer_core::rotation::{Settings, StepAsk};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        // Poisons that last long enough to overlap past the limit of 1.
        let poison = "100% chance to Poison on Hit\n300% increased Poison Duration";
        let start = |extra: &str| {
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            calc.load(&build).unwrap();
            let e = calc
                .edit(
                    &Change::CustomMods {
                        groups: vec![CustomModGroup {
                            title: "Poison".into(),
                            enabled: true,
                            text: format!("{poison}{extra}"),
                        }],
                    },
                    None,
                )
                .unwrap();
            (calc, e.build, cache)
        };
        let (mut calc, plain, _keep) = start("");
        let at = plain.skill_named(plain.skill.as_deref().unwrap()).unwrap();
        let mut necrotic = Settings::new();
        necrotic.insert("necroticFromVipersBite".into(), true.into());
        let ask = StepAsk {
            group: at.group,
            active: at.active,
            part: None,
            variants: vec![Settings::new(), necrotic],
        };
        let answer = calc.rotation(&[ask], None, None).unwrap();
        let poison_of = |v: usize| {
            answer.steps[0].variants[v]
                .ailments
                .iter()
                .find(|a| a.kind == "Poison")
                .cloned()
                .unwrap()
        };
        let (regular, all_count) = (poison_of(0), poison_of(1));
        println!("regular {regular:?}\nNecrotic {all_count:?}");
        let stacks = regular.stacks.unwrap();
        let single = regular.single_dps.unwrap();
        assert!(stacks > 1.5, "the poisons overlap past the limit: {stacks}");
        assert!(
            regular.each_dps > single * 1.05,
            "PoB's top-shifted {} vs one application {single}",
            regular.each_dps
        );
        assert!(
            (all_count.each_dps - single).abs() <= 0.01 * single,
            "PoB's own Necrotic poison {} vs one application {single}",
            all_count.each_dps
        );
        // Re-inflicted as Necrotic (50%, 16 s): the poisons that expire each
        // second (one counted, the limit) x 0.5 x 16 s more, each one
        // application.
        let (_calc, again, _keep2) = start(
            "\nNon-Necrotic Poison you inflict has 50% chance to be re-inflicted as \
             Necrotic Poison after expiring, with an unscalable duration of 16 seconds",
        );
        let added = again.dps.unwrap() - plain.dps.unwrap();
        let expected = stacks.min(1.0) / regular.duration * 0.5 * 16.0 * single;
        assert!(
            (added - expected).abs() <= 0.02 * expected,
            "re-inflicted poisons added {added}, one application each is {expected}"
        );
        // The Assassin's "Cannot inflict non-Necrotic Poison on targets
        // already inflicted with non-Necrotic Poison": a second regular
        // poison never lands while one is on, so none is ever the strongest
        // of an overlap. PoB still shifted the one poison's roll towards
        // the top as if ten overlapped (Ches's Viper Strike: 2.2x).
        let (mut calc, one_rule, _keep3) = start(
            "\nCannot inflict non-Necrotic Poison on targets already inflicted with \
             non-Necrotic Poison",
        );
        let at = one_rule
            .skill_named(one_rule.skill.as_deref().unwrap())
            .unwrap();
        let answer = calc
            .rotation(
                &[StepAsk {
                    group: at.group,
                    active: at.active,
                    part: None,
                    variants: vec![Settings::new()],
                }],
                None,
                None,
            )
            .unwrap();
        let p = answer.steps[0].variants[0]
            .ailments
            .iter()
            .find(|a| a.kind == "Poison")
            .cloned()
            .unwrap();
        println!("one at a time {p:?}");
        assert!(
            (p.each_dps - single).abs() <= 0.01 * single,
            "one regular poison at a time: PoB's {} vs one application {single}",
            p.each_dps
        );
    }

    /// An item that can't be worn where asked is refused whole. Audit: it
    /// was added to the build's items first, so the refused edit still
    /// left a stray item behind (and no undo step for it).
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_adds_nothing_when_the_item_cant_be_worn_there() {
        use pricer_core::pob::{Change, NewItem};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        let before = calc.items(None).unwrap();
        let amulet = "Rarity: RARE\nDoom Charm\nCrimson Amulet\n--------\nItem Level: 80\n--------\n+50 to maximum Life\n";
        let refused = calc.edit(
            &Change::AddItem {
                item: NewItem::Text {
                    item: amulet.into(),
                },
                wear: true,
                slot: Some("Helmet".into()),
                active: false,
            },
            None,
        );
        assert!(refused.is_err(), "{refused:?}");
        let after = calc.items(None).unwrap();
        assert_eq!(after.items.len(), before.items.len(), "no stray item");
        assert_eq!(after.edits, before.edits, "no edit made");
    }

    /// (Ches, 2026-12-20: "an option to have the increases and the power
    /// highlighting from the rotation") Next passives ranked by the skill
    /// rotation: the base is the rotation's DPS as `work_rotation` gives
    /// it, and each notable within reach has its rotation DPS (small ones
    /// only when asked); without the rotation, none.
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_ranks_passives_by_the_skill_rotation() {
        use pricer_core::passives::{RankBy, ranked};
        use pricer_core::rotation::{Rotation, Step};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let b = calc.load(&build).unwrap().clone();
        let rotation = Rotation {
            steps: vec![
                Step::new("High Velocity Rounds"),
                Step::new("Fragmentation Rounds"),
            ],
            ..Rotation::default()
        };
        let base = calc
            .work_rotation(&b, &rotation, None)
            .unwrap()
            .result
            .unwrap()
            .dps;
        let plain = calc.passives(3, None).unwrap();
        assert!(!plain.has_rotation());
        // Six points: the fixture's nearest notables.
        let info = calc
            .passives_with(6, None, Some((&rotation, SmallRotation::No)))
            .unwrap();
        assert!(info.nodes.iter().any(|n| n.kind == "Notable"));
        assert_eq!(info.rotation_problem, None);
        let got = info.rotation_base.unwrap();
        assert!((got - base).abs() <= 1e-6 * base, "{got} vs {base}");
        assert!(
            info.nodes
                .iter()
                .filter(|n| n.kind != "Normal")
                .all(|n| n.rotation_after.is_some())
        );
        assert!(
            info.nodes
                .iter()
                .filter(|n| n.kind == "Normal")
                .all(|n| n.rotation_after.is_none())
        );
        let list = ranked(&info, &RankBy::Rotation, false);
        assert!(!list.is_empty(), "no notable adds to the rotation");
        println!(
            "rotation {base:.1}; best {} {:+.2}% a point",
            list[0].name,
            info.rank(list[0], &RankBy::Rotation)
        );
        // Small passives too when asked.
        let small = calc
            .passives_with(1, None, Some((&rotation, SmallRotation::WithWay)))
            .unwrap();
        assert!(small.rotation_small);
        assert!(small.nodes.iter().all(|n| n.rotation_after.is_some()));
        // For the tree's glow: what every passive adds itself, without the
        // slower way to the small ones. A passive's own numbers are those
        // of the passive alone, so runs of small ones with the same words
        // (kept by them in the helper) come out the same.
        // Eight points: within six, every notable the fixture reaches that
        // is worth its way also adds something itself.
        let glow = calc
            .passives_with(8, None, Some((&rotation, SmallRotation::Own)))
            .unwrap();
        assert!(glow.rotation_small_own && !glow.rotation_small);
        let mut by_words = std::collections::HashMap::new();
        for n in &glow.nodes {
            let own = match n.points {
                1 => n.rotation_after,
                _ => n.own.as_ref().and_then(|o| o.rotation_after),
            };
            let own = own.unwrap_or_else(|| panic!("{} has no rotation of its own", n.name));
            let first = *by_words.entry((&n.kind, &n.stats)).or_insert(own);
            assert!((first - own).abs() <= 1e-6 * base, "{}", n.name);
            assert!(n.points == 1 || n.kind != "Normal" || n.rotation_after.is_none());
        }
        // Some far notable or keystone is only as good as its way: neither
        // lit nor listed.
        let lit = glow.own_gains(&RankBy::Rotation);
        assert!(!lit.is_empty());
        let listed = ranked(&glow, &RankBy::Rotation, false);
        let useless: Vec<_> = glow
            .nodes
            .iter()
            .filter(|n| n.kind != "Normal" && glow.rank(n, &RankBy::Rotation) > 0.0)
            .filter(|n| !lit.contains_key(&(n.id.unwrap() as u32)))
            .collect();
        assert!(!useless.is_empty(), "the fixture has no such passive");
        assert!(useless.iter().all(|n| listed.iter().all(|l| l.id != n.id)));
        println!("lit {}, left out {}", lit.len(), useless.len());
        // The helper is still in step after the passives' asks: another
        // ask answers.
        assert!(calc.passives(1, None).is_ok());
    }

    /// (Ches, 2026-12-22: "the hover tooltips should show me THAT DPS not
    /// some other DPS") A passive's tooltip tells the rotation the tree is
    /// ranked by, in the same numbers as the list; taking an allocated one
    /// back is the reverse of taking it; and PoB's guess of "crit
    /// recently" for the list doesn't leak into the rotation.
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_tells_a_passives_change_to_the_rotation() {
        use pricer_core::rotation::{Rotation, Step};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        calc.load(&build).unwrap();
        let rotation = Rotation {
            name: "Clear".into(),
            steps: vec![
                Step::new("High Velocity Rounds"),
                Step::new("Fragmentation Rounds"),
            ],
            ..Rotation::default()
        };
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-6 * b.abs();
        let info = calc
            .passives_with(6, None, Some((&rotation, SmallRotation::No)))
            .unwrap();
        let base = info.rotation_base.unwrap();
        let far = info
            .nodes
            .iter()
            .find(|n| n.points > 1 && info.rotation_pct(n).is_some_and(|p| p > 0.5))
            .expect("a passive that helps the rotation");
        let id = far.id.unwrap() as u32;
        let change = calc.node_rotation(id, None, &rotation).unwrap();
        assert_eq!(change.problem, None);
        assert_eq!(change.name, "Clear");
        assert!(!change.taking_back && change.points == far.points);
        assert!(near(change.base, base), "{} vs {base}", change.base);
        let own = far.own.as_ref().unwrap().rotation_after.unwrap();
        assert!(near(change.after.unwrap(), own));
        assert!(near(change.with_way.unwrap(), far.rotation_after.unwrap()));
        // A tooltip is quick once the rotation is settled.
        let started = std::time::Instant::now();
        calc.node_rotation(id, None, &rotation).unwrap();
        println!("a tooltip's rotation: {:?}", started.elapsed());
        // The plan changes the build: settled anew, not the old numbers.
        calc.edit(
            &Change::Alloc {
                node: id,
                attribute: None,
                weapon_set: None,
            },
            None,
        )
        .unwrap();
        let back = calc.node_rotation(id, None, &rotation).unwrap();
        assert!(back.taking_back);
        assert!(near(back.base, far.rotation_after.unwrap()));
        assert!(back.after.unwrap() <= back.base);
        // A step the build has no skill for: said, not a wrong number.
        let gone = Rotation {
            steps: vec![Step::new("Not A Skill")],
            ..Rotation::default()
        };
        let change = calc.node_rotation(id, None, &gone).unwrap();
        assert!(change.problem.is_some() && change.after.is_none());
        // On a build that crits often the list guesses "crit recently" for
        // PoB's own numbers; the rotation's base stays the rotation's.
        calc.edit(
            &Change::CustomMods {
                groups: vec![pricer_core::pob::CustomModGroup {
                    title: "Crits".into(),
                    enabled: true,
                    text: "+60% to Critical Hit Chance\n50% increased Damage if you've dealt a \
                           Critical Hit Recently"
                        .into(),
                }],
            },
            None,
        )
        .unwrap();
        let alone = calc.node_rotation(id, None, &rotation).unwrap().base;
        let info = calc
            .passives_with(1, None, Some((&rotation, SmallRotation::No)))
            .unwrap();
        assert!(info.crit_recently.as_ref().unwrap().assumed);
        let base = info.rotation_base.unwrap();
        assert!(near(base, alone), "{base} vs {alone}");
    }

    /// Ches asked (2026-12-22) whether Opening Blows are modelled: First
    /// Approach ("Opening Blows deal 60% increased Damage") scored 0. With
    /// enemies that die, PoB is asked for each step's hit as an Opening
    /// Blow too, and the line counts on those alone, in the rotation and
    /// in the quicker path the passives and the optimizer go by. A build
    /// with no such line gets the same numbers for both, unasked
    /// (driver.lua's `opening`).
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_counts_opening_blows_by_the_enemies_life() {
        use pricer_core::rotation::{OPENING_BLOW, Rotation, Step, StepAnswer};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let b = calc.load(&build).unwrap().clone();
        let dying = Rotation {
            steps: vec![Step::new("High Velocity Rounds")],
            pack: 3,
            kills: true,
            ..Rotation::default()
        };
        let forever = Rotation {
            kills: false,
            ..dying.clone()
        };
        // Each step's hits: (as an Opening Blow, the same settings not).
        let twins = |numbers: &[StepAnswer]| -> Vec<(f64, f64)> {
            let mut out = Vec::new();
            for a in numbers {
                for (s, n) in a.asked.iter().zip(&a.variants) {
                    if s.get(OPENING_BLOW) != Some(&true.into()) {
                        continue;
                    }
                    let mut plain = s.clone();
                    plain.insert(OPENING_BLOW.into(), false.into());
                    if let Some(k) = a.asked.iter().position(|o| *o == plain) {
                        out.push((n.hit.unwrap(), a.variants[k].hit.unwrap()));
                    }
                }
            }
            out
        };
        let pack_dps = |calc: &mut Calc, r: &Rotation| {
            let w = calc.work_rotation(&b, r, None).unwrap();
            (w.result.unwrap().pack_dps, twins(&w.numbers))
        };
        let (before, same) = pack_dps(&mut calc, &dying);
        assert!(!same.is_empty(), "no hit was asked for both ways");
        assert!(same.iter().all(|(o, p)| o == p && *o > 0.0), "{same:?}");
        let (boss_before, none) = pack_dps(&mut calc, &forever);
        assert!(none.is_empty(), "an enemy that never dies: {none:?}");
        calc.edit(
            &Change::CustomMods {
                groups: vec![pricer_core::pob::CustomModGroup {
                    title: "First Approach".into(),
                    enabled: true,
                    text: "Opening Blows deal 300% increased Damage".into(),
                }],
            },
            None,
        )
        .unwrap();
        let (after, apart) = pack_dps(&mut calc, &dying);
        assert!(apart.iter().any(|(o, p)| o > p), "{apart:?}");
        assert!(after > before, "{after} vs {before}");
        // Only the Opening Blows gained: the other hits are as they were.
        assert_eq!(apart[0].1, same[0].1);
        let (boss_after, _) = pack_dps(&mut calc, &forever);
        assert_eq!(boss_after, boss_before);
        // The passives' path works the same rotation out alike.
        let info = calc
            .passives_with(1, None, Some((&dying, SmallRotation::No)))
            .unwrap();
        assert_eq!(info.rotation_problem, None);
        let got = info.rotation_base.unwrap();
        assert!((got - after).abs() <= 1e-6 * after, "{got} vs {after}");
    }

    /// Escalating Toxins ("10% increased Poison Duration for each Poison
    /// you have inflicted Recently, up to a maximum of 100%") was worth
    /// nothing to a rotation: PoB's "# of Poisons applied Recently" stayed
    /// at none (2026-12-23). Now PoB is told the rotation's own count, in
    /// the rotation and in the quicker path the passives and the optimizer
    /// go by. A build without such a line gets the same numbers whatever
    /// the count (driver.lua's `heard`).
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_counts_poisons_inflicted_recently() {
        use std::collections::BTreeMap;

        use pricer_core::rotation::{POISONS_RECENTLY, Rotation, Step, StepAnswer};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let b = calc.load(&build).unwrap().clone();
        let rotation = Rotation {
            steps: vec![Step::new("High Velocity Rounds")],
            ..Rotation::default()
        };
        let edit = |calc: &mut Calc, text: &str| {
            calc.edit(
                &Change::CustomMods {
                    groups: vec![pricer_core::pob::CustomModGroup {
                        title: "Poison".into(),
                        enabled: true,
                        text: text.into(),
                    }],
                },
                None,
            )
            .unwrap();
        };
        // The step's poison duration under each count PoB was asked for.
        let durations = |numbers: &[StepAnswer]| -> BTreeMap<i64, f64> {
            let a = &numbers[0];
            a.asked
                .iter()
                .zip(&a.variants)
                .filter_map(|(s, n)| {
                    let p = n.ailments.iter().find(|a| a.kind == "Poison")?;
                    Some((s.get(POISONS_RECENTLY)?.as_i64()?, p.duration))
                })
                .collect()
        };
        let worked = |calc: &mut Calc| {
            let w = calc.work_rotation(&b, &rotation, None).unwrap();
            let r = w.result.unwrap();
            assert!(r.missing.is_empty(), "{:?}", r.missing);
            (r.dps, durations(&w.numbers))
        };
        // Three Poisons a use, all counting: enough in 4 seconds.
        let poisons = "300% chance to Poison on Hit\nPoison you inflict is Necrotic";
        edit(&mut calc, poisons);
        let (before, same) = worked(&mut calc);
        assert!(same.len() > 1, "only asked for {same:?}");
        assert!(same.values().all(|d| *d == same[&0]), "{same:?}");
        edit(
            &mut calc,
            &format!(
                "{poisons}\n10% increased Poison Duration for each Poison you have \
                 inflicted Recently, up to a maximum of 100%"
            ),
        );
        let (after, longer) = worked(&mut calc);
        for (count, d) in &longer {
            let want = longer[&0] * (1.0 + 0.1 * *count as f64);
            assert!((d - want).abs() <= 1e-6 * want, "{count}: {d} vs {want}");
        }
        assert!(after > before, "{after} vs {before}");
        // The passives' path works the same rotation out alike.
        let info = calc
            .passives_with(1, None, Some((&rotation, SmallRotation::No)))
            .unwrap();
        assert_eq!(info.rotation_problem, None);
        let got = info.rotation_base.unwrap();
        assert!((got - after).abs() <= 1e-6 * after, "{got} vs {after}");
    }

    /// Arakaali's Lust was worth nothing to a rotation: PoB's "# of Poisons
    /// on enemy" stayed at none (Ches, 2026-12-24, told to drop it). Now
    /// PoB is told the rotation's own count, and the gem suggestions work
    /// the support out over the rotation though PoB's own numbers show no
    /// gain from it.
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_counts_poisons_on_the_enemy() {
        use pricer_core::gems::{GemPlace, ROTATION_SHORTLIST};
        use pricer_core::rotation::{POISONS_ON_ENEMY, Rotation, Step};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let b = calc.load(&build).unwrap().clone();
        let rotation = Rotation {
            steps: vec![Step::new("High Velocity Rounds")],
            ..Rotation::default()
        };
        calc.edit(
            &Change::CustomMods {
                groups: vec![pricer_core::pob::CustomModGroup {
                    title: "Poison".into(),
                    enabled: true,
                    text: "300% chance to Poison on Hit\nTargets can be affected by +9 of your Poisons at the same time\n200% increased Poison Duration".into(),
                }],
            },
            None,
        )
        .unwrap();
        let main = b.skill_named("High Velocity Rounds");
        let mut info = calc.gems(main, None).unwrap();
        let lust = info
            .candidates
            .iter()
            .position(|c| c.name == "Arakaali's Lust")
            .expect("Arakaali's Lust supports any skill that hits");
        let place = GemPlace {
            group: info.group.unwrap(),
            target: info.new_socket.unwrap(),
            gem: "Arakaali's Lust".into(),
        };
        let mut hit_under = |with: Option<&GemPlace>| {
            let w = calc.work_rotation_with(&b, &rotation, main, with).unwrap();
            let a = &w.numbers[0];
            let hits: std::collections::BTreeMap<i64, f64> = a
                .asked
                .iter()
                .zip(&a.variants)
                .map(|(s, n)| (s[POISONS_ON_ENEMY].as_i64().unwrap(), n.hit.unwrap()))
                .collect();
            // What a use lands is its own, whatever is on the enemy: PoB
            // takes the same option for the Poisons the skill keeps up.
            let landed: Vec<f64> = a
                .variants
                .iter()
                .flat_map(|n| &n.ailments)
                .filter(|a| a.kind == "Poison")
                .map(|a| a.per_use)
                .collect();
            assert_eq!(landed.len(), a.variants.len());
            assert!(landed.iter().all(|p| *p == landed[0]), "{landed:?}");
            (w.result.unwrap().dps, hits)
        };
        let (before, plain) = hit_under(None);
        assert!(
            plain.len() > 1 && plain.values().all(|h| *h == plain[&0]),
            "{plain:?}"
        );
        let (after, more) = hit_under(Some(&place));
        println!("{before} -> {after}: {more:?}");
        for (count, hit) in &more {
            let want = more[&0] * (1.0 + 0.08 * (*count).min(5) as f64);
            // A little over: the enemy's armour takes less from a bigger hit.
            assert!(
                *hit >= 0.995 * want && *hit <= 1.08 * want,
                "{count}: {hit} vs {want}"
            );
        }
        assert!(after > 1.3 * before, "{after} vs {before}");
        // The passives' and the optimizer's quicker path counts them too.
        let passives = calc
            .passives_with(1, None, Some((&rotation, SmallRotation::No)))
            .unwrap();
        let got = passives.rotation_base.unwrap();
        assert!((got - before).abs() <= 1e-6 * before, "{got} vs {before}");
        assert!(
            info.rotation_shortlist(ROTATION_SHORTLIST)
                .iter()
                .any(|(c, _)| *c == lust)
        );
        calc.rotate_gems(&mut info, main, &b, &rotation);
        let best = info.candidates[lust]
            .tries
            .iter()
            .filter_map(|t| t.outcome.stats_after.get(pricer_core::gems::ROTATION_DPS))
            .fold(0.0, |a: f64, b| a.max(*b));
        assert!(best > 1.3 * before, "{best} vs {before}");
    }

    /// Gems whose whole worth is Impales or Plague, which PoB doesn't have
    /// and only the rotation plays out, are worked out over it whatever
    /// they promise: the Impale support, third best for a rotation (+26%),
    /// came 75th by PoB's numbers and was never tried (2026-12-24).
    /// Excision's extra Extraction reaches the rotation at all.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn gems_only_the_rotation_plays_out_are_always_worked_out() {
        use pricer_core::gems::GemPlace;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&find(&dir).unwrap(), cache.path()).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let b = calc.load(&build).unwrap().clone();
        let main = b.skill_named("High Velocity Rounds");
        let info = calc.gems(main, None).unwrap();
        // With no room for the promising ones, only these are left.
        let always: Vec<&str> = info
            .rotation_shortlist(0)
            .iter()
            .map(|(c, _)| info.candidates[*c].name.as_str())
            .collect();
        println!("always worked out: {always:?}");
        for gem in ["Impale", "Excision", "Arakaali's Lust"] {
            assert!(always.contains(&gem), "{gem}: {always:?}");
        }
        assert!(always.len() <= 15, "each takes PoB a second: {always:?}");
        let place = GemPlace {
            group: info.group.unwrap(),
            target: info.new_socket.unwrap(),
            gem: "Excision".into(),
        };
        let rotation = audit_rotation(&["High Velocity Rounds"]);
        let w = calc
            .work_rotation_with(&b, &rotation, main, Some(&place))
            .unwrap();
        assert_eq!(w.numbers[0].variants[0].extracts, Some(2.0));
    }

    /// Culmination II over a rotation of Viper Strike and Viper's Bite, on
    /// a copy of a real build: worth nothing until the rotation counted
    /// Combo, 4% more damage for each Viper Strike before the Bite now.
    #[test]
    #[ignore]
    fn audit_culmination_counts_the_combo_the_rotation_builds() {
        use pricer_core::gems::GemPlace;
        use pricer_core::rotation::COMBO;
        let (mut calc, b, _keep) = audit_calc();
        let bite = b.skill_named("Viper's Bite").unwrap();
        let info = calc.gems(Some(bite), Some(bite.group)).unwrap();
        let rotation = audit_rotation(&["Viper Strike+x4", "Viper's Bite"]);
        let mut hits = |gem: &str| {
            let place = GemPlace {
                group: bite.group,
                target: info.new_socket.unwrap(),
                gem: gem.into(),
            };
            let w = calc
                .work_rotation_with(&b, &rotation, Some(bite), Some(&place))
                .unwrap();
            let a = &w.numbers[1];
            println!("{gem}: {:?}", w.result.map(|r| r.dps));
            a.asked
                .iter()
                .zip(&a.variants)
                .map(|(s, n)| {
                    let mut rest = s.clone();
                    let combo = rest.remove(COMBO).unwrap().as_i64().unwrap();
                    (combo, rest, n.hit.unwrap())
                })
                .collect::<Vec<_>>()
        };
        let got = hits("Culmination II");
        // The same enemy with and without the Combo (one not Poisoned takes
        // another hit altogether).
        let mut asked_both_ways = 0;
        for (combo, rest, hit) in got.iter().filter(|(c, ..)| *c > 0) {
            assert_eq!(*combo, 4);
            for (_, _, none) in got.iter().filter(|(c, r, _)| *c == 0 && r == rest) {
                asked_both_ways += 1;
                // Not 1.16 exactly: armour takes less from a bigger hit.
                assert!((hit / none - 1.16).abs() < 0.02, "{hit} vs {none}");
            }
        }
        // The first round asks with none, the play-out then with 4; the
        // Poisons on the enemy may differ between the two.
        let most = |some: bool| {
            got.iter()
                .filter(|(c, ..)| (*c > 0) == some)
                .map(|(.., h)| *h)
                .fold(0.0, f64::max)
        };
        assert!(
            asked_both_ways > 0 || (most(true) / most(false) - 1.16).abs() < 0.02,
            "{got:?}"
        );
    }

    /// (Ches, 2026-12-21) Next passives said "the rotation deals no
    /// damage" for his "Mapping" rotation, which the Skill rotation window
    /// works out fine: its enemies die, at PoB's normal monster's life (no
    /// life given). The passives' quicker path (driver.lua
    /// make_rotation_dps, the optimizer's too) never sent that life, so
    /// the play-out failed, its DPS came back as 0, and the reason was
    /// lost. Now each step's numbers carry PoB's life there too, and the
    /// list's base is the Skill rotation window's DPS.
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_ranks_passives_by_a_rotation_whose_enemies_die() {
        use pricer_core::rotation::{Rotation, Step};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("pob-calc")).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let b = calc.load(&build).unwrap().clone();
        let rotation = Rotation {
            steps: vec![
                Step::new("High Velocity Rounds"),
                Step::new("Fragmentation Rounds"),
            ],
            pack: 5,
            kills: true,
            ..Rotation::default()
        };
        assert!(rotation.life_given().is_none(), "PoB's life, not one given");
        let base = calc
            .work_rotation(&b, &rotation, None)
            .unwrap()
            .result
            .unwrap()
            .pack_dps;
        assert!(base > 0.0);
        let info = calc
            .passives_with(3, None, Some((&rotation, SmallRotation::No)))
            .unwrap();
        assert_eq!(info.rotation_problem, None);
        let got = info.rotation_base.unwrap();
        assert!((got - base).abs() <= 1e-6 * base, "{got} vs {base}");
        assert!(calc.passives(1, None).is_ok());
    }

    /// (Ches, 2026-12-19: "Will the passive tree window reflect this
    /// change now?") Next passives ranks by PoB's own numbers, where "Have
    /// you Crit Recently?" is a Configuration tick, off unless ticked: a
    /// build critting on most uses was ranked as if it never crit, and
    /// Moment of Truth ("if you haven't dealt a Critical Hit Recently")
    /// came out on top. The list is now worked out with the condition on
    /// when a crit in the last 4 seconds is more likely than not, as the
    /// skill rotation decides it.
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_ranks_passives_as_having_crit_recently() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        // The fixture's skill crits rarely (about 5% a use, under 3 uses
        // in 4 s): left as PoB has it.
        let rare = calc.passives(1, None).unwrap().crit_recently.unwrap();
        assert!(!rare.assumed && rare.chance < 0.1, "{rare:?}");
        // With +60% to Critical Hit Chance it crits on about half its
        // uses: the list is worked out as having crit recently.
        calc.edit(
            &Change::CustomMods {
                groups: vec![pricer_core::pob::CustomModGroup {
                    title: "Crits".into(),
                    enabled: true,
                    text: "+60% to Critical Hit Chance".into(),
                }],
            },
            None,
        )
        .unwrap();
        let often = calc.passives(1, None).unwrap().crit_recently.unwrap();
        assert!(often.assumed && often.chance > 0.4, "{often:?}");
        // The build's own Configuration is left as it was.
        let info = calc.config(None).unwrap();
        assert!(
            !info
                .sections
                .iter()
                .flat_map(|s| &s.options)
                .any(|o| o.var == "conditionCritRecently" && o.value == Some(json!(true))),
            "the tick leaked into the build"
        );
    }

    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_reads_ailments_inflicted_lately_with_the_patch() {
        use pricer_core::pob::{Change, CustomModGroup};
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let line =
            "50% increased Damage if you've inflicted a Damaging Ailment in the past 8 seconds";
        let dps = |off: &[&str], on: bool| {
            set_patches_off(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            let cache = tempfile::tempdir().unwrap();
            let mut calc = Calc::start(&pob, cache.path()).unwrap();
            let base = calc.load(&build).unwrap().dps.unwrap();
            let e = calc
                .edit(
                    &Change::CustomMods {
                        groups: vec![CustomModGroup {
                            title: "Weak Points".into(),
                            enabled: true,
                            text: line.into(),
                        }],
                    },
                    None,
                )
                .unwrap();
            if !on {
                return (base, e.build.dps.unwrap());
            }
            let set = calc.edit(
                &Change::Config {
                    var: pricer_core::rotation::AILMENT_RECENTLY.into(),
                    value: Some(json!(true)),
                },
                None,
            );
            match set {
                Ok(e) => (base, e.build.dps.unwrap()),
                Err(e) => {
                    assert!(off.contains(&"ailment_recently"), "{e}");
                    (base, f64::NAN)
                }
            }
        };
        // The line counts only while the condition is set.
        let (base, unset) = dps(&[], false);
        assert!((unset - base).abs() < 0.01, "{base} {unset}");
        let (_, set) = dps(&[], true);
        assert!(set > base * 1.3, "{base} -> {set}");
        // The patch off: PoB has no such option.
        let (_, off) = dps(&["ailment_recently"], true);
        set_patches_off(&[]);
        assert!(off.is_nan());
    }

    /// Audit (2026-12-18), finding 4: the optimizer's tree change
    /// (`set_tree`) had no undo tab, so its history entry held no PoB undo
    /// state and Undo did nothing while saying it had. Undone, the tree is
    /// as it was; redone, as the change made it. The fixture's build has no
    /// tree, so this takes a build that has one:
    /// POE2_PRICER_AUDIT_BUILD=<a copy of a build> (e.g. Ches's).
    /// A kept plan PoB can't load is set aside (kept, not deleted) and the
    /// build loads from its file. Audit: the load failed every time, and
    /// "Drop the plan" needs a loaded build, so the build could never be
    /// opened again until the plan file was found and removed by hand.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_sets_aside_a_plan_it_cant_load() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = cache.path().join("build.xml");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml"),
            &build,
        )
        .unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        let plan = calc.plan_file(&build);
        std::fs::create_dir_all(plan.parent().unwrap()).unwrap();
        std::fs::write(&plan, "<PathOfBuilding2><Build").unwrap();
        let loaded = calc.load(&build).map(|b| b.dps);
        assert!(loaded.is_ok(), "{loaded:?}");
        assert!(!plan.exists(), "the plan is out of the way");
        let aside: Vec<_> = std::fs::read_dir(plan.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains("unreadable"))
            .collect();
        assert_eq!(aside.len(), 1, "and kept beside it");
        assert!(!calc.edits.unsaved, "the file's build, no plan");
    }

    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_undoes_a_tree_put_in_at_once() {
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = std::path::PathBuf::from(
            std::env::var("POE2_PRICER_AUDIT_BUILD")
                .expect("POE2_PRICER_AUDIT_BUILD: a copy of a build with a tree"),
        );
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        let mut before = calc.tree_alloc(None).unwrap().alloc;
        before.sort_unstable();
        assert!(before.len() > 10, "{before:?}");
        // A smaller tree: the last few passives dropped.
        let fewer: Vec<u32> = before[..before.len() - 5].to_vec();
        calc.edit(
            &Change::SetTree {
                nodes: fewer.clone(),
                chosen: Default::default(),
                weapon_sets: None,
            },
            None,
        )
        .unwrap();
        let mut now = calc.tree_alloc(None).unwrap().alloc;
        now.sort_unstable();
        assert!(
            now.len() < before.len(),
            "{} vs {}",
            now.len(),
            before.len()
        );
        let changed = now.clone();
        calc.undo(None).unwrap();
        let mut undone = calc.tree_alloc(None).unwrap().alloc;
        undone.sort_unstable();
        assert_eq!(undone, before, "undo put the tree back");
        calc.redo(None).unwrap();
        let mut redone = calc.tree_alloc(None).unwrap().alloc;
        redone.sort_unstable();
        assert_eq!(redone, changed);
    }

    /// Audit (2026-12-18), finding 5: removing a skill group before the
    /// build's own main one shifted PoB's main group but not the driver's
    /// note of it (`own_main`), so the next edit, and the save, picked the
    /// group after it.
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_keeps_the_main_skill_when_an_earlier_group_goes() {
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let builds = tempfile::tempdir().unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        // The fixture with its second group (High Velocity Rounds) as main.
        let text = std::fs::read_to_string(&fixture).unwrap().replacen(
            "mainSocketGroup=\"1\"",
            "mainSocketGroup=\"2\"",
            1,
        );
        let a = builds.path().join("A.xml");
        std::fs::write(&a, text).unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        let loaded = calc.load(&a).unwrap().clone();
        assert_eq!(loaded.skill.as_deref(), Some("High Velocity Rounds"));
        let edited = calc.edit(&Change::RemoveGroup { group: 1 }, None).unwrap();
        assert_eq!(edited.build.skill.as_deref(), Some("High Velocity Rounds"));
        // The next edit works the build out for its own main skill again.
        let next = calc.edit(&Change::Level { level: 89 }, None).unwrap();
        assert_eq!(next.build.skill.as_deref(), Some("High Velocity Rounds"));
        // Undone, the group is back and the main skill still the same.
        calc.undo(None).unwrap();
        let undone = calc.undo(None).unwrap();
        assert_eq!(undone.build.skill.as_deref(), Some("High Velocity Rounds"));
        let again = calc.edit(&Change::Level { level: 88 }, None).unwrap();
        assert_eq!(again.build.skill.as_deref(), Some("High Velocity Rounds"));
        // Removed again and saved: the file names the same skill's group.
        calc.edit(&Change::RemoveGroup { group: 1 }, None).unwrap();
        calc.save(true).unwrap();
        let saved = std::fs::read_to_string(&a).unwrap();
        assert!(saved.contains("mainSocketGroup=\"1\""), "{}", &saved[..400]);
    }

    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_edits_skills_as_its_tab_does() {
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let builds = tempfile::tempdir().unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let a = builds.path().join("A.xml");
        std::fs::copy(&fixture, &a).unwrap();

        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&a).unwrap();
        let info = calc.skills(None).unwrap();
        assert_eq!(info.groups[0].gems[0].name, "Fragmentation Rounds");
        assert!(info.groups[0].main && info.groups[0].editable());
        assert!(
            info.groups.iter().any(|g| !g.editable()),
            "the weapon's own skill"
        );
        assert!(info.catalogue.len() > 300, "{}", info.catalogue.len());
        assert!(!info.find_gems("brutality", Some(true), 5).is_empty());

        // A support added: the skill hits harder; taken out: as it was.
        let dps = info.build.dps.unwrap();
        let added = Change::AddGem {
            group: 1,
            name: "brutality i".into(),
            replace: None,
        };
        let e = calc.edit(&added, None).unwrap();
        assert!(e.build.dps.unwrap() > dps && e.edits.unsaved);
        let info = calc.skills(None).unwrap();
        assert_eq!(info.groups[0].gems[1].name, "Brutality I");
        assert!(info.groups[0].gems[1].support);
        // In its place, as an optimizer's gem swap does.
        calc.edit(
            &Change::AddGem {
                group: 1,
                name: "Brutality II".into(),
                replace: Some(2),
            },
            None,
        )
        .unwrap();
        let info = calc.skills(None).unwrap();
        assert_eq!(info.groups[0].gems.len(), 2);
        assert_eq!(info.groups[0].gems[1].name, "Brutality II");
        // The supports tried for a group named.
        let gems = calc.gems(None, Some(1)).unwrap();
        assert!(gems.supports.iter().any(|s| s.name == "Brutality II"));
        assert!(calc.gems(None, Some(99)).is_err());
        calc.edit(&Change::RemoveGem { group: 1, gem: 2 }, None)
            .unwrap();
        assert_eq!(calc.skills(None).unwrap().groups[0].gems.len(), 1);
        assert!(
            calc.edit(
                &Change::AddGem {
                    group: 1,
                    name: "No Such Gem".into(),
                    replace: None,
                },
                None
            )
            .is_err()
        );

        // A new group, labelled; then removed.
        let n = calc.skills(None).unwrap().groups.len();
        calc.edit(
            &Change::AddGem {
                group: 0,
                name: "Lightning Arrow".into(),
                replace: None,
            },
            None,
        )
        .unwrap();
        let info = calc.skills(None).unwrap();
        assert_eq!(info.groups.len(), n + 1);
        let at = info
            .groups
            .iter()
            .position(|g| g.gems.first().is_some_and(|x| x.name == "Lightning Arrow"))
            .unwrap() as u32
            + 1;
        calc.edit(
            &Change::Group {
                group: at,
                enabled: Some(false),
                full_dps: None,
                label: Some("Clear".into()),
                weapon_sets: None,
            },
            None,
        )
        .unwrap();
        let g = &calc.skills(None).unwrap().groups[at as usize - 1];
        assert!(!g.enabled && g.own_label == "Clear");
        calc.edit(&Change::RemoveGroup { group: at }, None).unwrap();
        assert_eq!(calc.skills(None).unwrap().groups.len(), n);
        // Undo brings it back.
        calc.undo(None).unwrap();
        assert_eq!(calc.skills(None).unwrap().groups.len(), n + 1);
        // A minion skill as the main skill: PoB's minion choices for it, and
        // the minion's skill picked as its sidebar does.
        assert!(
            info.build.minions.is_none(),
            "not for a skill without minions"
        );
        calc.edit(
            &Change::AddGem {
                group: 0,
                name: "Raise Zombie".into(),
                replace: None,
            },
            None,
        )
        .unwrap();
        let info = calc.skills(None).unwrap();
        let at = info
            .groups
            .iter()
            .position(|g| g.gems.first().is_some_and(|x| x.name == "Raise Zombie"))
            .unwrap() as u32
            + 1;
        let main = Some(pricer_core::pob::SkillAt {
            group: at,
            active: 1,
        });
        // A skill only the plan has is found by name, as the windows pick it.
        assert_eq!(
            calc.build.as_ref().unwrap().skill_named("Raise Zombie"),
            main
        );
        let build = calc.skills(main).unwrap().build;
        let minions = build.minions.expect("Raise Zombie's minion choices");
        assert_eq!(minions.minions.len(), 1, "{minions:?}");
        assert!(!minions.skills.is_empty(), "{minions:?}");
        assert_eq!(minions.skill, Some(1));
        let e = calc
            .edit(
                &Change::Minion {
                    minion: None,
                    skill: Some(1),
                },
                main,
            )
            .unwrap();
        assert!(e.build.minion, "the numbers are the minion's");
        assert!(
            calc.edit(
                &Change::Minion {
                    minion: Some("No Such Minion".into()),
                    skill: None,
                },
                main,
            )
            .is_err()
        );
    }

    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_wears_the_builds_items_as_its_tab_does() {
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let builds = tempfile::tempdir().unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let a = builds.path().join("A.xml");
        std::fs::copy(&fixture, &a).unwrap();

        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&a).unwrap();
        let info = calc.items(None).unwrap();
        assert_eq!(info.slots[0].slot, "Weapon 1");
        assert_eq!(info.worn_in(13), Some("Weapon 1"));
        let ring = info.for_slot("Ring 1");
        assert!(ring.iter().any(|i| i.id == 5), "{ring:?}");

        // PoB's tooltip: the item, then what wearing it would change.
        let tip = calc.item_tooltip(5, Some("Ring 1"), None).unwrap();
        let plain: Vec<String> = tip.iter().map(|l| pricer_core::sheet::plain(l)).collect();
        assert_eq!(plain[0], "Sapphire Ring of the Penguin");
        assert!(
            plain
                .iter()
                .any(|l| l.starts_with("Equipping this item in Ring 1")),
            "{plain:?}"
        );
        assert!(!plain.iter().any(|l| l.starts_with("Tip: ")));

        let life = info.build.life.unwrap();
        let e = calc
            .edit(
                &Change::Wear {
                    slot: "Ring 1".into(),
                    id: 5,
                },
                None,
            )
            .unwrap();
        assert!(e.edits.unsaved && e.build.life.unwrap() < life);
        assert_eq!(calc.items(None).unwrap().worn_in(5), Some("Ring 1"));
        assert!(
            calc.edit(
                &Change::Wear {
                    slot: "Helmet".into(),
                    id: 5
                },
                None
            )
            .is_err()
        );
        calc.edit(
            &Change::Unequip {
                slot: "Gloves".into(),
            },
            None,
        )
        .unwrap();
        assert_eq!(calc.items(None).unwrap().worn_in(11), None);

        // PoB's item database: a unique found, its tooltip, added and worn.
        use pricer_core::pob::NewItem;
        let db = calc.item_db("unique", "andvarius", None).unwrap();
        let andvarius = &db.items[0];
        assert_eq!(andvarius.name, "Andvarius, Gold Ring");
        assert_eq!(andvarius.slot.as_deref(), Some("Ring 1"));
        assert!(db.types.iter().any(|t| t == "Ring"), "{:?}", db.types);
        let unique = NewItem::Unique {
            name: andvarius.name.clone(),
        };
        let tip = calc.new_item_tooltip(&unique, None).unwrap();
        assert_eq!(pricer_core::sheet::plain(&tip[0]), "Andvarius");
        assert!(
            tip.iter()
                .any(|l| l.contains("Equipping this item in Ring")),
            "{tip:?}"
        );
        calc.edit(
            &Change::AddItem {
                item: unique,
                wear: true,
                slot: Some("Ring 2".into()),
                active: false,
            },
            None,
        )
        .unwrap();
        let items = calc.items(None).unwrap();
        let id = items
            .items
            .iter()
            .find(|i| i.name == "Andvarius, Gold Ring")
            .unwrap()
            .id;
        assert_eq!(items.worn_in(id), Some("Ring 2"));
        // A base: a Normal item of it, kept in the build, not worn.
        let bases = calc.item_db("base", "emerald ring", None).unwrap();
        assert_eq!(bases.items[0].name, "Emerald Ring");
        calc.edit(
            &Change::AddItem {
                item: NewItem::Base {
                    name: "Emerald Ring".into(),
                },
                wear: false,
                slot: None,
                active: false,
            },
            None,
        )
        .unwrap();
        let items = calc.items(None).unwrap();
        let ring = items
            .items
            .iter()
            .find(|i| i.name == "Emerald Ring")
            .unwrap();
        assert_eq!(ring.rarity.as_deref(), Some("NORMAL"));
        assert_eq!(items.worn_in(ring.id), None);

        // Edited as PoB's "Edit..." saves it: the same id, worn where it was.
        let gloves = items.items.iter().find(|i| i.id == 11).unwrap();
        assert!(gloves.raw.contains("Cultist Gauntlets"), "{}", gloves.raw);
        calc.edit(
            &Change::Wear {
                slot: "Gloves".into(),
                id: 11,
            },
            None,
        )
        .unwrap();
        calc.edit(
            &Change::EditItem {
                id: 11,
                item: "Rarity: RARE\nHarness Grip\nCultist Gauntlets\n+40 to maximum Life".into(),
                slot: None,
            },
            None,
        )
        .unwrap();
        let items = calc.items(None).unwrap();
        let edited = items.items.iter().find(|i| i.id == 11).unwrap();
        assert_eq!(edited.name, "Harness Grip, Cultist Gauntlets");
        assert!(edited.raw.contains("+40 to maximum Life"), "{}", edited.raw);
        assert_eq!(items.worn_in(11), Some("Gloves"));
        let unread = calc.edit(
            &Change::EditItem {
                id: 11,
                item: "nothing like an item".into(),
                slot: None,
            },
            None,
        );
        assert!(unread.is_err());
        // PoB's "Add modifier...": the gloves' prefixes, one added.
        let text = edited.raw.clone();
        let mods = calc.item_mods(&text).unwrap();
        let labels: Vec<&str> = mods.sources.iter().map(|s| s.label.as_str()).collect();
        assert!(
            labels.contains(&"Prefix") && labels.contains(&"Suffix"),
            "{labels:?}"
        );
        let prefixes = &mods.sources.iter().find(|s| s.id == "PREFIX").unwrap().mods;
        let life = prefixes
            .iter()
            .find(|m| m.lines.iter().any(|l| l.contains("maximum Life")))
            .expect("a life prefix for gloves");
        let added = calc.item_add_mod(&text, "PREFIX", &life.id).unwrap();
        assert!(added.contains("+40 to maximum Life"), "{added}");
        assert_eq!(
            added.lines().filter(|l| l.contains("maximum Life")).count(),
            2,
            "{added}"
        );
        // Its tooltip shows the roll, not the range (PoB's database view does).
        let rolled = pricer_core::pob_items::set_range(
            &added,
            pricer_core::pob_items::ranged_lines(&added)
                .iter()
                .find(|r| r.text.contains("maximum Life"))
                .unwrap()
                .line,
            1.0,
        );
        let tip = calc
            .new_item_tooltip(&NewItem::Text { item: rolled }, None)
            .unwrap();
        let plain: Vec<String> = tip.iter().map(|l| pricer_core::sheet::plain(l)).collect();
        assert!(
            !plain
                .iter()
                .any(|l| l.contains("to maximum Life") && l.contains('(')),
            "{plain:?}"
        );
        // Its sockets: what PoB lets go in them; one rune put in.
        let runes = calc.item_runes(&added, None).unwrap();
        assert!(runes.socket_limit > 0, "{runes:?}");
        let rune = runes.runes.first().expect("a rune for gloves");
        let socketed =
            pricer_core::pob_items::set_sockets(&added, std::slice::from_ref(&rune.name));
        calc.edit(
            &Change::EditItem {
                id: 11,
                item: socketed,
                slot: None,
            },
            None,
        )
        .unwrap();
        assert!(
            rune.label.starts_with(&format!("{}: ", rune.name)),
            "{rune:?}"
        );
        // Written again by PoB: the rune's own lines come with it.
        let rewritten = calc
            .item_text(&pricer_core::pob_items::set_sockets(
                &added,
                std::slice::from_ref(&rune.name),
            ))
            .unwrap();
        assert!(rewritten.contains("{rune}"), "{rewritten}");
        let items = calc.items(None).unwrap();
        let gloves = items.items.iter().find(|i| i.id == 11).unwrap();
        assert_eq!(
            pricer_core::pob_items::sockets(&gloves.raw),
            std::slice::from_ref(&rune.name)
        );
        // Taken out of the build, and off.
        calc.edit(&Change::RemoveItem { id: 11 }, None).unwrap();
        let items = calc.items(None).unwrap();
        assert!(!items.items.iter().any(|i| i.id == 11));
        assert_eq!(items.worn_in(11), None);
    }

    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_anoints_with_the_games_recipes() {
        use pricer_core::pob::NewItem;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let builds = tempfile::tempdir().unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let a = builds.path().join("A.xml");
        std::fs::copy(&fixture, &a).unwrap();
        let amulet = "Rarity: RARE\nDoom Charm\nCrimson Amulet\n--------\nItem Level: 80\n--------\n+50 to maximum Life\n";

        // Before the game's recipes are read. PoB 0.26's 1.0 tree has no
        // recipes: nothing to anoint with, and it says so. PoB 0.27's has
        // its own (960 of them): those, and "recipes" known (it said none,
        // so the Items window asked for the game's files for nothing).
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&a).unwrap();
        let none = calc.item_anoints(amulet).unwrap();
        assert!(none.anointable, "{none:?}");
        let pobs_own = !none.notables.is_empty();
        assert_eq!(none.recipes, pobs_own, "{:?}", none.notables.len());
        if !pobs_own {
            // The game's recipes, as the app keeps them: read when first
            // asked, even after the helper started.
            std::fs::write(
                crate::game_data::anoints_file(cache.path()),
                r#"{"ailments38": ["Paranoia", "Greed", "Isolation"], "no_such_node": ["Ire", "Ire", "Ire"]}"#,
            )
            .unwrap();
            drop(calc);
            calc = Calc::start(&pob, cache.path()).unwrap();
            calc.load(&a).unwrap();
        }
        let info = calc.item_anoints(amulet).unwrap();
        assert!(info.recipes, "{info:?}");
        if !pobs_own {
            assert_eq!(info.notables.len(), 1, "{info:?}");
        }
        // The same recipe either way (the game's, and PoB 0.27's export).
        let toxins = info
            .notables
            .iter()
            .find(|n| n.name == "Fast Acting Toxins")
            .expect("Fast Acting Toxins");
        assert_eq!(toxins.name, "Fast Acting Toxins");
        assert_eq!(toxins.emotions, ["Paranoia", "Greed", "Isolation"]);
        assert!(toxins.matches("ailments faster"), "{toxins:?}");
        assert!(info.current.is_empty());

        // Anointed: PoB's line, which its calculation reads as the passive.
        let anointed = calc
            .item_anoint(amulet, Some("Fast Acting Toxins"))
            .unwrap();
        assert!(
            anointed.contains("Allocates Fast Acting Toxins"),
            "{anointed}"
        );
        assert_eq!(
            calc.item_anoints(&anointed).unwrap().current,
            ["Fast Acting Toxins"]
        );
        let tip = calc
            .new_item_tooltip(
                &NewItem::Text {
                    item: anointed.clone(),
                },
                None,
            )
            .unwrap();
        let plain: Vec<String> = tip.iter().map(|l| pricer_core::sheet::plain(l)).collect();
        assert!(
            plain.iter().any(|l| l == "Allocates Fast Acting Toxins"),
            "{plain:?}"
        );
        // Taken off again; an unknown notable is refused; a ring can't be.
        let off = calc.item_anoint(&anointed, None).unwrap();
        assert!(!off.contains("Allocates"), "{off}");
        assert!(
            calc.item_anoint(amulet, Some("Heart of the Warrior"))
                .is_err()
        );
        let ring = "Rarity: NORMAL\nGold Ring\n";
        assert!(!calc.item_anoints(ring).unwrap().anointable);
    }

    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_lays_out_and_allocates_the_tree() {
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let builds = tempfile::tempdir().unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let a = builds.path().join("A.xml");
        std::fs::copy(&fixture, &a).unwrap();

        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&a).unwrap();
        let layout = calc.tree().unwrap();
        assert!(layout.nodes.len() > 3000, "{}", layout.nodes.len());
        assert!(layout.links.len() > 3000, "{}", layout.links.len());
        assert!(layout.links.iter().any(|l| l.arc.is_some()));
        assert!(layout.nodes.iter().any(|n| n.start == Some(true)));
        let before = calc.tree_alloc(None).unwrap();
        assert!(layout.fits(&before));
        assert!(before.alloc.is_empty(), "{:?}", before.alloc);

        // PoB's tooltip: the passive, then what taking the path would give.
        let tip = calc.node_tooltip(55, None).unwrap();
        let plain: Vec<String> = tip
            .lines
            .iter()
            .map(|l| pricer_core::sheet::plain(l))
            .collect();
        assert_eq!(plain[0], "Fast Acting Toxins");
        assert_eq!(tip.path.len(), 16, "{:?}", tip.path);
        assert!(
            plain.iter().any(|l| l.contains("points to node")),
            "{plain:?}"
        );

        let e = calc
            .edit(
                &Change::Alloc {
                    node: 55,
                    attribute: None,
                    weapon_set: None,
                },
                None,
            )
            .unwrap();
        assert!(e.edits.unsaved);
        let after = calc.tree_alloc(None).unwrap();
        assert!(
            after.alloc.contains(&55) && after.alloc.len() == 16,
            "{:?}",
            after.alloc
        );
        assert_eq!(after.used, 16);
        calc.edit(&Change::Dealloc { node: 55 }, None).unwrap();
        assert!(!calc.tree_alloc(None).unwrap().alloc.contains(&55));

        // An attribute passive, given what PoB's hotkeys pick, and switched.
        let attr = layout
            .nodes
            .iter()
            .find(|n| n.attribute == Some(true) && n.asc.is_none())
            .unwrap()
            .id;
        let path = calc.node_tooltip(attr, None).unwrap().path;
        calc.edit(
            &Change::Alloc {
                node: attr,
                attribute: Some("Dexterity".into()),
                weapon_set: None,
            },
            None,
        )
        .unwrap();
        let a = calc.tree_alloc(None).unwrap();
        assert_eq!(a.chosen.get(&attr).map(String::as_str), Some("Dexterity"));
        // Every attribute passive on the way too (passives allocated
        // before keep theirs).
        let on_path: Vec<&String> = path.iter().filter_map(|id| a.chosen.get(id)).collect();
        assert!(on_path.len() > 1, "{path:?} {:?}", a.chosen);
        assert!(on_path.iter().all(|c| *c == "Dexterity"), "{:?}", a.chosen);
        calc.edit(
            &Change::Alloc {
                node: attr,
                attribute: Some("Intelligence".into()),
                weapon_set: None,
            },
            None,
        )
        .unwrap();
        let a = calc.tree_alloc(None).unwrap();
        assert_eq!(
            a.chosen.get(&attr).map(String::as_str),
            Some("Intelligence")
        );

        // A jewel socket: allocated, a jewel put in it, its radius ring.
        assert!(a.sockets.is_empty(), "{:?}", a.sockets);
        let socket = 60735;
        calc.edit(
            &Change::Alloc {
                node: socket,
                attribute: None,
                weapon_set: None,
            },
            None,
        )
        .unwrap();
        let slot = format!("Jewel {socket}");
        let jewel = "Item Class: Jewels\nRarity: Rare\nGloom Spark\nTime-Lost Ruby\n\
                     --------\nRadius: Small\nItem Level: 80\n--------\n\
                     +12% to Fire Resistance\n8% increased maximum Life\n";
        calc.edit(
            &Change::Equip {
                slot: slot.clone(),
                item: jewel.into(),
            },
            None,
        )
        .unwrap();
        let a = calc.tree_alloc(None).unwrap();
        let s = &a.sockets[&socket];
        assert_eq!(s.slot, slot);
        let id = s.jewel.expect("the jewel is in the socket");
        assert_eq!(s.fits, [id]);
        assert!(s.ring.is_some_and(|[_, outer]| outer > 0.0), "{s:?}");
        // The passives in its reach: some, all near the socket.
        let reach = calc.tree().unwrap().in_radius(&a);
        assert!(!reach[&socket].is_empty(), "{reach:?}");
        assert_eq!(a.jewels[0].name, "Gloom Spark, Time-Lost Ruby");
        // PoB's tooltip for the socket is its jewel's.
        let tip = calc.node_tooltip(socket, None).unwrap();
        assert_eq!(pricer_core::sheet::plain(&tip.lines[0]), "Gloom Spark");
        calc.edit(&Change::Unequip { slot }, None).unwrap();
        assert_eq!(calc.tree_alloc(None).unwrap().sockets[&socket].jewel, None);
    }

    /// A search's result sent to the in-game planner is the build it was
    /// found on with its changes, under a name of its own; the build and
    /// the plan open on it stay as they are, undo steps too.
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_sends_a_find_beside_the_plan() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let builds = tempfile::tempdir().unwrap();
        let games = tempfile::tempdir().unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let a = builds.path().join("A.xml");
        std::fs::copy(&fixture, &a).unwrap();

        // The find's tree: a passive and the way to it, taken in a plan
        // and then dropped.
        let alloc = |node| Change::Alloc {
            node,
            attribute: None,
            weapon_set: None,
        };
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&a).unwrap();
        calc.edit(&alloc(55), None).unwrap();
        let shown = calc.tree_alloc(None).unwrap();
        assert!(shown.alloc.len() > 1);
        calc.drop_plan().unwrap();
        // Another plan is open meanwhile.
        calc.edit(&Change::Level { level: 50 }, None).unwrap();

        let result = PlannerBuild {
            name: optimizer_planner_name(Some(&a)),
            xml: std::fs::read_to_string(&a).unwrap(),
            changes: vec![
                Change::SetTree {
                    nodes: shown.alloc.clone(),
                    chosen: Default::default(),
                    weapon_sets: None,
                },
                Change::Unequip {
                    slot: "Gloves".into(),
                },
            ],
            note: Some("A note.".into()),
        };
        let helper = Calc::start(&pob, cache.path()).unwrap();
        let sent = result.send(helper, Some(games.path())).unwrap();
        assert_eq!(sent.path.file_name().unwrap(), "A (optimizer).build");
        assert!(sent.line().ends_with("A note."), "{}", sent.line());
        let made: pricer_core::planner::Build =
            serde_json::from_str(&std::fs::read_to_string(&sent.path).unwrap()).unwrap();
        assert_eq!(made.name, "A (optimizer)");
        assert_eq!(made.passives.len(), shown.alloc.len());
        assert!(
            made.inventory_slots
                .iter()
                .any(|s| s.inventory_id == "Weapon1")
        );
        assert!(
            !made
                .inventory_slots
                .iter()
                .any(|s| s.inventory_id == "Gloves1")
        );

        // The plan is as it was, and only it is kept.
        assert_eq!(calc.tree_alloc(None).unwrap().alloc.len(), 0);
        assert_eq!((calc.edits().undo, calc.edits().unsaved), (1, true));
        let plans = std::fs::read_dir(cache.path().join("plans")).unwrap();
        assert_eq!(plans.count(), 2, "one plan and what it stands on");

        // The same find beside the build: what differs, and nothing of the
        // plan open meanwhile.
        let helper = Calc::start(&pob, cache.path()).unwrap();
        let skill = calc.load(&a).unwrap().main_name().unwrap().to_owned();
        let played = pricer_core::rotation::Rotation {
            steps: vec![pricer_core::rotation::Step::parse(&skill).unwrap()],
            ..Default::default()
        };
        let compared = result
            .compare(
                helper,
                None,
                None,
                &[("One".into(), Default::default()), ("Two".into(), played)],
            )
            .unwrap();
        for r in &compared.rows {
            eprintln!("{r:?}");
        }
        let two = &compared.rotations[1];
        assert!(!two.change().expect("worked out").1, "less damage: {two:?}");
        assert!(compared.skill.is_some());
        assert!(!compared.rows.is_empty() && compared.unchanged > 3);
        assert!(compared.rows.iter().all(|r| r.before != r.after));
        assert!(
            compared.rotations[0].change().is_none(),
            "one with no steps"
        );

        // A change PoB refuses: nothing half done is written.
        std::fs::remove_file(&sent.path).unwrap();
        let mut bad = result.clone();
        bad.changes.push(Change::Unequip {
            slot: "Gloves".into(),
        });
        let helper = Calc::start(&pob, cache.path()).unwrap();
        assert!(bad.send(helper, Some(games.path())).is_err());
        assert_eq!(std::fs::read_dir(games.path()).unwrap().count(), 0);
    }

    /// The in-game planner's file, made by PoB's own data: game ids for the
    /// gems (BaseItemTypes, some `Gem/` not `Gems/`, as the game has them),
    /// the gear slots by the game's inventory names, and a plan's change in
    /// it (the optimizer's results go out as the plan).
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_makes_an_in_game_planner_build() {
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let builds = tempfile::tempdir().unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let a = builds.path().join("A.xml");
        std::fs::copy(&fixture, &a).unwrap();

        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&a).unwrap();
        let made = calc.planner(None).unwrap();
        let b = &made.build;
        assert_eq!(b.problem(), None);
        assert_eq!(b.name, "A");
        let gems: Vec<&str> = b.skills.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            gems,
            [
                "Metadata/Items/Gem/SkillGemFragmentationRounds",
                "Metadata/Items/Gem/SkillGemHighVelocityRounds"
            ]
        );
        let slots: Vec<&str> = b
            .inventory_slots
            .iter()
            .map(|s| s.inventory_id.as_str())
            .collect();
        assert!(
            slots.contains(&"Weapon1") && slots.contains(&"Gloves1"),
            "{slots:?}"
        );
        let gloves = b
            .inventory_slots
            .iter()
            .find(|s| s.inventory_id == "Gloves1")
            .unwrap();
        assert!(
            gloves
                .additional_text
                .as_deref()
                .unwrap()
                .starts_with("<silver>{Cultist Gauntlets}"),
            "{gloves:?}"
        );

        // A passive put in the plan is in the file, by its game id, with
        // the class's start left out (the game gives it).
        // The plain passive nearest the class's start: PoB allocates the
        // path to it.
        let tree = calc.tree().unwrap();
        let start = tree.nodes.iter().find(|n| n.start == Some(true)).unwrap();
        let near = tree
            .nodes
            .iter()
            .filter(|n| n.kind == "Normal" && n.asc.is_none() && n.attribute.is_none())
            .min_by(|x, y| {
                let d = |n: &pricer_core::pob_tree::TreeNode| {
                    (n.x - start.x).powi(2) + (n.y - start.y).powi(2)
                };
                d(x).total_cmp(&d(y))
            })
            .unwrap()
            .id;
        calc.edit(
            &Change::Alloc {
                node: near,
                attribute: None,
                weapon_set: None,
            },
            None,
        )
        .unwrap();
        let named = calc.planner(Some("Planned")).unwrap();
        assert_eq!(named.build.name, "Planned");
        assert!(
            named.build.passives.len() > made.build.passives.len(),
            "{:?}",
            named.build.passives
        );
        assert!(
            named
                .build
                .passives
                .iter()
                .all(|p| !p.id.is_empty() && p.id.parse::<u32>().is_err())
        );
    }

    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_keeps_notes_and_makes_a_build_code() {
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let builds = tempfile::tempdir().unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let a = builds.path().join("A.xml");
        std::fs::copy(&fixture, &a).unwrap();

        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&a).unwrap();
        assert!(calc.notes().unwrap().text.starts_with("Hand-written"));

        // The code is PoB's: base64url of the zlib-packed build.
        let code = calc.build_code().unwrap();
        assert!(code.starts_with("eJ"), "{}", &code[..20]);
        assert!(!code.contains(['+', '/']));

        // Notes are kept at once (no plan open), as Configuration is.
        let (e, backup) = calc
            .set_config(
                &Change::Notes {
                    text: "Hello\r\n^xFF0000red".into(),
                },
                None,
            )
            .unwrap();
        assert!(backup.is_some() && !e.edits.unsaved);
        assert_eq!(calc.notes().unwrap().text, "Hello\n^xFF0000red");
        let xml = std::fs::read_to_string(&a).unwrap();
        assert!(xml.contains("Hello"), "the notes weren't saved");
        calc.undo(None).unwrap();
        assert!(calc.notes().unwrap().text.starts_with("Hand-written"));
    }

    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_keeps_configuration_in_the_build() {
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let builds = tempfile::tempdir().unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let a = builds.path().join("A.xml");
        std::fs::copy(&fixture, &a).unwrap();

        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&a).unwrap();
        let info = calc.config(None).unwrap();
        let find_opt = |info: &ConfigInfo, var: &str| {
            info.sections
                .iter()
                .flat_map(|s| &s.options)
                .find(|o| o.var == var)
                .cloned()
        };
        let blinded = find_opt(&info, "conditionEnemyBlinded").expect("PoB shows Blinded");
        assert!(!blinded.on());
        let boss = find_opt(&info, "enemyIsBoss").unwrap();
        assert!(boss.list.as_ref().is_some_and(|l| l.len() > 1));

        let set = Change::Config {
            var: "conditionEnemyBlinded".into(),
            value: Some(json!(true)),
        };
        let (edited, backup) = calc.set_config(&set, None).unwrap();
        assert!(backup.is_some(), "saved at once");
        assert!(!edited.edits.unsaved);
        assert!(
            std::fs::read_to_string(&a)
                .unwrap()
                .contains("conditionEnemyBlinded")
        );
        drop(calc);
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&a).unwrap();
        assert!(
            find_opt(&calc.config(None).unwrap(), "conditionEnemyBlinded")
                .unwrap()
                .on()
        );

        // Custom Modifiers: PoB reads each line; an on group adds to the
        // character, and is saved with the build.
        let life = calc.config(None).unwrap().build.life.unwrap();
        let groups = vec![pricer_core::pob::CustomModGroup {
            title: "Tests".into(),
            enabled: true,
            text: "+100 to maximum Life\nnot a mod at all".into(),
        }];
        let (edited, backup) = calc
            .set_config(&Change::CustomMods { groups }, None)
            .unwrap();
        assert!(backup.is_some() && !edited.edits.unsaved);
        let info = calc.config(None).unwrap();
        assert!(
            info.build.life.unwrap() > life,
            "{life} -> {:?}",
            info.build.life
        );
        let group = &info.custom_mods[0];
        assert_eq!(group.title, "Tests");
        assert!(group.lines[0].ok && !group.lines[1].ok, "{:?}", group.lines);
        assert_eq!(group.unread().collect::<Vec<_>>(), ["not a mod at all"]);
        assert!(
            std::fs::read_to_string(&a)
                .unwrap()
                .contains("+100 to maximum Life")
        );
        let mut off = group.group();
        off.enabled = false;
        calc.set_config(&Change::CustomMods { groups: vec![off] }, None)
            .unwrap();
        assert_eq!(calc.config(None).unwrap().build.life.unwrap(), life);

        // With a plan open, the option joins it, nothing is written.
        calc.edit(&Change::Level { level: 1 }, None).unwrap();
        let before = std::fs::read(&a).unwrap();
        let off = Change::Config {
            var: "conditionEnemyBlinded".into(),
            value: Some(json!(false)),
        };
        let (edited, backup) = calc.set_config(&off, None).unwrap();
        assert!(backup.is_none() && edited.edits.unsaved);
        assert_eq!(std::fs::read(&a).unwrap(), before);
        assert!(calc.set_config(&Change::Level { level: 2 }, None).is_err());
    }

    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_keeps_a_plan_until_saved_or_dropped() {
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let builds = tempfile::tempdir().unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let a = builds.path().join("A.xml");
        let b = builds.path().join("B.xml");
        std::fs::copy(&fixture, &a).unwrap();
        std::fs::copy(&fixture, &b).unwrap();
        let original = std::fs::read(&a).unwrap();

        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        let start = calc.load(&a).unwrap().clone();
        let planned = calc.edit(&Change::Level { level: 1 }, None).unwrap();
        assert!(planned.build.life < start.life);
        assert!(has_plan(cache.path(), &a));
        // Another build, then back: the plan with it.
        let other = calc.load(&b).unwrap().clone();
        assert_eq!(other.life, start.life);
        assert!(!calc.edits().unsaved);
        let back = calc.load(&a).unwrap().clone();
        assert_eq!(back.life, planned.build.life);
        assert!(calc.edits().unsaved);
        drop(calc);

        // A new helper (the app started again): the plan still.
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        assert_eq!(calc.load(&a).unwrap().life, planned.build.life);
        assert!(calc.edits().unsaved);
        assert_eq!(
            std::fs::read(&a).unwrap(),
            original,
            "the file isn't touched"
        );
        // The file changed under the plan (an import): no save over it.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&a, String::from_utf8(original.clone()).unwrap() + "\n").unwrap();
        let err = calc.save(false).unwrap_err().to_string();
        assert!(err.contains("was changed since it was loaded"), "{err}");
        // Dropped: the file's build, and no plan left.
        let dropped = calc.drop_plan().unwrap().clone();
        assert_eq!(dropped.life, start.life);
        assert!(!calc.edits().unsaved);
        assert!(!has_plan(cache.path(), &a));
        // Saved: in the file, and no plan left.
        calc.edit(&Change::Level { level: 1 }, None).unwrap();
        calc.save(false).unwrap();
        assert!(!has_plan(cache.path(), &a));
        let mut fresh = Calc::start(&pob, cache.path()).unwrap();
        assert_eq!(fresh.load(&a).unwrap().life, planned.build.life);
        assert!(!fresh.edits().unsaved);
    }

    /// PoB 0.27 moved the campaign's quest rewards onto the tree (nodes
    /// PoB allocates "for free": `isQuestReward`/`isFreeAllocate`, not
    /// counted as points spent). Next passives offered them as passives
    /// to spend a point on: Uhtred's Boon's "+10 to Spirit" came first,
    /// and allocating it spent no point (`a_copy_of_pobs_source_edits_
    /// undoes_and_saves` saw "used" stay put). Neither Next passives nor
    /// the optimizer's list of passives to ask for may hold one. On PoB
    /// 0.26 (no quest nodes) this holds with nothing to check.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
    fn a_copy_of_pobs_source_offers_no_quest_reward_as_a_passive() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let builds = tempfile::tempdir().unwrap();
        let build = builds.path().join("Quests.xml");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        std::fs::copy(&fixture, &build).unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        calc.load(&build).unwrap();
        let quests: std::collections::HashSet<u32> = calc
            .tree()
            .unwrap()
            .nodes
            .iter()
            .filter(|n| n.quest == Some(true))
            .map(|n| n.id)
            .collect();
        println!("{} quest reward nodes on the tree", quests.len());
        // Deep enough to reach the detached quest nodes (one step each).
        let next = calc.passives(3, None).unwrap();
        let offered: Vec<&str> = next
            .nodes
            .iter()
            .filter(|n| n.id.is_some_and(|id| quests.contains(&(id as u32))))
            .map(|n| n.name.as_str())
            .collect();
        assert!(offered.is_empty(), "quest rewards offered: {offered:?}");
        // Each one offered costs what PoB counts: the first one allocated
        // is `points` more passives spent.
        let used = next.used.unwrap();
        let first = &next.nodes[0];
        calc.edit(
            &Change::Alloc {
                node: first.id.unwrap() as u32,
                attribute: None,
                weapon_set: None,
            },
            None,
        )
        .unwrap();
        assert_eq!(
            calc.passives(1, None).unwrap().used,
            Some(used + first.points),
            "{}",
            first.name
        );
        let facts = calc.optimize_facts(None).unwrap();
        let asked: Vec<&str> = facts
            .passives
            .iter()
            .filter(|p| quests.contains(&p.id))
            .map(|p| p.name.as_str())
            .collect();
        assert!(asked.is_empty(), "quest rewards to ask for: {asked:?}");
    }

    /// Editing the loaded build in PoB's memory: passives, settings, gems,
    /// items and level, one undo list across them, and saving (with a
    /// backup, refused over a file changed meanwhile). Run by hand like the
    /// test above.
    #[test]
    #[ignore]
    fn a_copy_of_pobs_source_edits_undoes_and_saves() {
        use pricer_core::pob::Change;
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let builds = tempfile::tempdir().unwrap();
        let build = builds.path().join("Edited.xml");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        std::fs::copy(&fixture, &build).unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        let start = calc.load(&build).unwrap().clone();
        let used = calc.passives(1, None).unwrap().used.unwrap();
        let node = calc.passives(1, None).unwrap().nodes[0].id.unwrap() as u32;

        let close = |a: Option<f64>, b: Option<f64>| {
            let (a, b) = (a.unwrap(), b.unwrap());
            (a - b).abs() <= 1e-6 * a.abs().max(1.0)
        };
        let alloc = calc
            .edit(
                &Change::Alloc {
                    node,
                    attribute: None,
                    weapon_set: None,
                },
                None,
            )
            .unwrap();
        println!("alloc: {:?}", alloc.lines);
        assert_eq!(calc.passives(1, None).unwrap().used, Some(used + 1));
        let boss = calc
            .edit(
                &Change::Config {
                    var: "enemyIsBoss".into(),
                    value: Some(json!("Uber")),
                },
                None,
            )
            .unwrap();
        println!("boss: {:?}", boss.lines);
        let gem = calc
            .edit(
                &Change::Gem {
                    group: 1,
                    gem: 1,
                    level: Some(1),
                    quality: None,
                    enabled: None,
                },
                None,
            )
            .unwrap();
        assert!(gem.build.dps.unwrap() < boss.build.dps.unwrap(), "{gem:?}");
        assert!(!gem.lines.is_empty());
        let level = calc.edit(&Change::Level { level: 1 }, None).unwrap();
        assert!(level.build.life.unwrap() < gem.build.life.unwrap());
        let off = calc
            .edit(
                &Change::Unequip {
                    slot: "Gloves".into(),
                },
                None,
            )
            .unwrap();
        assert!(!off.lines.is_empty(), "{off:?}");
        let ring = "Item Class: Rings\nRarity: Rare\nGlyph Loop\nAmethyst Ring\n--------\n\
                    Item Level: 80\n--------\n+12% to Chaos Resistance (implicit)\n--------\n\
                    +80 to maximum Life\n+40% to Fire Resistance\n+20 to Dexterity";
        let on = calc
            .edit(
                &Change::Equip {
                    slot: "Ring 1".into(),
                    item: ring.into(),
                },
                None,
            )
            .unwrap();
        assert!(on.lines.iter().any(|l| l.text.contains("Life")), "{on:?}");
        assert_eq!(on.edits.undo, 6);
        assert!(on.edits.unsaved);
        // A wrong change is refused and leaves nothing to undo.
        assert!(calc.edit(&Change::Dealloc { node: 1 }, None).is_err());
        assert!(
            calc.edit(
                &Change::Config {
                    var: "enemyIsBoss".into(),
                    value: Some(json!("Nope"))
                },
                None
            )
            .is_err()
        );
        assert_eq!(calc.edits().undo, 6);

        // Loading the same file keeps the edits.
        let kept = calc.load(&build).unwrap().clone();
        assert_eq!(calc.edits().undo, 6, "{kept:?}");

        // Each undo lands on the numbers before its edit, across tabs.
        let before = [
            (off.build.dps, off.build.life),
            (level.build.dps, level.build.life),
            (gem.build.dps, gem.build.life),
            (boss.build.dps, boss.build.life),
            (alloc.build.dps, alloc.build.life),
            (start.dps, start.life),
        ];
        for (dps, life) in before {
            let u = calc.undo(None).unwrap();
            assert!(
                close(u.build.dps, dps) && close(u.build.life, life),
                "{u:?}"
            );
        }
        assert!(calc.undo(None).is_err());
        let back = calc.redo(None).unwrap();
        assert_eq!((back.edits.undo, back.edits.redo), (1, 5));
        assert!(close(back.build.dps, alloc.build.dps) && close(back.build.life, alloc.build.life));
        let again = back;

        // Saved: a backup of the file as it was, and the edits in the file.
        let backup = calc.save(false).unwrap();
        assert_eq!(
            std::fs::read(&backup).unwrap(),
            std::fs::read(&fixture).unwrap()
        );
        assert!(!calc.edits().unsaved);
        let mut fresh = Calc::start(&pob, cache.path()).unwrap();
        let reread = fresh.load(&build).unwrap().clone();
        assert!(close(reread.dps, again.build.dps) && close(reread.life, again.build.life));
        assert_eq!(fresh.passives(1, None).unwrap().used, Some(used + 1));

        // A file changed meanwhile isn't written over unless asked.
        calc.edit(&Change::Level { level: 50 }, None).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let theirs = std::fs::read_to_string(&build).unwrap() + "\n";
        std::fs::write(&build, &theirs).unwrap();
        let err = calc.save(false).unwrap_err().to_string();
        assert!(err.contains("was changed since it was loaded"), "{err}");
        assert_eq!(std::fs::read_to_string(&build).unwrap(), theirs);
        calc.save(true).unwrap();
        assert_ne!(std::fs::read_to_string(&build).unwrap(), theirs);
    }

    /// The real thing, on the app's own PoB copy (or `POE2_PRICER_POB_DIR`)
    /// and the newest build: run by hand (`cargo build`, then `--ignored`)
    /// where the app has run and has a build.
    #[test]
    #[ignore]
    fn the_apps_pob_answers_for_an_item() {
        let pob = resolve(&crate::paths::Paths::discover().unwrap().cache_dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, cache.path()).unwrap();
        let mut watched = crate::pob::Watched::default();
        watched.current("").unwrap();
        let path = watched.path().unwrap().to_owned();
        // A broken build first: an error, and the helper still works after.
        let broken = cache.path().join("broken.xml");
        std::fs::write(&broken, "<PathOfBuilding2><Build level=\"1\"").unwrap();
        let err = calc.load(&broken).map(|_| ()).unwrap_err();
        println!("broken build: {err:#}");
        assert!(calc.alive());
        // The same build in a folder whose name the ANSI code page can't
        // spell: read by the app and sent whole, so PoB loads it too.
        let odd = cache.path().join("Документы ビルド");
        std::fs::create_dir_all(&odd).unwrap();
        let copy = odd.join("build.xml");
        std::fs::copy(&path, &copy).unwrap();
        let from_odd = calc.load(&copy).unwrap().clone();
        let b = calc.load(&path).unwrap().clone();
        assert_eq!(from_odd, b, "the same build either way");
        println!("{b:?}");
        let ring = "Item Class: Rings\nRarity: Rare\nTest Coil\nRuby Ring\n--------\nItem Level: 80\n--------\n+25% to Fire Resistance (implicit)\n--------\n+80 to maximum Life\n+30% to Cold Resistance\n";
        let (slots, _) = calc.compare(ring, None).unwrap();
        println!("{slots:#?}");
        assert!(!slots.is_empty());
        // Another of the build's skills picked, then the build's own back.
        if let Some(other) = b.skills.iter().find(|s| Some(s.at) != b.main) {
            let (_, picked) = calc.compare(ring, Some(other.at)).unwrap();
            println!("for {}: {picked:?}", other.name);
            assert_eq!(picked.main, Some(other.at));
            assert_eq!(picked.main_name(), Some(other.name.as_str()));
            let (_, back) = calc.compare(ring, None).unwrap();
            assert_eq!(back.main, b.main);
            assert_eq!(back.dps, b.dps);
        }
    }

    /// The skill gem planner, with the app's PoB copy: run by hand like the
    /// tests above. The fixture build's main skill gets Brutality I; PoB
    /// says what it adds, tries other supports in its place and in a new
    /// socket (Brutality's family only in its place), and keeps nothing.
    #[test]
    #[ignore]
    fn the_installed_pob_plans_support_gems() {
        let pob = resolve(&crate::paths::Paths::discover().unwrap().cache_dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = cache.path().join("build.xml");
        let xml = include_str!("../../../../fixtures/pob/build.xml").replacen(
            "</Skill>",
            "\t<Gem nameSpec=\"Brutality I\" skillId=\"SupportBrutalityPlayer\" \
             gemId=\"Metadata/Items/Gems/SkillGemBrutalitySupport\" level=\"1\" quality=\"0\" \
             enabled=\"true\" count=\"1\"/>\n\t\t\t</Skill>",
            1,
        );
        std::fs::write(&build, xml).unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("calc")).unwrap();
        let before = calc.load(&build).unwrap().clone();
        let started = std::time::Instant::now();
        let info = calc.gems(None, None).unwrap();
        println!(
            "{} gems, {} supports, in {:.1}s; dps {:?}",
            info.candidates.len(),
            info.supports.len(),
            started.elapsed().as_secs_f64(),
            info.build.dps
        );
        let brutality = info
            .supports
            .iter()
            .find(|s| s.name == "Brutality I")
            .expect("Brutality I is the skill's support");
        println!("{brutality:?}");
        let without = brutality.without.as_ref().unwrap().dps_after.unwrap();
        assert!(without < before.dps.unwrap(), "Brutality adds damage");
        assert!(!info.candidates.is_empty());
        let new_socket = info.new_socket.unwrap();
        assert!(
            info.candidates
                .iter()
                .any(|c| c.tries.iter().any(|t| t.target == new_socket))
        );
        for c in info
            .candidates
            .iter()
            .filter(|c| c.family.as_deref() == Some("Brutality"))
        {
            assert!(
                c.tries.iter().all(|t| t.target == brutality.index),
                "{} only in Brutality's place: {:?}",
                c.name,
                c.tries.iter().map(|t| t.target).collect::<Vec<_>>()
            );
        }
        let top = pricer_core::gems::ranked(
            &info,
            &pricer_core::passives::RankBy::Damage,
            pricer_core::gems::Place::Best,
            Default::default(),
        );
        for (c, t) in top.iter().take(10) {
            println!(
                "{} {}: {:?}",
                c.name,
                info.place_text(t.target),
                info.changes(&t.outcome, &pricer_core::passives::RankBy::Damage)
            );
        }
        // Nothing was kept: the build's numbers are as they were.
        let again = calc.gems(None, None).unwrap();
        assert_eq!(again.build.dps, before.dps);
        assert_eq!(again.supports.len(), info.supports.len());
    }

    /// The item a price check sends PoB is taken at its own quality: an
    /// item copied in game that's already worn compares as no change
    /// (PoB's own paste raised a weapon with no Unique ID to 20%, so a
    /// worn 0% dagger read as an upgrade over itself). Run by hand like
    /// the test above.
    #[test]
    #[ignore]
    fn the_installed_pob_takes_an_item_at_its_own_quality() {
        let pob = resolve(&crate::paths::Paths::discover().unwrap().cache_dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        // The fixture's crossbow at 0% quality, with fixed rolls.
        // (A Windows checkout may have turned the lines to CRLF.)
        let fixture = include_str!("../../../../fixtures/pob/build.xml").replace("\r\n", "\n");
        let ranged = "{tags:physical_damage,damage,physical,attack}{enchant}{range:1}(15-25)% increased Physical Damage";
        let rolled = "Adds (20-30) to (40-60) Physical Damage";
        let quality = "Quality: 20\n";
        let range = "\t\t\t<ModRange range=\"1\" id=\"1\"/>\n";
        for part in [ranged, rolled, quality, range] {
            assert!(fixture.contains(part), "{part}");
        }
        let built = fixture
            .replace(ranged, "{enchant}25% increased Physical Damage")
            .replace(rolled, "Adds 25 to 50 Physical Damage")
            .replace(quality, "Quality: 0\n")
            .replace(range, "");
        let build = cache.path().join("build.xml");
        std::fs::write(&build, built).unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("calc")).unwrap();
        calc.load(&build).unwrap();
        // The same crossbow as text with no quality line, as the game
        // copies a 0% item (and no Unique ID).
        let worn = "Rarity: RARE\nStorm Core\nElegant Crossbow\nItem Level: 81\nSockets: S S\nRune: Greater Iron Rune\nRune: Greater Iron Rune\nLevelReq: 78\nImplicits: 3\n{enchant}{rune}36% increased Physical Damage\n{enchant}25% increased Physical Damage\n21% chance to Pierce an Enemy\n160% increased Physical Damage\nAdds 25 to 50 Physical Damage\n+6 to Level of all Attack Skills\n";
        let (slots, _) = calc.compare(worn, None).unwrap();
        println!("{slots:#?}");
        let weapon = slots.iter().find(|s| s.slot == "Weapon 1").unwrap();
        let (before, after) = (weapon.dps_before.unwrap(), weapon.dps_after.unwrap());
        assert!(before > 0.0, "{weapon:?}");
        assert!(
            (after - before).abs() < before * 1e-6,
            "the worn crossbow is no change: {before} -> {after}"
        );
    }

    /// PoB's own import code, with the app's PoB copy: run by hand like
    /// the test above. The hand-written character's ring replaces the
    /// fixture build's rings, and the build names the character.
    #[test]
    #[ignore]
    fn the_installed_pob_imports_a_character() {
        let pob = resolve(&crate::paths::Paths::discover().unwrap().cache_dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let build = cache.path().join("build.xml");
        std::fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/pob/build.xml"),
            &build,
        )
        .unwrap();
        let answer = include_str!("../../../../fixtures/pob/character.json");
        let character = pricer_core::account::read_character(answer).unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("calc")).unwrap();
        let imported = calc.import(&build, &character, false).unwrap();
        println!("{}\n{:?}", imported.status, imported.messages);
        let after = pricer_core::pob::read(&imported.xml).unwrap();
        let worn: Vec<String> = after
            .equipped()
            .into_iter()
            .map(|(s, i)| format!("{s}: {}", i.title()))
            .collect();
        println!("{worn:?}");
        assert!(
            worn.iter().any(|w| w == "Ring 1: Test Coil, Ruby Ring"),
            "{worn:?}"
        );
        assert!(
            !worn.iter().any(|w| w.contains("Doom Loop")),
            "the old gear is cleared: {worn:?}"
        );
        assert_eq!(
            after.character_hash.as_deref(),
            Some(pricer_net::account::character_hash("Fixture Shadow").as_str())
        );
        // The helper still answers for the imported build.
        assert!(calc.alive());
    }

    // ---- Audit (wrong-answer math): proofs run by hand against a clone of
    // PoB and the user's build: POE2_PRICER_POB_DIR=<clone>
    // POE2_PRICER_AUDIT_BUILD=<copy of the build> cargo test -p pricer-app
    // --bin poe2-pricer audit_ -- --ignored --nocapture

    fn audit_calc() -> (Calc, CalcBuild, tempfile::TempDir) {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let build = std::env::var("POE2_PRICER_AUDIT_BUILD")
            .expect("POE2_PRICER_AUDIT_BUILD: a copy of the build");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let mut calc = Calc::start(&pob, &cache.path().join("calc")).unwrap();
        let b = calc.load(Path::new(&build)).unwrap().clone();
        (calc, b, cache)
    }

    fn audit_rotation(steps: &[&str]) -> pricer_core::rotation::Rotation {
        pricer_core::rotation::Rotation {
            steps: steps
                .iter()
                .map(|s| pricer_core::rotation::Step::parse(s).unwrap())
                .collect(),
            ..Default::default()
        }
    }

    /// The gem planner's "Skill rotation DPS" ranking works out
    /// only the 12 gems `damage_promise` shortlists. Every gem's every
    /// place worked out over the same rotation: the best of them all must
    /// be among those the window ranks.
    #[test]
    #[ignore]
    fn audit_the_rotation_shortlist_keeps_the_best_gem() {
        use pricer_core::gems::{GemPlace, ROTATION_SHORTLIST};
        let (mut calc, b, _keep) = audit_calc();
        let skill = std::env::var("POE2_PRICER_AUDIT_SKILL").unwrap_or("Viper Strike".into());
        let main = b.skill_named(&skill);
        let at = main.unwrap();
        let mut info = calc.gems(main, Some(at.group)).unwrap();
        let rotation =
            audit_rotation(&["Shroud", "Viper Strike", "Viper Strike+x4", "Viper's Bite"]);
        let shortlist = info.rotation_shortlist(ROTATION_SHORTLIST);
        calc.rotate_gems(&mut info, main, &b, &rotation);
        let base = info.stat_base[pricer_core::gems::ROTATION_DPS];
        let mut all = Vec::new();
        // Every gem at the place the shortlist itself would try it (its
        // most promising), as the window's ranking would if it had no cut.
        for (rank, (ci, ti)) in info.rotation_shortlist(usize::MAX).into_iter().enumerate() {
            let c = &info.candidates[ci];
            if c.level_required
                .is_some_and(|l| l > info.level.unwrap_or(100))
            {
                continue;
            }
            let place = GemPlace {
                group: at.group,
                target: c.tries[ti].target,
                gem: c.name.clone(),
            };
            let w = calc
                .work_rotation_with(&b, &rotation, main, Some(&place))
                .unwrap();
            if let Some(r) = w.result {
                all.push((ci, ti, r.dps, rank));
            }
        }
        all.sort_by(|a, b| b.2.total_cmp(&a.2));
        println!("rotation DPS now {base:.1}");
        for (ci, ti, d, rank) in all.iter().take(15) {
            let c = &info.candidates[*ci];
            println!(
                "{:>7.1} ({:+.1}%) {} {} promise rank {} shortlisted={}",
                d,
                (d / base - 1.0) * 100.0,
                c.name,
                info.place_text(c.tries[*ti].target),
                rank + 1,
                shortlist.iter().any(|(x, _)| x == ci)
            );
        }
        let (best_c, _, best, _) = all[0];
        let listed: Vec<&str> = shortlist
            .iter()
            .map(|(c, _)| info.candidates[*c].name.as_str())
            .collect();
        println!("shortlist: {listed:?}");
        assert!(
            shortlist.iter().any(|(c, _)| *c == best_c),
            "the best gem over the rotation, {} ({best:.1} vs {base:.1} now), was never worked out: {listed:?}",
            info.candidates[best_c].name
        );
        // The ten best over the rotation are all worked out (Acute
        // Affliction, 9th, was left out with the shortlist at 12).
        let missed: Vec<&str> = all
            .iter()
            .take(10)
            .filter(|(c, ..)| !shortlist.iter().any(|(x, _)| x == c))
            .map(|(c, ..)| info.candidates[*c].name.as_str())
            .collect();
        assert!(
            missed.is_empty(),
            "among the ten best, never worked out: {missed:?}"
        );
    }

    /// The rotation sets Ambushing (and Necrotic Poison, by Viper's Bite)
    /// step by step itself; a step not Ambushing must not be worked out as
    /// Ambushing because the build's Configuration has "Are you Ambushing?"
    /// ticked (as an ambush build's sidebar would), nor every poison
    /// Necrotic because "Are your Poisons Necrotic (Viper's Bite)?" is.
    /// The same rotation must come to the same DPS either way.
    #[test]
    #[ignore]
    fn audit_the_rotation_doesnt_take_the_builds_ambushing_or_necrotic_setting() {
        let (mut calc, b, _keep) = audit_calc();
        let main = b.skill_named("Viper Strike");
        let rotation =
            audit_rotation(&["Shroud", "Viper Strike", "Viper Strike+x4", "Viper's Bite"]);
        let dps = |calc: &mut Calc| {
            let w = calc.work_rotation(&b, &rotation, main).unwrap();
            let r = w.result.unwrap();
            for s in &r.steps {
                println!(
                    "  {:<50} hit/use {:>8.1}  under {:?}",
                    s.label, s.hit, s.conditions
                );
            }
            r.dps
        };
        let plain = dps(&mut calc);
        println!("as saved: {plain:.1}");
        let mut failures = Vec::new();
        for var in ["conditionAmbushing", "necroticFromVipersBite"] {
            calc.edit(
                &pricer_core::pob::Change::Config {
                    var: var.into(),
                    value: Some(true.into()),
                },
                main,
            )
            .unwrap();
            let with = dps(&mut calc);
            println!(
                "{var} ticked: {with:.1} ({:+.1}%)",
                (with / plain - 1.0) * 100.0
            );
            if (with - plain).abs() > 1e-6 * plain {
                failures.push(format!("{var}: {plain:.1} -> {with:.1}"));
            }
            calc.edit(
                &pricer_core::pob::Change::Config {
                    var: var.into(),
                    value: None,
                },
                main,
            )
            .unwrap();
        }
        assert!(
            failures.is_empty(),
            "the build's setting changed the rotation: {failures:?}"
        );
    }

    /// Viper's Bite's serpent inflicts Necrotic Poison: no stack limit.
    /// PoB 0.27 handles that itself (its StacksMax is math.huge, so its
    /// StackPotential, stacks / max, is 0), and the rotation threw the
    /// serpent's poison away (Ches's long search, 2026-12-20: the serpent's
    /// ailment DPS 1,117 -> 0.12 on 0.27). On any PoB, the serpent's step
    /// must carry its poison. Run on PoB 0.27 or later, with Ches's build.
    #[test]
    #[ignore]
    fn audit_the_rotation_keeps_necrotic_poison_with_no_limit() {
        let (mut calc, b, _keep) = audit_calc();
        let main = b.skill_named("Viper Strike");
        let rotation =
            audit_rotation(&["Shroud", "Viper Strike", "Pestilent Volley", "Viper's Bite"]);
        let w = calc.work_rotation(&b, &rotation, main).unwrap();
        let r = w.result.unwrap();
        for s in &r.steps {
            println!(
                "  {:<40} hit {:>8.1} ailment {:>8.1}",
                s.label, s.hit_dps, s.ailment_dps
            );
        }
        // The serpent's own row (the bite's own hit carries next to no
        // poison on any PoB, by design).
        let bite = r
            .steps
            .iter()
            .find(|s| s.label.contains("its serpent"))
            .expect("a step for Viper's Bite's serpent");
        assert!(
            bite.ailment_dps > bite.hit_dps,
            "the serpent's poison is lost: {} ailment vs {} hit",
            bite.ailment_dps,
            bite.hit_dps
        );
    }

    /// The optimizer's answer is a list of edits, and its "after" numbers
    /// are what it says they make. Spending the build's spare points (the
    /// window's default) on the passive tree only, the edits put in the
    /// plan must come to the same damage and life the answer shows.
    #[test]
    #[ignore]
    fn audit_the_optimizers_passives_make_what_it_says() {
        use pricer_core::optimize::OptimizeRequest;
        let (mut calc, b, _keep) = audit_calc();
        let main = b.skill_named("Viper Strike");
        let facts = calc.optimize_facts(main).unwrap();
        let goal = std::env::var("POE2_PRICER_AUDIT_GOAL").unwrap_or("damage".into());
        let ask = OptimizeRequest {
            goal,
            gems: false,
            items: false,
            points: facts.spare_points.unwrap_or(0),
            ..OptimizeRequest::default()
        };
        let info = calc.optimize(&ask, main, &mut |_| {}).unwrap();
        for m in &info.moves {
            println!("{} {} {}", m.kind, m.text, m.gain);
        }
        let after = info.after.clone().unwrap();
        let mut last = None;
        for change in info.changes() {
            last = Some(calc.edit(&change, main).unwrap());
        }
        let planned = last.expect("some move").build;
        println!(
            "answer: dps {:?} life {:?} | edits make: dps {:?} life {:?}",
            after.dps, after.life, planned.dps, planned.life
        );
        let same = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() <= 1e-6 * a.abs().max(1.0),
            (a, b) => a == b,
        };
        assert!(
            same(after.dps, planned.dps) && same(after.life, planned.life),
            "the answer says dps {:?} life {:?}; its edits make dps {:?} life {:?}",
            after.dps,
            after.life,
            planned.dps,
            planned.life
        );
    }

    /// The gem planner says how each gem changes the group's own
    /// skill. Once another skill is "included in Full DPS" (PoB's Skills
    /// tab), the planner tells Viper Strike's gems by the build's Full DPS,
    /// which Viper Strike isn't part of: every gem reads +0% and its
    /// supports add nothing. Some gem must still change Viper Strike's
    /// damage, as it does with nothing in Full DPS.
    #[test]
    #[ignore]
    fn audit_the_gem_planner_tells_the_skills_own_damage_with_full_dps_on_elsewhere() {
        let (mut calc, b, _keep) = audit_calc();
        let vs = b.skill_named("Viper Strike").unwrap();
        let bite = b.skill_named("Viper's Bite").unwrap();
        let moved = |i: &pricer_core::gems::GemsInfo| {
            let base = i.build.dps.unwrap_or(0.0);
            i.candidates
                .iter()
                .flat_map(|c| &c.tries)
                .filter(|t| {
                    t.outcome
                        .dps_after
                        .is_some_and(|d| (d - base).abs() > 1e-6 * base)
                })
                .count()
        };
        let plain = calc.gems(Some(vs), Some(vs.group)).unwrap();
        println!(
            "as saved: {:?} {:?}, {} tries change it",
            plain.build.dps_stat,
            plain.build.dps,
            moved(&plain)
        );
        calc.edit(
            &pricer_core::pob::Change::Group {
                group: bite.group,
                enabled: None,
                full_dps: Some(true),
                label: None,
                weapon_sets: None,
            },
            Some(vs),
        )
        .unwrap();
        let full = calc.gems(Some(vs), Some(vs.group)).unwrap();
        println!(
            "Viper's Bite in Full DPS: {:?} {:?} for {:?}, {} tries change it",
            full.build.dps_stat,
            full.build.dps,
            full.build.skill,
            moved(&full)
        );
        assert!(
            moved(&full) > 0,
            "every gem reads +0% for Viper Strike once Viper's Bite is in Full DPS (told by {:?} = {:?})",
            full.build.dps_stat,
            full.build.dps
        );
    }
    /// Ches chose (2026-12-18) that an attack PoB shows by its average hit
    /// (Viper Strike) is told by damage per second, so attack speed counts:
    /// told per hit, Rapid Attacks II's place read -3.8% with it off
    /// (1,179 -> 1,135) though the hit DPS falls 15%. Now the skill's
    /// number is AttackDPS (hit DPS plus PoB's poison DPS) and turning
    /// Rapid Attacks II off costs more than 5% of it.
    #[test]
    #[ignore]
    fn an_attack_is_told_by_its_damage_per_second() {
        let (mut calc, b, _keep) = audit_calc();
        let vs = b.skill_named("Viper Strike").unwrap();
        let info = calc.gems(Some(vs), Some(vs.group)).unwrap();
        let base = info.build.dps.unwrap_or(0.0);
        let rapid = info
            .supports
            .iter()
            .find(|s| s.name == "Rapid Attacks II")
            .and_then(|s| s.without.as_ref())
            .and_then(|w| w.dps_after)
            .expect("Rapid Attacks II on Viper Strike, turned off");
        println!(
            "{:?} {base:.1}; Rapid Attacks II off: {rapid:.1} ({:+.1}%)",
            info.build.dps_stat,
            (rapid / base - 1.0) * 100.0
        );
        assert_eq!(info.build.dps_stat.as_deref(), Some("AttackDPS"));
        assert!(rapid < 0.95 * base, "{rapid} vs {base}");
    }
}
