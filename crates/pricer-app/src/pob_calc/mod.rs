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

use std::ffi::{CStr, c_char, c_int, c_void};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, anyhow, bail};
use pricer_core::pob::{CalcAnswer, CalcBuild, CalcSlot};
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
        PathBuf::from(setting.trim())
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
    let dll: Vec<u16> = dir.join("lua51.dll").as_os_str().encode_wide_nul();
    // SAFETY: a valid, nul-terminated path; the altered search path finds
    // the DLL's own dependencies beside it.
    let lib = unsafe { LoadLibraryExW(PCWSTR(dll.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH) }
        .context("loading Path of Building's lua51.dll")?;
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

/// Don't open a console window for the helper.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A running helper.
pub struct Calc {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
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
        let stdin = child.stdin.take().context("no helper stdin")?;
        let stdout = child.stdout.take().context("no helper stdout")?;
        let stderr = child.stderr.take().context("no helper stderr")?;
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        // What PoB prints, in our log.
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                tracing::debug!(target: "pob", "{line}");
            }
        });
        let mut calc = Calc {
            child,
            stdin,
            lines,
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
                let _ = self.child.kill();
                bail!("no answer within {}s", timeout.as_secs());
            }
            Err(RecvTimeoutError::Disconnected) => {
                let status = self.child.wait().ok();
                bail!("the helper stopped ({status:?}); its log is at debug level");
            }
        };
        let v: Value = serde_json::from_str(&line)
            .with_context(|| format!("not an answer: {}", short(&line)))?;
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
            let v = self.ask(
                json!({ "op": "load", "path": plain(path), "name": name }),
                LOAD_TIMEOUT,
            )?;
            self.build = Some(serde_json::from_value(v).context("PoB's build answer")?);
            self.loaded = Some((path.to_owned(), modified));
        }
        self.build.as_ref().context("no build")
    }

    /// What equipping the item (the game's copy text) gives in each slot it
    /// can go in, by PoB's calculation.
    pub fn compare(&mut self, item_text: &str) -> Result<Vec<CalcSlot>> {
        let v = self.ask(
            json!({ "op": "compare", "item": item_text }),
            COMPARE_TIMEOUT,
        )?;
        serde_json::from_value(v["slots"].clone()).context("PoB's item answer")
    }

    /// Whether the helper still runs.
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Calc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One thing for the helper to do: load the build, and answer for the item
/// (none: only get PoB started and the build loaded, ahead of a check).
pub struct Job {
    /// The panel asking (its check id).
    pub id: u64,
    pub pob_dir: String,
    pub calc_dir: PathBuf,
    pub build: PathBuf,
    pub item: Option<String>,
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
}

impl Service {
    /// `wake` is called after each answer (to repaint the panel).
    pub fn new(wake: impl Fn() + Send + 'static) -> Service {
        let (jobs, rx) = channel::<Job>();
        let (tx, answers) = channel();
        std::thread::Builder::new()
            .name("pob-calc".into())
            .spawn(move || {
                let mut calc: Option<Calc> = None;
                let mut failed: Option<(String, std::time::Instant, String)> = None;
                while let Ok(mut job) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        job = newer;
                    }
                    let result = run(&mut calc, &mut failed, &job);
                    if let Err(e) = &result {
                        tracing::warn!(error = %e, "Path of Building's calculation");
                    }
                    if job.item.is_some() {
                        if tx.send((job.id, result)).is_err() {
                            break;
                        }
                        wake();
                    }
                }
            })
            .expect("starting the pob-calc thread");
        Service { jobs, answers }
    }

    pub fn ask(&self, job: Job) {
        let _ = self.jobs.send(job);
    }
}

fn run(
    calc: &mut Option<Calc>,
    failed: &mut Option<(String, std::time::Instant, String)>,
    job: &Job,
) -> Result<CalcAnswer, String> {
    if !calc.as_mut().is_some_and(Calc::alive) {
        *calc = None;
        if let Some((dir, at, e)) = failed.as_ref()
            && *dir == job.pob_dir
            && at.elapsed() < RETRY_AFTER
        {
            return Err(e.clone());
        }
        let started = find(&job.pob_dir).and_then(|dir| Calc::start(&dir, &job.calc_dir));
        match started {
            Ok(c) => {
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
    let answer = (|| {
        let build = c.load(&job.build)?.clone();
        let slots = match &job.item {
            Some(item) => c.compare(item)?,
            None => Vec::new(),
        };
        anyhow::Ok(CalcAnswer { build, slots })
    })();
    let dead = answer.is_err() && !c.alive();
    if dead {
        *calc = None;
    }
    answer.map_err(|e| format!("{e:#}"))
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
    s.strip_prefix(r"\\?\").unwrap_or(&s).replace('\\', "/")
}

fn short(s: &str) -> String {
    s.chars().take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_reach_lua_plainly() {
        assert_eq!(
            plain(Path::new(r"\\?\C:\Users\x\cache\pob-calc")),
            "C:/Users/x/cache/pob-calc"
        );
        assert_eq!(plain(Path::new(r"D:\a b\c.xml")), "D:/a b/c.xml");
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

    #[test]
    fn no_install_fails_fast_and_is_not_tried_again_at_once() {
        let (wake_tx, wake_rx) = channel();
        let service = Service::new(move || {
            let _ = wake_tx.send(());
        });
        let none = tempfile::tempdir().unwrap();
        let job = |id| Job {
            id,
            pob_dir: none.path().to_string_lossy().into_owned(),
            calc_dir: none.path().join("calc"),
            build: none.path().join("b.xml"),
            item: Some("Rarity: Rare".to_owned()),
        };
        service.ask(job(7));
        let (id, answer) = service
            .answers
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert_eq!(id, 7);
        assert!(answer.unwrap_err().contains("no Path of Building"));
        assert!(wake_rx.recv_timeout(Duration::from_secs(5)).is_ok());
        // The failure is remembered, not tried again in a loop.
        service.ask(job(8));
        let (id, answer) = service
            .answers
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert_eq!(id, 8);
        assert!(answer.is_err());
        // A warm-up (no item) sends nothing back.
        service.ask(Job {
            item: None,
            ..job(9)
        });
        assert!(
            service
                .answers
                .recv_timeout(Duration::from_millis(300))
                .is_err()
        );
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
        let b = calc.load(&path).unwrap().clone();
        println!("{b:?}");
        let ring = "Item Class: Rings\nRarity: Rare\nTest Coil\nRuby Ring\n--------\nItem Level: 80\n--------\n+25% to Fire Resistance (implicit)\n--------\n+80 to maximum Life\n+30% to Cold Resistance\n";
        let slots = calc.compare(ring).unwrap();
        println!("{slots:#?}");
        assert!(!slots.is_empty());
    }
}
