//! Path of Building's own calculations: how an item would change the
//! build's DPS, life and defences, as PoB's item tooltip says it.
//!
//! The installed PoB (PoE2) is run without its window in a helper process,
//! `poe2-pricer pob-calc`: [`host`] loads PoB's own LuaJIT (`lua51.dll`)
//! and runs [`DRIVER`], which starts PoB as its headless mode does and
//! answers JSON lines. [`Calc`] starts the helper and asks it things. A
//! separate process, so nothing PoB does can stop the overlay. Nothing of
//! PoB is shipped: when PoB updates itself, its numbers here do too.
//!
//! The driver keeps PoB to our cache folder: its settings live there (the
//! user's own `Settings.xml`, which holds PoB's sign-in, is never read),
//! it may write and remove files only there, and the network library is
//! never loaded.

use std::collections::VecDeque;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, anyhow, bail};
use pricer_core::gems::GemsInfo;
use pricer_core::passives::PassivesInfo;
use pricer_core::pob::{CalcAnswer, CalcBuild, CalcSlot, SkillAt};
use pricer_core::trader::{Score, SearchOptions, TraderInfo};
use serde_json::{Value, json};

/// The driver run with PoB's LuaJIT.
pub const DRIVER: &str = include_str!("driver.lua");

/// The usual install folder: `%APPDATA%\Path of Building Community (PoE2)`.
pub fn default_dir() -> Option<PathBuf> {
    let roaming = directories::BaseDirs::new()?.config_dir().to_owned();
    Some(roaming.join("Path of Building Community (PoE2)"))
}

/// The PoB install the setting names (empty: the usual one), checked.
pub fn find(setting: &str) -> Result<PathBuf> {
    let dir = if setting.trim().is_empty() {
        default_dir().context("no AppData folder")?
    } else {
        // Absolute: the helper starts in it, and PoB loads from it.
        std::path::absolute(setting.trim())
            .with_context(|| format!("the PoB install {}", setting.trim()))?
    };
    if !dir.join("Launch.lua").is_file() || !dir.join("lua51.dll").is_file() {
        bail!(
            "no Path of Building (PoE2) install at {} (Launch.lua and lua51.dll)",
            dir.display()
        );
    }
    // A fresh install updates itself (online) on its first start: let PoB
    // do that itself, once.
    if dir.join("first.run").exists() {
        bail!("Path of Building hasn't finished installing: start it once");
    }
    Ok(dir)
}

type State = *mut c_void;
type NewState = unsafe extern "C" fn() -> State;
type OpenLibs = unsafe extern "C" fn(State);
type LoadBuffer = unsafe extern "C" fn(State, *const c_char, usize, *const c_char) -> c_int;
type PCall = unsafe extern "C" fn(State, c_int, c_int, c_int) -> c_int;
type ToLString = unsafe extern "C" fn(State, c_int, *mut usize) -> *const c_char;
type Close = unsafe extern "C" fn(State);

/// `poe2-pricer pob-calc`: runs [`DRIVER`] with the LuaJIT of the PoB
/// install at `dir`, in that folder, until standard input ends.
pub fn host(dir: &Path) -> Result<()> {
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
    };
    use windows::core::{PCSTR, PCWSTR};

    std::env::set_current_dir(dir).with_context(|| format!("entering {}", dir.display()))?;
    // PoB's DLLs are loaded from copies of ours: a loaded DLL can't be
    // written, and PoB's updater retries writing each updated file until it
    // can, so it would hang while this helper runs.
    let calc_dir = std::env::var_os("POE2_PRICER_CALC_DIR")
        .map(PathBuf::from)
        .context("POE2_PRICER_CALC_DIR is not set")?;
    let native = native_copies(dir, &calc_dir.join("native"))?;
    let load = |path: &Path| {
        let wide: Vec<u16> = path.as_os_str().encode_wide_nul();
        // SAFETY: a valid, nul-terminated path; the altered search path
        // finds the DLL's own dependencies (lua51.dll) beside it.
        unsafe { LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH) }
    };
    let lib = load(&native.join("lua51.dll")).context("loading Path of Building's lua51.dll")?;
    // The native modules the driver asks for by bare name (and zlib, which
    // lzip asks for so): loaded now, so that name finds these copies
    // already in memory, not PoB's files.
    for name in &NATIVE_FILES[1..] {
        let copy = native.join(name);
        if copy.is_file()
            && let Err(e) = load(&copy)
        {
            eprintln!("poe2-pricer: loading the copy of {name}: {e}");
        }
    }
    macro_rules! sym {
        ($name:literal, $t:ty) => {{
            // SAFETY: a nul-terminated name; the symbol is LuaJIT's C API
            // function of that name, whose signature `$t` is (Lua 5.1).
            let f = unsafe { GetProcAddress(lib, PCSTR(concat!($name, "\0").as_ptr())) }
                .ok_or_else(|| anyhow!("lua51.dll has no {}", $name))?;
            // SAFETY: as above: the C function's signature.
            unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $t>(f) }
        }};
    }
    let new_state = sym!("luaL_newstate", NewState);
    let open_libs = sym!("luaL_openlibs", OpenLibs);
    let load_buffer = sym!("luaL_loadbuffer", LoadBuffer);
    let pcall = sym!("lua_pcall", PCall);
    let to_string = sym!("lua_tolstring", ToLString);
    let close = sym!("lua_close", Close);

    // SAFETY: LuaJIT's C API used as documented: one state, used on this
    // thread only, closed at the end; strings read while on the stack.
    unsafe {
        let l = new_state();
        if l.is_null() {
            bail!("LuaJIT couldn't make a state");
        }
        open_libs(l);
        let error = |l: State| {
            let p = to_string(l, -1, std::ptr::null_mut());
            if p.is_null() {
                "an error without a message".to_owned()
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        };
        let name = c"=poe2-pricer-driver";
        let result = if load_buffer(l, DRIVER.as_ptr().cast(), DRIVER.len(), name.as_ptr()) != 0 {
            Err(anyhow!("the driver doesn't load: {}", error(l)))
        } else if pcall(l, 0, 0, 0) != 0 {
            Err(anyhow!("the driver stopped: {}", error(l)))
        } else {
            Ok(())
        };
        close(l);
        result
    }
}

/// PoB's DLLs the helper loads: LuaJIT first, then zlib (lzip's own
/// dependency, found by name once loaded), then the native modules PoB's
/// calculations use.
const NATIVE_FILES: [&str; 4] = ["lua51.dll", "z.dll", "lua-utf8.dll", "lzip.dll"];

/// Copies of PoB's [`NATIVE_FILES`] under `root`, in a folder named for the
/// originals' sizes and times: a PoB update gets new copies, and a copy
/// another helper has loaded is never written over. Older folders go when
/// nothing holds them.
fn native_copies(pob_dir: &Path, root: &Path) -> Result<PathBuf> {
    let stamp: Vec<String> = NATIVE_FILES
        .iter()
        .filter_map(|name| {
            let meta = std::fs::metadata(pob_dir.join(name)).ok()?;
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            Some(format!("{}-{modified}", meta.len()))
        })
        .collect();
    let name = stamp.join("_");
    let dir = root.join(&name);
    for file in NATIVE_FILES {
        let (from, to) = (pob_dir.join(file), dir.join(file));
        if !from.is_file() || to.is_file() {
            continue;
        }
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        // Whole or not at all: another helper may start meanwhile.
        let part = dir.join(format!("{file}.{}.part", std::process::id()));
        std::fs::copy(&from, &part).with_context(|| format!("copying {}", from.display()))?;
        if let Err(e) = std::fs::rename(&part, &to) {
            let _ = std::fs::remove_file(&part);
            if !to.is_file() {
                return Err(e).with_context(|| format!("copying {}", from.display()));
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(root) {
        for old in entries.flatten().filter(|e| e.file_name() != name.as_str()) {
            // Fails while another helper has its copies loaded: kept then.
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    Ok(dir)
}

trait WideNul {
    fn encode_wide_nul(&self) -> Vec<u16>;
}

impl WideNul for std::ffi::OsStr {
    fn encode_wide_nul(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain([0]).collect()
    }
}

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
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A running helper.
pub struct Calc {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    /// PoB's last few printed lines: why it stopped, if it did.
    printed: Arc<Mutex<VecDeque<String>>>,
    /// Stopped by us (a late answer): not to be used again.
    stopped: bool,
    /// The install it runs (the setting as given, to tell a change).
    pub install: String,
    /// The build loaded, by file and modified time.
    loaded: Option<(PathBuf, SystemTime)>,
    pub build: Option<CalcBuild>,
}

impl Calc {
    /// Starts the helper with the PoB install at `pob_dir`, PoB's settings
    /// kept in `calc_dir`, and waits until PoB has started.
    pub fn start(pob_dir: &Path, calc_dir: &Path) -> Result<Calc> {
        std::fs::create_dir_all(calc_dir)
            .with_context(|| format!("creating {}", calc_dir.display()))?;
        let calc_dir = std::fs::canonicalize(calc_dir).unwrap_or_else(|_| calc_dir.to_owned());
        let exe = helper_exe()?;
        let mut child = Command::new(exe)
            .arg("pob-calc")
            .arg("--pob-dir")
            .arg(pob_dir)
            .current_dir(pob_dir)
            .env("POE2_PRICER_CALC_DIR", plain(&calc_dir))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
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
                // Its output closed: it is ending, or must be made to.
                let deadline = std::time::Instant::now() + Duration::from_secs(2);
                while matches!(self.child.try_wait(), Ok(None))
                    && std::time::Instant::now() < deadline
                {
                    std::thread::sleep(Duration::from_millis(50));
                }
                let _ = self.child.kill();
                let status = self.child.wait().ok();
                self.stopped = true;
                // The reader may still hold the last lines for a moment.
                std::thread::sleep(Duration::from_millis(100));
                let printed = self
                    .printed
                    .lock()
                    .map(|p| p.iter().cloned().collect::<Vec<_>>().join("\n"))
                    .unwrap_or_default();
                let status = status.map(|s| s.to_string()).unwrap_or_default();
                if printed.is_empty() {
                    bail!("the helper stopped ({status})");
                }
                bail!("the helper stopped ({status}): {printed}");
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

    fn ask(&mut self, request: Value, timeout: Duration) -> Result<Value> {
        let mut line = request.to_string();
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|()| self.stdin.flush())
            .context("the helper isn't listening")?;
        self.answer(timeout)
    }

    /// Loads the build file, unless it's the one loaded and unchanged.
    pub fn load(&mut self, path: &Path) -> Result<&CalcBuild> {
        // PoB runs in its own folder: a relative path would mean another file.
        let path =
            &std::path::absolute(path).with_context(|| format!("the build {}", path.display()))?;
        let modified = std::fs::metadata(path)
            .and_then(|m| m.modified())
            .with_context(|| format!("reading {}", path.display()))?;
        let current = self
            .loaded
            .as_ref()
            .is_some_and(|(p, t)| p == path && *t == modified);
        if !current || self.build.is_none() {
            self.loaded = None;
            let name = path.file_stem().map(|s| s.to_string_lossy().into_owned());
            // Read here and sent whole: LuaJIT would open the path in the
            // ANSI code page, which can't name a folder like "Документы".
            let xml = std::fs::read_to_string(path)
                .with_context(|| format!("reading {}", path.display()))?;
            let v = self.ask(
                json!({ "op": "load", "path": plain(path), "xml": xml, "name": name }),
                LOAD_TIMEOUT,
            )?;
            self.build = Some(serde_json::from_value(v).context("PoB's build answer")?);
            self.loaded = Some((path.to_owned(), modified));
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
        self.loaded = None;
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
    pub fn trader(&mut self, main: Option<SkillAt>) -> Result<TraderInfo> {
        let mut request = json!({ "op": "trader" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, COMPARE_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's Trader answer")
    }

    /// PoB's weighted search for `slot` ("Find best"): each mod the slot can
    /// roll weighted by what PoB says it adds, one at a time.
    pub fn trade_query(
        &mut self,
        slot: &str,
        options: &SearchOptions,
        main: Option<SkillAt>,
    ) -> Result<Value> {
        let mut request = options.query_request(slot);
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, QUERY_TIMEOUT)?;
        let query = v.get("query").cloned().context("PoB made no search")?;
        Ok(query)
    }

    /// PoB's score for each listing (its item text) in `slot`, in order.
    pub fn trade_score(
        &mut self,
        slot: &str,
        items: &[String],
        options: &SearchOptions,
        main: Option<SkillAt>,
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
        let v = self.ask(request, SCORE_TIMEOUT)?;
        let scores: Vec<Score> =
            serde_json::from_value(v["scores"].clone()).context("PoB's scores")?;
        Ok(scores)
    }

    /// The passives within `depth` points of the build's tree, and what
    /// each (with the passives on the way) gives, by PoB's calculation for
    /// the skill `main`. Nothing is allocated.
    pub fn passives(&mut self, depth: u32, main: Option<SkillAt>) -> Result<PassivesInfo> {
        let mut request = json!({ "op": "passives", "depth": depth });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, PASSIVES_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's passives answer")
    }

    /// The skill gem planner's numbers: the skill `main`'s supports, what
    /// each adds, and every support gem that can support it, tried in
    /// each support's place and in a new socket. Nothing is kept.
    pub fn gems(&mut self, main: Option<SkillAt>) -> Result<GemsInfo> {
        let mut request = json!({ "op": "gems" });
        if let Some(at) = main {
            request["main"] = json!(at);
        }
        let v = self.ask(request, GEMS_TIMEOUT)?;
        serde_json::from_value(v).context("PoB's support gems answer")
    }

    /// PoB's "Import Item": the build at `path` with `item` (PoB's text)
    /// added and worn in `slot`. The build's new text, for the caller to
    /// save; the build loaded is then PoB's in-memory copy.
    pub fn trade_equip(&mut self, path: &Path, slot: &str, item: &str) -> Result<String> {
        self.load(path)?;
        self.loaded = None;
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
    pub pob_dir: String,
    pub calc_dir: PathBuf,
    pub build: PathBuf,
    pub item: Option<String>,
    /// The skill PoB's numbers are for, by name (`pob_skill`); empty, or
    /// one the build doesn't have: the build's own main skill.
    pub skill: String,
    /// A Trader's job instead of an item's (its id has [`TRADER`] set).
    pub trader: Option<TraderAsk>,
}

/// A failed start is tried again only after this long (or for another
/// install folder), never in a loop.
const RETRY_AFTER: Duration = Duration::from_secs(120);

/// The helper, run on a thread of its own for the overlay: the newest job
/// waiting is done (older ones a newer panel replaced are dropped), and
/// each answer is sent back with its panel's id.
pub struct Service {
    jobs: std::sync::mpsc::Sender<Job>,
    pub answers: Receiver<(u64, Result<CalcAnswer, String>)>,
    /// The Trader's answers, by its job's id.
    pub trader_answers: Receiver<(u64, Result<TraderAnswer, String>)>,
}

impl Service {
    /// `wake` is called after each answer (to repaint the panel).
    pub fn new(wake: impl Fn() + Send + 'static) -> Service {
        let (jobs, rx) = channel::<Job>();
        let (tx, answers) = channel();
        let (trader_tx, trader_answers) = channel();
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
                            find(&job.pob_dir).and_then(|dir| Calc::start(&dir, &job.calc_dir))
                        };
                        if let Some(ask) = &job.trader {
                            let result = run_trader(&mut calc, &mut memo, &job, ask, &start);
                            if let Err(e) = &result {
                                tracing::warn!(error = %e, ask = ask.what(), "Path of Building's calculation");
                            }
                            if trader_tx.send((job.id, result)).is_err() {
                                return;
                            }
                            wake();
                            continue;
                        }
                        let result = run(&mut calc, &mut memo, &job, &|job: &Job| {
                            find(&job.pob_dir).and_then(|dir| Calc::start(&dir, &job.calc_dir))
                        });
                        if let Err(e) = &result {
                            tracing::warn!(error = %e, "Path of Building's calculation");
                        }
                        if job.item.is_some() {
                            if tx.send((job.id, result)).is_err() {
                                return;
                            }
                            wake();
                        }
                    }
                }
            })
            .expect("starting the pob-calc thread");
        Service {
            jobs,
            answers,
            trader_answers,
        }
    }

    pub fn ask(&self, job: Job) {
        let _ = self.jobs.send(job);
    }
}

/// The jobs waiting, each asker's newest only (an older one a newer panel
/// or craft replaced is dropped), in the order they were asked.
fn newest_of_each(jobs: Vec<Job>) -> Vec<Job> {
    let mut kept: Vec<Job> = Vec::new();
    for job in jobs {
        if job.id & TRADER == 0 {
            kept.retain(|k| k.id & TRADER != 0 || k.id & CRAFT != job.id & CRAFT);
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
        TraderAsk::Info => c.trader(main).map(TraderAnswer::Info),
        TraderAsk::Query { slot, options } => {
            c.trade_query(slot, options, main).map(TraderAnswer::Query)
        }
        TraderAsk::Score {
            slot,
            items,
            options,
        } => c
            .trade_score(slot, items, options, main)
            .map(TraderAnswer::Scores),
        TraderAsk::Passives { depth } => c.passives(*depth, main).map(TraderAnswer::Passives),
        TraderAsk::Gems => c.gems(main).map(TraderAnswer::Gems),
        TraderAsk::Equip { slot, item } => equip(c, &job.build, &job.calc_dir, slot, item)
            .map(|backup| TraderAnswer::Equipped { backup }),
    };
    if answer.is_err() && !c.alive() {
        *calc = None;
    }
    answer.map_err(|e| format!("{e:#}"))
}

/// PoB's "Import Item", saved: the build file replaced whole, its old text
/// kept in the cache. Refused when PoB saved the file meanwhile.
fn equip(c: &mut Calc, build: &Path, calc_dir: &Path, slot: &str, item: &str) -> Result<PathBuf> {
    let before =
        std::fs::read_to_string(build).with_context(|| format!("reading {}", build.display()))?;
    let modified = std::fs::metadata(build).and_then(|m| m.modified()).ok();
    let xml = c.trade_equip(build, slot, item)?;
    if std::fs::metadata(build).and_then(|m| m.modified()).ok() != modified {
        bail!("{} was saved meanwhile; try again", build.display());
    }
    let backup = crate::pob_import::keep_backup(&calc_dir.join("backups"), build, &before)?;
    crate::pob_import::write_replacing(build, &xml)?;
    Ok(backup)
}

/// What the Trader asks the helper.
#[derive(Debug, Clone)]
pub enum TraderAsk {
    /// The build's slots and the stats a search can weigh.
    Info,
    /// PoB's weighted search for a slot.
    Query {
        slot: String,
        options: SearchOptions,
    },
    /// PoB's scores for listings in a slot.
    Score {
        slot: String,
        items: Vec<String>,
        options: SearchOptions,
    },
    /// A listing put in the build, and the build saved.
    Equip { slot: String, item: String },
    /// The passives within this many points, and what each gives (the
    /// Next passives window's).
    Passives { depth: u32 },
    /// The skill gem planner's numbers (the Support gems window's).
    Gems,
}

impl TraderAsk {
    /// Which window asked, for the log.
    pub fn what(&self) -> &'static str {
        match self {
            TraderAsk::Passives { .. } => "Next passives",
            TraderAsk::Gems => "Support gems",
            _ => "Trader",
        }
    }
}

#[derive(Debug, Clone)]
pub enum TraderAnswer {
    Info(TraderInfo),
    Query(Value),
    Scores(Vec<Score>),
    Passives(PassivesInfo),
    Gems(GemsInfo),
    /// Saved; the build's old text kept here.
    Equipped {
        backup: PathBuf,
    },
}

/// Starts the helper if needed and loads the job's build: its facts.
fn prepare(
    calc: &mut Option<Calc>,
    memo: &mut Memo,
    job: &Job,
    start: &dyn Fn(&Job) -> Result<Calc>,
) -> Result<CalcBuild, String> {
    let modified = std::fs::metadata(&job.build)
        .and_then(|m| m.modified())
        .ok();
    if let (Some((path, at, install, e)), Some(t)) = (memo.bad_build.as_ref(), modified)
        && *path == job.build
        && *at == t
        && *install == job.pob_dir
    {
        return Err(e.clone());
    }
    let failed = &mut memo.failed_start;
    // The install setting changed: the old helper gives way.
    if calc.as_ref().is_some_and(|c| c.install != job.pob_dir) {
        *calc = None;
    }
    if !calc.as_mut().is_some_and(Calc::alive) {
        *calc = None;
        if let Some((dir, at, e)) = failed.as_ref()
            && *dir == job.pob_dir
            && at.elapsed() < RETRY_AFTER
        {
            return Err(e.clone());
        }
        let started = start(job);
        match started {
            Ok(mut c) => {
                c.install = job.pob_dir.clone();
                tracing::info!("Path of Building's calculations are ready");
                *calc = Some(c);
                *failed = None;
            }
            Err(e) => {
                let e = format!("{e:#}");
                *failed = Some((job.pob_dir.clone(), std::time::Instant::now(), e.clone()));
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
                    memo.bad_build = Some((job.build.clone(), t, job.pob_dir.clone(), e.clone()));
                }
            }
            return Err(e);
        }
    };
    Ok(build)
}

/// Puts the helper in a job that ends with this program: the job's handle
/// is ours alone and closes when we exit, killing what's in it.
fn bind_to_us(child: &Child) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::AssignProcessToJobObject;
    let job = our_job().context("no job object")?;
    // SAFETY: both handles are valid: the job's is kept for the program's
    // life, the child's is owned by `child` for the duration of the call.
    unsafe { AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())) }
        .context("assigning the helper to the job")
}

/// The program's one kill-on-close job, made on first use.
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
    job.map(|j| HANDLE(j as *mut c_void))
}

/// The program to run as the helper: this one (its `pob-calc` mode). A
/// test binary isn't the program: tests use the one built beside it
/// (`cargo build` first).
fn helper_exe() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("finding poe2-pricer.exe")?;
    if cfg!(test) {
        let built = exe
            .parent()
            .and_then(Path::parent)
            .map(|d| d.join("poe2-pricer.exe"))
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

    #[test]
    fn the_panels_and_the_crafts_newest_jobs_are_both_kept() {
        let job = |id| Job {
            id,
            pob_dir: String::new(),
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
    fn an_install_needs_its_files_and_a_finished_first_run() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().to_str().unwrap();
        assert!(
            find(d)
                .unwrap_err()
                .to_string()
                .contains("no Path of Building")
        );
        std::fs::write(dir.path().join("Launch.lua"), "").unwrap();
        std::fs::write(dir.path().join("lua51.dll"), "").unwrap();
        assert_eq!(find(d).unwrap(), dir.path());
        std::fs::write(dir.path().join("first.run"), "").unwrap();
        assert!(find(d).unwrap_err().to_string().contains("start it once"));
    }

    fn job(id: u64, dir: &Path, item: bool) -> Job {
        Job {
            id,
            pob_dir: dir.to_string_lossy().into_owned(),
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
        let mut child = Command::new("cmd")
            .args(["/c", "exit 0"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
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
            Ok(dead_helper(Path::new(&job.pob_dir)))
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
        service.ask(job(7, none.path(), true));
        let (id, answer) = service
            .answers
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert_eq!(id, 7);
        assert!(answer.unwrap_err().contains("no Path of Building"));
        assert!(wake_rx.recv_timeout(Duration::from_secs(5)).is_ok());
        // A warm-up (no item) sends nothing back.
        service.ask(job(9, none.path(), false));
        assert!(
            service
                .answers
                .recv_timeout(Duration::from_millis(300))
                .is_err()
        );
    }

    #[test]
    fn pobs_dlls_are_copied_once_and_again_after_an_update() {
        let pob = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let root = root.path().join("native");
        for name in NATIVE_FILES {
            std::fs::write(pob.path().join(name), name).unwrap();
        }
        let first = native_copies(pob.path(), &root).unwrap();
        for name in NATIVE_FILES {
            assert_eq!(std::fs::read_to_string(first.join(name)).unwrap(), name);
        }
        assert_eq!(native_copies(pob.path(), &root).unwrap(), first, "kept");

        // PoB updated lua51.dll: new copies in a folder of their own, and the
        // old folder goes (nothing holds it here).
        std::fs::write(pob.path().join("lua51.dll"), "lua51.dll, newer").unwrap();
        let second = native_copies(pob.path(), &root).unwrap();
        assert_ne!(second, first);
        assert_eq!(
            std::fs::read_to_string(second.join("lua51.dll")).unwrap(),
            "lua51.dll, newer"
        );
        assert!(!first.exists());
        // No part-copies left.
        let left: Vec<_> = std::fs::read_dir(&second).unwrap().flatten().collect();
        assert_eq!(left.len(), NATIVE_FILES.len(), "{left:?}");
    }

    /// The real thing, with the installed PoB and its newest build: run by
    /// hand (`cargo build`, then `--ignored`), with PoB installed and a
    /// build saved.
    #[test]
    #[ignore]
    fn the_installed_pob_answers_for_an_item() {
        let pob = find("").unwrap();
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

    /// The skill gem planner, with the installed PoB: run by hand like the
    /// tests above. The fixture build's main skill gets Brutality I; PoB
    /// says what it adds, tries other supports in its place and in a new
    /// socket (Brutality's family only in its place), and keeps nothing.
    #[test]
    #[ignore]
    fn the_installed_pob_plans_support_gems() {
        let pob = find("").unwrap();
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
        let info = calc.gems(None).unwrap();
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
        let again = calc.gems(None).unwrap();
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
        let pob = find("").unwrap();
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

    /// PoB's own import code, with the installed PoB: run by hand like
    /// the test above. The hand-written character's ring replaces the
    /// fixture build's rings, and the build names the character.
    #[test]
    #[ignore]
    fn the_installed_pob_imports_a_character() {
        let pob = find("").unwrap();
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
}
