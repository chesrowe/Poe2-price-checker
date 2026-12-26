//! `poe2-pricer long-search`: the long searches seen, stopped, paused,
//! resumed and started again from the command line (Ches, 2026-12-26: so
//! that Claude can look after a search left running while Ches is at work).
//!
//! Nothing here holds a search: what it says is read from the searches'
//! files, and what it asks goes through the same files the optimizer window
//! uses (long_search.rs), so it doesn't matter who started one. Each ask
//! waits until the search's own file shows it done. An agent that reads
//! "asked to stop" and goes on would start the next search beside one
//! still ending.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use pricer_core::long_search::{LongState, Status};
use serde_json::{Value, json};

use crate::long_search::{ask_pause, ask_stop, now, resume, runs, stage_label, states};
use crate::long_start::{self, process_there};

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum What {
    Status,
    Stop,
    Pause,
    Resume,
    Continue,
    Restart,
}

pub struct Request {
    pub config_file: PathBuf,
    pub cache_dir: PathBuf,
    pub what: What,
    pub search: Option<String>,
    pub fresh: bool,
    pub workers: Option<u32>,
    pub wait: Duration,
    pub json: bool,
}

type Kept = (PathBuf, LongState);

pub fn run(req: &Request) -> Result<()> {
    ensure!(
        !req.fresh || req.what == What::Restart,
        "--fresh is for restart"
    );
    ensure!(
        req.workers.is_none() || matches!(req.what, What::Continue | What::Restart),
        "--workers is for continue and restart"
    );
    let list = states(&req.cache_dir);
    if req.what == What::Status {
        let shown = match &req.search {
            Some(id) => vec![by_id(&list, id)?.clone()],
            None => list,
        };
        show(req, None, &shown);
        return Ok(());
    }
    let (mut file, state) = pick(&list, req.what, req.search.as_deref(), now())?.clone();
    let mut done = match req.what {
        What::Status => unreachable!("answered above"),
        What::Stop => {
            stop(&file, &state, req.wait)?;
            "stopped; what it found is kept".to_owned()
        }
        What::Pause => {
            ensure!(
                state.takes_pause,
                "this search was started by an older version, which can't pause; restart it \
                 once (it goes on from where it was), or stop it"
            );
            ask_pause(&file)?;
            wait_for(&file, req.wait, "pause", &|s| s.on_hold)?;
            "paused until it's resumed (its memory is kept; stop gives that back)".to_owned()
        }
        What::Resume => {
            resume(&file)?;
            wait_for(&file, req.wait, "resume", &|s| !s.on_hold)?;
            // The workers let go one after another, within seconds: still
            // held after that, it's for the game.
            let going = |s: &LongState| s.status != Status::Paused;
            if wait_for(&file, Duration::from_secs(12), "go on", &going).is_err() {
                "resumed; it now waits for the game to leave the front".to_owned()
            } else {
                "resumed".to_owned()
            }
        }
        What::Continue => go_on(req, &mut file, &state)?,
        What::Restart => {
            if runs(&state, now()) {
                stop(&file, &state, req.wait)?;
            }
            // As it is now it has stopped: it may have found more meanwhile.
            let state = crate::long_search::read(&file).unwrap_or_else(|| state.clone());
            if req.fresh {
                // Moved, not deleted: days of finds, and nobody at the PC
                // to be asked. (Not .json: that would be a search.)
                let before = file.with_extension("before");
                std::fs::rename(&file, &before)
                    .with_context(|| format!("moving {} aside", file.display()))?;
                match go_on(req, &mut file, &state) {
                    Ok(done) => format!("{done}; the old finds are in {}", before.display()),
                    Err(e) => {
                        // Nothing took its place: the search is back as it was.
                        if !file.exists() {
                            // (`file` is only renamed by a start that worked.)
                            let _ = std::fs::rename(&before, &file);
                        }
                        return Err(e);
                    }
                }
            } else {
                go_on(req, &mut file, &state)?
            }
        }
    };
    let after = crate::long_search::read(&file);
    let after: Vec<Kept> = after.into_iter().map(|s| (file.clone(), s)).collect();
    if unsaved_plan(&req.cache_dir, &state)
        && matches!(req.what, What::Continue | What::Restart | What::Resume)
    {
        done += "; the build has a plan open that isn't saved, and it searches with that";
    }
    show(req, Some(&done), &after);
    Ok(())
}

fn show(req: &Request, done: Option<&str>, list: &[Kept]) {
    let at = now();
    if req.json {
        let searches: Vec<Value> = list
            .iter()
            .map(|(file, s)| about(&req.cache_dir, file, s, at))
            .collect();
        let mut out = json!({ "searches": searches });
        if let Some(done) = done {
            out["done"] = done.into();
        }
        println!("{out:#}");
        return;
    }
    if let Some(done) = done {
        println!("{done}");
    }
    if list.is_empty() && done.is_none() {
        println!("no long search yet (start one with: poe2-pricer optimize --long)");
    }
    for (file, s) in list {
        println!("\n[{}]", id_of(file));
        crate::long_search::print_state(s, at);
    }
}

/// How a search is named here: its file's name.
fn id_of(file: &Path) -> String {
    file.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn by_id<'a>(list: &'a [Kept], id: &str) -> Result<&'a Kept> {
    let found: Vec<&Kept> = list
        .iter()
        .filter(|(f, _)| id_of(f).starts_with(id))
        .collect();
    match found[..] {
        [one] => Ok(one),
        _ => bail!(
            "{} searches have an id starting with {id:?}:{}",
            found.len(),
            names(if found.is_empty() {
                list.iter().collect()
            } else {
                found
            })
        ),
    }
}

fn names(list: Vec<&Kept>) -> String {
    let at = now();
    list.iter()
        .map(|(f, s)| {
            format!(
                "\n  {}  {} ({}, {})",
                id_of(f),
                s.goal_label,
                state_word(s, at),
                s.build
            )
        })
        .collect()
}

/// The search asked about: `id`'s, else the only one it can mean. Never a
/// guess between two running, and never a second one started beside one
/// running unless it's named.
fn pick<'a>(list: &'a [Kept], what: What, id: Option<&str>, at: u64) -> Result<&'a Kept> {
    let running: Vec<&Kept> = list.iter().filter(|(_, s)| runs(s, at)).collect();
    let one = match (id, what) {
        (Some(id), _) => by_id(list, id)?,
        (None, What::Continue) => {
            ensure!(
                running.is_empty(),
                "a long search is running already; name the one to continue beside it with \
                 --search:{}",
                names(list.iter().collect())
            );
            list.first().context("no long search to continue")?
        }
        (None, _) => match running[..] {
            [one] => one,
            [] if what == What::Restart => list.first().context("no long search to restart")?,
            [] => bail!(
                "no long search is running{}",
                if list.is_empty() {
                    String::new()
                } else {
                    format!("; kept:{}", names(list.iter().collect()))
                }
            ),
            _ => bail!(
                "{} are running; name one with --search:{}",
                running.len(),
                names(running)
            ),
        },
    };
    let going = runs(&one.1, at);
    match what {
        What::Continue => ensure!(!going, "it's running already (restart stops it first)"),
        What::Stop | What::Pause | What::Resume => ensure!(
            going,
            "it isn't running ({}); continue starts it again",
            state_word(&one.1, at)
        ),
        What::Status | What::Restart => {}
    }
    Ok(one)
}

/// Looks at a running search's file until `is` holds, and says so when the
/// search ends or the time is up first.
fn wait_for(
    file: &Path,
    wait: Duration,
    what: &str,
    is: &dyn Fn(&LongState) -> bool,
) -> Result<LongState> {
    let began = Instant::now();
    loop {
        // (None: caught while it was being replaced.)
        if let Some(s) = crate::long_search::read(file) {
            if is(&s) {
                return Ok(s);
            }
            ensure!(
                runs(&s, now()),
                "it ended before it could {what}: {}",
                ended_text(file, &s)
            );
        }
        ensure!(
            began.elapsed() < wait,
            "asked it to {what}, but it hasn't after {} s; it does at its next step (look at \
             status again)",
            wait.as_secs()
        );
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Stops a running search, and waits for its program to be gone too: it
/// writes its last word just before it ends.
fn stop(file: &Path, state: &LongState, wait: Duration) -> Result<()> {
    ask_stop(file)?;
    let began = Instant::now();
    let there = || state.pid.is_some_and(process_there);
    loop {
        let ended = crate::long_search::read(file).is_none_or(|s| !runs(&s, now()));
        if ended && !there() {
            return Ok(());
        }
        ensure!(
            began.elapsed() < wait,
            "asked it to stop, but it hasn't after {} s; it does at its next step (look at \
             status again)",
            wait.as_secs()
        );
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Starts a search again with its own set-up, and waits until it says it's
/// going: PoB takes a while to load, and may say no. `file` is where it's
/// kept from then on (one from before set-ups named their skill gets a
/// name of its own when it starts from nothing).
fn go_on(req: &Request, file: &mut PathBuf, state: &LongState) -> Result<String> {
    // A dead search's program can leave this behind, and `run` only clears
    // it once PoB has loaded.
    let _ = std::fs::remove_file(crate::long_search::stop_path(file));
    let options = long_start::Options {
        // Before the number was kept: as many as had begun. One may only
        // mean the others were still waiting for its first answer.
        workers: req.workers.or(state.worker_count).or_else(|| {
            u32::try_from(state.workers.len())
                .ok()
                .filter(|n| *n > 1 && state.focus.is_none())
        }),
        no_pause: state.never_pauses,
    };
    let started = long_start::start(
        &req.config_file,
        &req.cache_dir,
        Path::new(&state.build),
        &state.ask,
        &options,
    )?;
    let began = Instant::now();
    loop {
        if crate::long_search::read(&started.state)
            .is_some_and(|s| s.pid == Some(started.pid) && runs(&s, now()))
        {
            break;
        }
        ensure!(
            process_there(started.pid),
            "it ended as it started: {}",
            log_tail(&started.state).join("\n")
        );
        ensure!(
            began.elapsed() < req.wait,
            "started (process {}), but it hasn't said it's going after {} s (look at status \
             again)",
            started.pid,
            req.wait.as_secs()
        );
        std::thread::sleep(Duration::from_millis(250));
    }
    file.clone_from(&started.state);
    Ok(format!(
        "running (process {}){}",
        started.pid,
        if started.on_its_own {
            ", on its own: it goes on when whatever started it closes"
        } else {
            ", but it will END when the program that started it closes: press Stop and Continue \
             on it in the optimizer window to avoid that"
        }
    ))
}

/// Whether the build has a plan open that isn't saved: a search works on
/// the plan then, which the optimizer window doesn't let one start on.
fn unsaved_plan(cache_dir: &Path, state: &LongState) -> bool {
    let build = Path::new(&state.build);
    crate::long_search::build_hash(cache_dir, build) != crate::long_search::saved_hash(build)
}

/// Where a search stands, in one word. `died`: its file says it's running
/// and its program is gone (the PC restarted, it was killed).
fn state_word(s: &LongState, at: u64) -> &'static str {
    match s.status {
        Status::Stopped => "stopped",
        Status::Failed => "failed",
        _ if !runs(s, at) => "died",
        Status::Paused => "paused",
        Status::Running => "running",
    }
}

/// Why a search that isn't running ended.
fn ended_text(file: &Path, s: &LongState) -> String {
    match (&s.error, s.status) {
        (Some(e), Status::Failed) => e.clone(),
        (_, Status::Stopped) => "it was stopped".into(),
        _ => format!(
            "its program is gone. The end of its log:\n{}",
            log_tail(file).join("\n")
        ),
    }
}

/// The last lines a search's program printed.
fn log_tail(file: &Path) -> Vec<String> {
    let text = std::fs::read(file.with_extension("log")).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(5)..]
        .iter()
        .map(|l| (*l).to_owned())
        .collect()
}

/// A search for an agent: what it needs to say how it's going and whether
/// something is wrong with it. (The finds themselves are in `file`.)
fn about(cache_dir: &Path, file: &Path, s: &LongState, at: u64) -> Value {
    let going = runs(s, at);
    let hash = crate::long_search::build_hash(cache_dir, Path::new(&s.build));
    let steps = pricer_core::steps::long_steps(&s.ask);
    let mut out = json!({
        "id": id_of(file),
        "file": file,
        "state": state_word(s, at),
        "build": s.build,
        "goal": s.goal_label,
        "skill": s.ask.skill,
        "heard_from_seconds_ago": at.saturating_sub(s.heartbeat),
        "started_seconds_ago": at.saturating_sub(s.started),
        "searched_seconds": s.seconds.round(),
        "calculations": s.tried(),
        "finds": s.top.len(),
        // The optimizer's own answer counts too: finds are only what beats it.
        "best_gain": s.best().or(s.seed.as_ref().map(|f| f.score)).and_then(|b| s.gain_text(b)),
        "last_new_best_seconds_ago": s.top.first().map(|f| at.saturating_sub(f.found_at)),
        "finds_to_try_again": s.retry.len(),
        "workers": s.workers.values().map(|w| json!({
            "doing": stage_label(w.doing()),
            "progress": w.progress(),
        })).collect::<Vec<_>>(),
        // None: the build's file is gone.
        "build_changed_since": hash.as_ref().map(|h| *h != s.build_hash),
        "unsaved_plan": unsaved_plan(cache_dir, s),
    });
    if let Some(step) = s.step() {
        out["step"] = pricer_core::steps::line(&steps, step).into();
    }
    if let Some(focus) = &s.focus {
        out["kept_to"] = focus.as_str().into();
    }
    if going {
        out["pid"] = s.pid.into();
        out["can_pause"] = s.takes_pause.into();
        out["trouble"] = s.trouble.clone().into();
        if s.status == Status::Paused {
            out["paused_for"] = if s.on_hold { "resume" } else { "the game" }.into();
        }
    } else if s.status != Status::Stopped {
        out["error"] = s.error.clone().into();
        out["log_tail"] = log_tail(file).into();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use pricer_core::optimize::OptimizeRequest;

    /// A search heard from just now, its program this test's own (running)
    /// or one that can't be.
    fn kept(id: &str, status: Status, there: bool) -> Kept {
        let mut s = LongState::new("b.xml".into(), "h".into(), OptimizeRequest::default(), 1);
        s.status = status;
        s.heartbeat = now();
        s.pid = Some(if there {
            std::process::id()
        } else {
            u32::MAX - 3
        });
        (PathBuf::from(format!("{id}.json")), s)
    }

    /// A program killed a moment ago reads as died at once, not as running
    /// for the five minutes its last word is believed.
    #[test]
    fn a_killed_search_is_told_from_a_running_one() {
        let word = |status, there| state_word(&kept("a", status, there).1, now());
        assert_eq!(word(Status::Running, true), "running");
        assert_eq!(word(Status::Paused, true), "paused");
        assert_eq!(word(Status::Running, false), "died");
        assert_eq!(word(Status::Paused, false), "died");
        assert_eq!(word(Status::Stopped, false), "stopped");
    }

    #[test]
    fn the_search_meant_is_picked_or_asked_for() {
        let at = now();
        let id = |list: &[Kept], what, id| pick(list, what, id, at).map(|k| id_of(&k.0));
        let running = kept("aa1", Status::Running, true);
        let other = kept("ab2", Status::Running, true);
        let dead = kept("bb3", Status::Running, false);
        let stopped = kept("cc4", Status::Stopped, false);

        let list = [dead.clone(), running.clone(), stopped.clone()];
        assert_eq!(id(&list, What::Stop, None).unwrap(), "aa1");
        assert_eq!(id(&list, What::Restart, None).unwrap(), "aa1");
        // Not a second one by accident; named, it may be.
        assert!(id(&list, What::Continue, None).is_err());
        assert_eq!(id(&list, What::Continue, Some("bb")).unwrap(), "bb3");
        assert!(id(&list, What::Continue, Some("aa1")).is_err());
        assert!(id(&list, What::Pause, Some("cc4")).is_err());
        assert!(id(&list, What::Stop, Some("zz")).is_err());

        // None running: the one heard from last, dead or stopped.
        let list = [dead, stopped];
        assert_eq!(id(&list, What::Continue, None).unwrap(), "bb3");
        assert_eq!(id(&list, What::Restart, None).unwrap(), "bb3");
        assert!(id(&list, What::Stop, None).is_err());

        // Two running: asked which.
        let list = [running, other];
        let e = id(&list, What::Stop, None).unwrap_err().to_string();
        assert!(e.contains("aa1") && e.contains("ab2"), "{e}");
        assert!(id(&list, What::Stop, Some("a")).is_err());
        assert_eq!(id(&list, What::Stop, Some("ab")).unwrap(), "ab2");
        assert!(id(&[], What::Restart, None).is_err());
    }

    /// The whole of it on a real search, as an agent at the PC uses it:
    /// each ask is its own program, and what `continue` starts outlives it.
    #[test]
    #[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
    fn a_search_is_steered_from_the_command_line() {
        let dir = tempfile::tempdir().unwrap();
        // A space, as in Windows' own user folders.
        let cache = dir.path().join("a cache");
        let build = dir.path().join("build.xml");
        std::fs::write(&build, include_str!("../../../fixtures/pob/build.xml")).unwrap();
        // Passives alone: they need no prices.
        let ask = OptimizeRequest {
            gems: false,
            items: false,
            rares: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            respec: 3,
            // Named, as the window's are: the search's file is named by it.
            skill: Some("Fragmentation Rounds".into()),
            ..OptimizeRequest::default()
        };
        let config = dir.path().join("config.toml");
        let options = long_start::Options {
            workers: Some(2),
            no_pause: true,
        };
        let first = long_start::start(&config, &cache, &build, &ask, &options).unwrap();
        // Whatever fails below, no search is left behind.
        struct Ended(PathBuf);
        impl Drop for Ended {
            fn drop(&mut self) {
                // Waited for: with its folder gone, it would never see it.
                if let Some(s) = crate::long_search::read(&self.0) {
                    let _ = stop(&self.0, &s, Duration::from_secs(60));
                }
            }
        }
        let _ended = Ended(first.state.clone());
        let tell = |args: &[&str]| -> Result<Value, String> {
            let out = std::process::Command::new(crate::pob_calc::helper_exe().unwrap())
                .arg("--config")
                .arg(&config)
                .arg("--cache-dir")
                .arg(&cache)
                .args(["long-search", "--json"])
                .args(args)
                .output()
                .unwrap();
            if out.status.success() {
                let v: Value = serde_json::from_slice(&out.stdout).unwrap();
                // (None until the first one's PoB has loaded.)
                Ok(v["searches"].get(0).cloned().unwrap_or_default())
            } else {
                Err(String::from_utf8_lossy(&out.stderr).into_owned())
            }
        };
        let until = |what: &str, is: &dyn Fn(&Value) -> bool| {
            let began = Instant::now();
            loop {
                let s = tell(&["status"]).unwrap();
                if is(&s) {
                    return s;
                }
                assert!(began.elapsed() < Duration::from_secs(240), "{what}: {s:#}");
                std::thread::sleep(Duration::from_millis(500));
            }
        };
        let counted = |s: &Value| s["calculations"].as_u64().unwrap_or(0);
        let s = until("it works", &|s| counted(s) > 0);
        assert_eq!(s["state"], "running");
        assert!(tell(&["continue"]).unwrap_err().contains("running already"));

        // Held, nothing is worked out; let go, it goes on.
        let s = tell(&["pause"]).unwrap();
        assert_eq!(
            (&s["state"], &s["paused_for"]),
            (&json!("paused"), &json!("resume"))
        );
        // (The other worker holds at its own next tick, seconds later; a
        // working one is heard from every 10.)
        std::thread::sleep(Duration::from_secs(12));
        let s = tell(&["status"]).unwrap();
        std::thread::sleep(Duration::from_secs(12));
        assert_eq!(counted(&tell(&["status"]).unwrap()), counted(&s));
        assert_eq!(tell(&["resume"]).unwrap()["state"], "running");
        let s = until("it goes on", &|now| counted(now) > counted(&s));

        // Stopped and continued, by as many workers and from where it was.
        let had = counted(&tell(&["stop"]).unwrap());
        assert!(had >= counted(&s));
        assert!(
            tell(&["pause"])
                .unwrap_err()
                .contains("no long search is running")
        );
        let s = tell(&["continue"]).unwrap();
        assert_eq!(s["state"], "running");
        assert!(counted(&s) >= had);
        let log = std::fs::read_to_string(first.state.with_extension("log")).unwrap();
        assert!(log.contains("going on from where it was"), "{log}");
        assert!(!log.contains("different number of workers"), "{log}");

        // Killed: told as dead at once, and started again.
        let pid = s["pid"].as_u64().unwrap().to_string();
        let killed = if cfg!(windows) {
            std::process::Command::new("taskkill")
                .args(["/F", "/PID", &pid])
                .status()
        } else {
            std::process::Command::new("kill")
                .args(["-9", &pid])
                .status()
        };
        assert!(killed.unwrap().success());
        let s = until("told as dead", &|s| s["state"] != "running");
        assert_eq!(s["state"], "died");
        assert_ne!(s["log_tail"], json!([]));
        let s = tell(&["continue"]).unwrap();
        assert_eq!(s["state"], "running");

        // Restarted, it's another program; from nothing, the old is kept.
        let again = tell(&["restart"]).unwrap();
        assert_ne!(again["pid"], s["pid"]);
        assert!(counted(&again) >= had);
        let fresh = tell(&["restart", "--fresh"]).unwrap();
        assert_eq!(fresh["state"], "running");
        assert!(counted(&fresh) < had);
        assert!(first.state.with_extension("before").exists());
        assert_eq!(tell(&["stop"]).unwrap()["state"], "stopped");
    }
}
