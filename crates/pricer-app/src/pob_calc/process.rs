//! The helper as a process: started with its folder ready, bound to the app
//! so that it ends with it, and its output read whatever bytes it holds.

use super::*;

/// Don't open a console window for the helper.
#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The long search's helpers: below every normal program (the game).
#[cfg(windows)]
pub(super) const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

/// Starts the helper if needed and loads the job's build: its facts.
pub(super) fn prepare(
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
    bind_handle_to_us(child.as_raw_handle())
}

/// The same for a program started another way (the chat's tools, which are
/// tokio's children): `process` is its handle, its owner alive for the call.
#[cfg(windows)]
pub(crate) fn bind_handle_to_us(process: std::os::windows::io::RawHandle) -> Result<()> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::AssignProcessToJobObject;
    let job = our_job().context("no job object")?;
    // SAFETY: both handles are valid: the job's is kept for the program's
    // life, the process's is owned by the caller for the call.
    unsafe { AssignProcessToJobObject(job, HANDLE(process)) }
        .context("assigning the helper to the job")
}

/// Elsewhere the helper ends when its standard input does: when this
/// program ends, and the pipe with it.
#[cfg(not(windows))]
pub(super) fn bind_to_us(_child: &Child) -> Result<()> {
    Ok(())
}

/// The program's one kill-on-close job, made on first use.
#[cfg(windows)]
pub(super) fn our_job() -> Option<windows::Win32::Foundation::HANDLE> {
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
        // Above the test's own folder: two up (`debug/deps/`), or further
        // since Cargo 1.100, which gives each its own
        // (`debug/build/pricer-app/<hash>/out/`).
        return exe
            .ancestors()
            .skip(2)
            .map(|d| d.join(&name))
            .find(|f| f.is_file())
            .with_context(|| format!("no {name} built (cargo build first)"));
    }
    Ok(exe)
}

/// A path as PoB's Lua wants it: no `\\?\` prefix, forward slashes.
pub(super) fn plain(path: &Path) -> String {
    let s = path.to_string_lossy();
    let s = match s.strip_prefix(r"\\?\UNC\") {
        // A network share: \\server\share.
        Some(share) => format!(r"\\{share}"),
        None => s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned(),
    };
    s.replace('\\', "/")
}

/// A pipe's lines, a bad byte or a stray `\r` no reason to stop reading.
pub(super) fn lossy_lines(pipe: impl std::io::Read) -> impl Iterator<Item = String> {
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

pub(super) fn short(s: &str) -> String {
    s.chars().take(200).collect()
}
