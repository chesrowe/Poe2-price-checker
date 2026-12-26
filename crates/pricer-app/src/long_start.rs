//! Starting a long search as a program of its own, from the optimizer
//! window or from the command line (`long-search`): headless, below normal
//! priority, running from its own copy of the program, and apart from
//! whatever started it, so it outlives the overlay, an update, and the
//! Claude app when Claude is what asked for it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use pricer_core::optimize::OptimizeRequest;

/// How a search is started, past its set-up.
#[derive(Default)]
pub struct Options {
    /// Workers (none: as many as it was started with before, else the
    /// default). Another number starts its stages again.
    pub workers: Option<u32>,
    /// Go on with the game in front, whatever the config says.
    pub no_pause: bool,
}

/// A search just started. It may still fail: PoB takes some seconds to load.
#[cfg_attr(windows, allow(dead_code))]
pub struct Started {
    /// Where its state will be (or is, when it goes on with one).
    pub state: PathBuf,
    pub pid: u32,
    /// It goes on when the program that started this one ends. False only
    /// on Windows, when neither way out of that program's job worked.
    pub on_its_own: bool,
}

/// Starts `poe2-pricer optimize --long` on `build` with the set-up `ask`,
/// written beside its state for it to read. Its output goes to a log
/// there; the last run's is kept as `.old.log`, as it says why that one
/// ended.
pub fn start(
    config_file: &Path,
    cache_dir: &Path,
    build: &Path,
    ask: &OptimizeRequest,
    options: &Options,
) -> Result<Started> {
    let state = crate::long_search::state_path(cache_dir, build, ask);
    let dir = state.parent().context("no folder for the long search")?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let ask_file = state.with_extension("ask.json");
    std::fs::write(&ask_file, serde_json::to_string_pretty(ask)?)
        .with_context(|| format!("writing {}", ask_file.display()))?;
    let log = state.with_extension("log");
    let _ = std::fs::rename(&log, state.with_extension("old.log"));
    let workers = options
        .workers
        .or_else(|| crate::long_search::read(&state)?.worker_count);
    let mut args: Vec<std::ffi::OsString> = vec![
        "--config".into(),
        config_file.into(),
        "--cache-dir".into(),
        cache_dir.into(),
        "optimize".into(),
        "--file".into(),
        build.into(),
        "--long".into(),
        "--ask-file".into(),
        ask_file.into(),
    ];
    if let Some(n) = workers {
        args.extend(["--workers".into(), n.to_string().into()]);
    }
    if options.no_pause {
        args.push("--no-pause".into());
    }
    let exe = long_search_exe(cache_dir)?;
    let (pid, on_its_own) = apart(&exe, &args, &log)?;
    Ok(Started {
        state,
        pid,
        on_its_own,
    })
}

/// The search's command, its output to `log`.
fn command(exe: &Path, args: &[std::ffi::OsString], log: &Path) -> Result<Command> {
    let log = std::fs::File::create(log).context("creating the long search's log")?;
    let mut command = Command::new(exe);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    Ok(command)
}

/// Starts the search apart from this program: its process, and whether it
/// really goes on without us.
#[cfg(not(windows))]
fn apart(exe: &Path, args: &[std::ffi::OsString], log: &Path) -> Result<(u32, bool)> {
    use std::os::unix::process::CommandExt;
    // A group of its own: a Ctrl+C in the terminal isn't for it.
    let child = command(exe, args, log)?
        .process_group(0)
        .spawn()
        .context("starting poe2-pricer optimize --long")?;
    Ok((child.id(), true))
}

/// Starts the search apart from this program: its process, and whether it
/// really goes on without us.
///
/// Windows ends every process of a job when the job is closed, whatever
/// it was started as, and the Claude app keeps what it runs in one: a
/// search started from there died with it (found 2026-12-26). So, in a job:
/// started out of it, where the job allows that, else by Windows itself
/// (WMI), whose processes were never in it.
#[cfg(windows)]
fn apart(exe: &Path, args: &[std::ffi::OsString], log: &Path) -> Result<(u32, bool)> {
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::{
        BELOW_NORMAL_PRIORITY_CLASS, CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, DETACHED_PROCESS,
        GetCurrentProcess,
    };
    // Windows hands a new process every handle of ours marked inheritable,
    // whatever its own stdio: the overlay's stdout and stderr (a pipe, when
    // something such as harness_mock.py reads them) went to the long search
    // too, and whoever waited for that pipe to close waited on a search
    // that runs for days (found on Ches's PC). Nothing we start needs them:
    // the helpers get pipes of their own.
    keep_our_stdio_to_ourselves();
    let flags = (CREATE_NO_WINDOW | DETACHED_PROCESS | BELOW_NORMAL_PRIORITY_CLASS).0;
    // SAFETY: the pseudo-handle of this process, always valid.
    let ours = in_a_job(unsafe { GetCurrentProcess() });
    if ours {
        let mut out = command(exe, args, log)?;
        out.creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB.0);
        if let Ok(mut child) = out.spawn() {
            if !in_a_job(HANDLE(child.as_raw_handle())) {
                return Ok((child.id(), true));
            }
            // Out of the inner job, still in one around it.
            let _ = child.kill();
            let _ = child.wait();
        }
        match by_windows(exe, args, log) {
            Ok(pid) => return Ok((pid, true)),
            Err(e) => tracing::warn!(
                error = format!("{e:#}"),
                "starting the long search through Windows"
            ),
        }
    }
    let child = command(exe, args, log)?
        .creation_flags(flags)
        .spawn()
        .context("starting poe2-pricer optimize --long")?;
    Ok((child.id(), !ours))
}

/// Whether a process belongs to a job (one that can't be asked counts as
/// in one: the careful answer).
#[cfg(windows)]
fn in_a_job(process: windows::Win32::Foundation::HANDLE) -> bool {
    let mut inside = windows::core::BOOL(1);
    // SAFETY: a valid process handle, no job named (any will do), and a
    // BOOL to write the answer to.
    let _ = unsafe {
        windows::Win32::System::JobObjects::IsProcessInJob(process, None, &raw mut inside)
    };
    inside.as_bool()
}

/// Has Windows start the search (WMI's `Win32_Process.Create`), with this
/// program's environment, which it wouldn't have otherwise. It can't be
/// handed a log to write to, so it opens the one named itself (`--log`).
/// PowerShell asks, rather than us through COM: every Windows has it, and
/// this is a way out used once a start, not worth COM's hundred lines.
#[cfg(windows)]
fn by_windows(exe: &Path, args: &[std::ffi::OsString], log: &Path) -> Result<u32> {
    use std::os::windows::process::CommandExt;
    const LINE: &str = "POE2_PRICER_START_LINE";
    const SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
        $line = $env:POE2_PRICER_START_LINE; Remove-Item Env:POE2_PRICER_START_LINE; \
        $vars = [string[]]([Environment]::GetEnvironmentVariables().GetEnumerator() | \
            ForEach-Object { \"$($_.Key)=$($_.Value)\" }); \
        $how = New-CimInstance -CimClass (Get-CimClass Win32_ProcessStartup) -ClientOnly \
            -Property @{ ShowWindow = [uint16]0; CreateFlags = [uint32]8; \
                PriorityClass = [uint32]16384; EnvironmentVariables = $vars }; \
        $r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create \
            -Arguments @{ CommandLine = $line; ProcessStartupInformation = $how }; \
        if ($r.ReturnValue -ne 0) { throw \"Win32_Process.Create: $($r.ReturnValue)\" }; \
        $r.ProcessId";
    let line = std::iter::once(exe.as_os_str())
        .chain(args.iter().map(AsRef::as_ref))
        .chain(["--log".as_ref(), log.as_os_str()])
        .map(|a| quoted(&a.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ");
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env(LINE, line)
        .stdin(Stdio::null())
        .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
        .output()
        .context("running PowerShell")?;
    let said = String::from_utf8_lossy(&out.stdout);
    said.trim().parse().with_context(|| {
        format!(
            "Windows didn't start it: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )
    })
}

/// An argument as Windows programs read it from their command line:
/// quoted, the backslashes before a quote doubled (a folder given with its
/// last `\` would else swallow the closing one).
#[cfg_attr(not(windows), allow(dead_code))]
fn quoted(arg: &str) -> String {
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in arg.chars() {
        if c == '"' {
            out.push_str(&"\\".repeat(slashes + 1));
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
        out.push(c);
    }
    out.push_str(&"\\".repeat(slashes));
    out.push('"');
    out
}

/// `--log`: what this program prints goes to `log` from here on (see
/// [`by_windows`]; std asks for the handle at each write).
#[cfg(windows)]
pub fn print_to(log: &Path) -> Result<()> {
    use std::os::windows::io::IntoRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Console::{STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};
    let file = std::fs::File::create(log).with_context(|| format!("creating {}", log.display()))?;
    let copy = file.try_clone()?;
    // SAFETY: two open files of ours, never closed after this (their
    // handles are given away).
    unsafe {
        SetStdHandle(STD_OUTPUT_HANDLE, HANDLE(file.into_raw_handle()))?;
        SetStdHandle(STD_ERROR_HANDLE, HANDLE(copy.into_raw_handle()))?;
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn print_to(_log: &Path) -> Result<()> {
    anyhow::bail!("--log is for Windows")
}

/// Whether the process a search named as its own is still there, and is
/// this program: after a restart of the PC its number may be anyone's.
#[cfg(windows)]
pub fn process_there(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, STILL_ACTIVE};
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    // SAFETY: the handle opened is checked, used while open and closed
    // once; the name is written within the buffer's length.
    unsafe {
        let process = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(p) => p,
            // There, but not ours to look at: believed.
            Err(e) => return e.code() == ERROR_ACCESS_DENIED.to_hresult(),
        };
        let mut code = 0;
        // (An ended process can still be opened while anyone holds it.)
        let going = GetExitCodeProcess(process, &raw mut code).is_ok()
            && code == STILL_ACTIVE.0.cast_unsigned();
        let mut name = [0u16; 1024];
        let mut len = name.len() as u32;
        let named = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(name.as_mut_ptr()),
            &raw mut len,
        );
        let _ = CloseHandle(process);
        going
            && (named.is_err()
                || is_ours(Path::new(&String::from_utf16_lossy(&name[..len as usize]))))
    }
}

/// Whether the process a search named as its own is still there, and is
/// this program: after a restart of the PC its number may be anyone's.
#[cfg(not(windows))]
pub fn process_there(pid: u32) -> bool {
    // (No `exe` to read for one that ended and wasn't waited for.)
    std::fs::read_link(format!("/proc/{pid}/exe")).is_ok_and(|exe| is_ours(&exe))
}

/// Named as this program is: `poe2-pricer`, a long search's copy with its
/// version, or the tests' own (`poe2_pricer-<hash>`).
fn is_ours(exe: &Path) -> bool {
    exe.file_name().is_some_and(|n| {
        n.to_string_lossy()
            .to_lowercase()
            .replace('_', "-")
            .starts_with("poe2-pricer")
    })
}

/// The program a long search runs from: a copy of this one, kept in the
/// long searches' folder (`bin/poe2-pricer-<version>.exe`), not the
/// overlay's own file. Ches (2026-12-19): an update stopped his
/// optimizer, and a long search must run on through the overlay's
/// self-updates and restarts. The overlay's own exe is renamed and
/// replaced by an update (and its old file deleted at the next one), and
/// the search starts helpers from its own program again every 12 hours
/// and when the build changes; its own copy is never touched by an
/// update. Copies of other versions are deleted when nothing runs them
/// (Windows refuses to delete a running program, which keeps those).
fn long_search_exe(cache_dir: &std::path::Path) -> anyhow::Result<std::path::PathBuf> {
    use anyhow::Context;
    let ours = crate::pob_calc::helper_exe()?;
    let bin = crate::long_search::dir(cache_dir).join("bin");
    std::fs::create_dir_all(&bin).with_context(|| format!("creating {}", bin.display()))?;
    let name = format!(
        "poe2-pricer-{}{}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::EXE_SUFFIX
    );
    let copy = bin.join(&name);
    // (Elsewhere a running program's file can be deleted, and it couldn't
    // start its helpers any more.)
    if cfg!(windows)
        && let Ok(list) = std::fs::read_dir(&bin)
    {
        for entry in list.flatten() {
            if entry.file_name().to_string_lossy() != name {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    // The same size as ours: copied whole (a copy cut short by a crash
    // would be the wrong size and is made again).
    let same = |a: &std::path::Path, b: &std::path::Path| matches!((std::fs::metadata(a), std::fs::metadata(b)), (Ok(x), Ok(y)) if x.len() == y.len());
    if !same(&ours, &copy) {
        // Written beside, then renamed in: never a half-written program
        // under the name a search starts.
        let part = bin.join(format!("{name}.part"));
        std::fs::copy(&ours, &part)
            .with_context(|| format!("copying poe2-pricer to {}", part.display()))?;
        if let Err(e) = std::fs::rename(&part, &copy) {
            // A copy of this version running already (same name, can't be
            // replaced): it's the same program, use it.
            let _ = std::fs::remove_file(&part);
            if !copy.exists() {
                return Err(e).with_context(|| format!("putting {} in place", copy.display()));
            }
        }
    }
    Ok(copy)
}

/// Marks this process's standard handles not to be inherited (see
/// [`start`]).
#[cfg(windows)]
fn keep_our_stdio_to_ourselves() {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{
        HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation,
    };
    for raw in [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ] {
        if raw.is_null() {
            continue;
        }
        // SAFETY: a handle of this process's own (or a stale value, which
        // the call refuses); only its inherit flag is changed.
        let _ =
            unsafe { SetHandleInformation(HANDLE(raw), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_quoted_as_windows_reads_them() {
        assert_eq!(quoted("optimize"), r#""optimize""#);
        assert_eq!(quoted(r"C:\a b\"), r#""C:\a b\\""#);
        assert_eq!(quoted(r#"a"b"#), r#""a\"b""#);
        assert_eq!(quoted(r#"a\"b"#), r#""a\\\"b""#);
    }

    #[test]
    fn a_search_that_ended_isnt_taken_for_running() {
        assert!(process_there(std::process::id()));
        // Never a process: far above what systems give out.
        assert!(!process_there(u32::MAX - 3));
        assert!(is_ours(Path::new("bin/poe2-pricer-0.1.265.exe")));
        assert!(!is_ours(Path::new("bin/explorer.exe")));
    }

    /// Out of a job that ends all it holds, as the Claude app's does: what
    /// is started must be in no job and still get our environment, its log
    /// and this session (the game's window is looked for in it). This test
    /// puts itself in such a job, so it runs in a process of its own.
    #[cfg(windows)]
    #[test]
    #[ignore = "puts the whole test process in a job: run alone (CI does)"]
    fn a_search_started_in_a_job_outlives_it() {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
        use windows::Win32::System::Threading::{
            GetCurrentProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        // SAFETY: plain calls on handles made here; the job isn't closed,
        // as that would end this process.
        unsafe {
            let job = CreateJobObjectW(None, None).unwrap();
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )
            .unwrap();
            AssignProcessToJobObject(job, GetCurrentProcess()).unwrap();
        }
        let dir = tempfile::tempdir().unwrap();
        // PowerShell stands in for the search: it needs no PoB, stays a
        // while, and takes the `--log` put after it for a comment.
        let said = dir.path().join("said.txt");
        let script = format!(
            "Set-Content '{}' $env:RUST_TEST_SAYS; Start-Sleep 60 #",
            said.display()
        );
        // SAFETY: this test runs alone in its process.
        unsafe { std::env::set_var("RUST_TEST_SAYS", "our environment") };
        let args = ["-NoProfile", "-Command", &script].map(Into::into);
        let log = dir.path().join("the log.txt");
        let exe = Path::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe");
        let (pid, on_its_own) = apart(exe, &args, &log).unwrap();
        assert!(on_its_own);
        // SAFETY: a process just started; the handle is closed once.
        unsafe {
            let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).unwrap();
            assert!(!in_a_job(p), "still in a job");
            let _ = CloseHandle(p);
            let (mut its, mut ours) = (0, 1);
            ProcessIdToSessionId(pid, &raw mut its).unwrap();
            ProcessIdToSessionId(std::process::id(), &raw mut ours).unwrap();
            assert_eq!(its, ours, "another session can't see the game's window");
        }
        let began = std::time::Instant::now();
        while !std::fs::read_to_string(&said).is_ok_and(|t| t.contains("our environment")) {
            assert!(
                began.elapsed().as_secs() < 50,
                "it never got our environment"
            );
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        let _ = Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .status();
    }
}
