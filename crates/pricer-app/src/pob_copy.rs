//! The app's own copy of Path of Building, kept in the cache (`pob/`): one
//! folder per version (`pob/0.26.0/`), laid out as an installed PoB, and
//! `pob/state.json` saying which is used ([`State`]).
//!
//! An update ([`update`]): PoB's released manifest is asked for (one
//! request); a newer version is fetched beside the one in use (files that
//! didn't change are copied from it), checked by running it ([`check`]:
//! a build loaded, an item compared, passives and support gems worked out),
//! and used from then on only if every check passes. A version that fails
//! is held back, and the one in use stays. The version used before is
//! kept, to go back to ([`go_back`]).
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use pricer_core::pob_copy::{self, HeldBack, Manifest, State};
use pricer_net::NetError;

/// The file in each copy listing its files and their SHA-1s (local path
/// to SHA-1), for the next update to reuse what didn't change.
const FILES: &str = ".poe2-pricer-files.json";
/// Written last: a folder without it is an unfinished copy.
const DONE: &str = ".poe2-pricer-done";

/// Where the copies live.
pub fn copies_dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join("pob")
}

/// Where PoB's files are fetched from: GitHub, or a stand-in
/// (`POE2_PRICER_POB_RAW_URL`, for tests and the harness).
pub fn raw_base() -> String {
    std::env::var("POE2_PRICER_POB_RAW_URL").unwrap_or_else(|_| pob_copy::RAW.to_owned())
}

pub fn load_state(cache_dir: &Path) -> State {
    std::fs::read_to_string(copies_dir(cache_dir).join("state.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_state(cache_dir: &Path, state: &State) -> Result<()> {
    let dir = copies_dir(cache_dir);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let text = serde_json::to_string_pretty(state)?;
    crate::pob_calc::files::write_replacing(&dir.join("state.json"), &text)
}

/// A finished copy's folder.
fn copy_of(cache_dir: &Path, version: &str) -> Option<PathBuf> {
    let dir = copies_dir(cache_dir).join(version);
    (dir.join(DONE).is_file() && dir.join("Launch.lua").is_file()).then_some(dir)
}

/// The copy in use, if there is one.
pub fn in_use(cache_dir: &Path) -> Option<(String, PathBuf)> {
    let version = load_state(cache_dir).in_use?;
    let dir = copy_of(cache_dir, &version)?;
    Some((version, dir))
}

/// What an update did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The copy in use is the newest (or the newest is held back).
    UpToDate { version: Option<String> },
    /// A newer version passed its checks and is used now.
    Switched { from: Option<String>, to: String },
    /// A newer version failed its checks; the one in use stays.
    HeldBack { version: String, reason: String },
}

impl std::fmt::Display for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Outcome::UpToDate { version: Some(v) } => {
                write!(f, "The build calculations are the newest ({v})")
            }
            Outcome::UpToDate { version: None } => write!(f, "There are no build calculations yet"),
            Outcome::Switched {
                from: Some(old),
                to,
            } => write!(f, "Build calculations updated to {to} (from {old})"),
            Outcome::Switched { from: None, to } => write!(f, "Build calculations {to} are ready"),
            Outcome::HeldBack { version, reason } => {
                write!(
                    f,
                    "Build calculations {version} are out, but didn't pass the app's checks, so \
                     they aren't used: {reason}"
                )
            }
        }
    }
}

/// Checks the newest release and, if it's newer than the copy in use (and
/// not held back, unless `force`), fetches it, checks it with `check` and
/// switches to it. `progress` is told how many of how many files landed.
/// With no copy to stay on, a newest that fails gives way to
/// [`pob_copy::KNOWN_GOOD`].
pub fn update(
    rt: &tokio::runtime::Handle,
    contact_email: &str,
    cache_dir: &Path,
    raw: &str,
    force: bool,
    check: &dyn Fn(&Path) -> Result<()>,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<Outcome> {
    update_or(
        rt,
        contact_email,
        cache_dir,
        raw,
        force,
        pob_copy::KNOWN_GOOD,
        check,
        progress,
    )
}

/// [`update`], with the version to fall back on named (for tests).
#[allow(clippy::too_many_arguments)]
fn update_or(
    rt: &tokio::runtime::Handle,
    contact_email: &str,
    cache_dir: &Path,
    raw: &str,
    force: bool,
    known_good: &str,
    check: &dyn Fn(&Path) -> Result<()>,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<Outcome> {
    let newest = rt.block_on(pricer_net::pob_copy::newest(contact_email, raw))?;
    let mut state = load_state(cache_dir);
    let current = in_use(cache_dir);
    if current.is_none() {
        // A state naming a copy that's gone: start again.
        state.in_use = None;
    }
    if force && state.fallback_failed.take().is_some() {
        // Asked for by hand: the fallback gets another try too.
        save_state(cache_dir, &state)?;
    }
    let wanted = if force {
        current
            .as_ref()
            .is_none_or(|(v, _)| pob_copy::compare_versions(&newest.version, v).is_gt())
    } else {
        state.wants(&newest.version)
    };
    let outcome = if wanted {
        take(
            rt,
            contact_email,
            cache_dir,
            raw,
            &newest.version,
            check,
            progress,
        )?
    } else {
        Outcome::UpToDate {
            version: state.in_use.clone(),
        }
    };
    // Nothing to stay on and the newest is no good: the version the app was
    // made with, or every Path of Building window would be empty until PoB's
    // or the app's next release.
    let after = load_state(cache_dir);
    let Some(known) = after.fallback(&newest.version, known_good) else {
        return Ok(outcome);
    };
    let held = after.held_back;
    match take(rt, contact_email, cache_dir, raw, &known, check, progress)? {
        Outcome::HeldBack { .. } => {
            // The newest stays the one held back (so it isn't fetched again
            // at the next check); this one is noted beside it.
            let mut state = load_state(cache_dir);
            state.held_back = held;
            state.fallback_failed = Some(known);
            save_state(cache_dir, &state)?;
            Ok(outcome)
        }
        taken => Ok(taken),
    }
}

/// Fetches `version` (unless its copy is whole already), checks it, and
/// uses it if every check passes; holds it back if not.
fn take(
    rt: &tokio::runtime::Handle,
    contact_email: &str,
    cache_dir: &Path,
    raw: &str,
    version: &str,
    check: &dyn Fn(&Path) -> Result<()>,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<Outcome> {
    let mut state = load_state(cache_dir);
    let current = in_use(cache_dir);
    if current.is_none() {
        state.in_use = None;
    }
    let (at, manifest) = release(rt, contact_email, raw, version)?;
    let dir = match copy_of(cache_dir, version) {
        Some(dir) => dir,
        None => fetch_copy(
            rt,
            contact_email,
            cache_dir,
            raw,
            &at,
            &manifest,
            current.as_ref(),
            progress,
        )?,
    };
    let from = state.in_use.clone();
    match check(&dir) {
        Ok(()) => {
            state.switch_to(version);
            save_state(cache_dir, &state)?;
            prune(cache_dir, &state);
            Ok(Outcome::Switched {
                from,
                to: version.to_owned(),
            })
        }
        Err(e) => {
            let reason = format!("{e:#}");
            state.held_back = Some(HeldBack {
                version: version.to_owned(),
                reason: reason.clone(),
            });
            save_state(cache_dir, &state)?;
            prune(cache_dir, &state);
            Ok(Outcome::HeldBack {
                version: version.to_owned(),
                reason,
            })
        }
    }
}

/// Where `version`'s files are fetched from (its tag, or the released
/// branch), and its manifest there.
///
/// The tag comes first: it never moves, while the branch may go on to the
/// next version in the middle of a download. But PoB doesn't always tag a
/// release: 0.28.1 (2026-12-24) was only on the released branch, which is
/// what PoB's own updater reads, and every update here stopped at a 404. So
/// with no tag the branch is used, as long as it still holds `version`. If
/// it moves on during the download, the files no longer match the
/// manifest's SHA-1s and the update fails whole, to be tried again.
fn release(
    rt: &tokio::runtime::Handle,
    contact_email: &str,
    raw: &str,
    version: &str,
) -> Result<(String, Manifest)> {
    let tag = pob_copy::tag(version);
    let no_tag = match rt.block_on(pricer_net::pob_copy::manifest(contact_email, raw, &tag)) {
        Ok(manifest) if manifest.version == version => return Ok((tag, manifest)),
        Ok(manifest) => bail!(
            "PoB's tag {tag} names version {}, not {version}",
            manifest.version
        ),
        Err(e @ NetError::Status { status: 404, .. }) => e,
        Err(e) => return Err(e.into()),
    };
    let manifest = rt.block_on(pricer_net::pob_copy::newest(contact_email, raw))?;
    if manifest.version != version {
        // An older version (the fallback) that has no tag: the branch holds
        // another one, so there is nowhere to get it from.
        return Err(no_tag.into());
    }
    tracing::info!("PoB {version} has no tag {tag}: taking it from the released branch");
    Ok((pob_copy::RELEASED_BRANCH.to_owned(), manifest))
}

/// Fetches the version at `tag` (or a branch) into a folder of its own,
/// reusing the files of the copy in use that didn't change; the folder takes
/// the version's name only once whole.
#[allow(clippy::too_many_arguments)]
fn fetch_copy(
    rt: &tokio::runtime::Handle,
    contact_email: &str,
    cache_dir: &Path,
    raw: &str,
    tag: &str,
    manifest: &Manifest,
    current: Option<&(String, PathBuf)>,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<PathBuf> {
    let root = copies_dir(cache_dir);
    let have: BTreeMap<String, String> = current
        .and_then(|(_, dir)| std::fs::read_to_string(dir.join(FILES)).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let plan = pob_copy::plan(manifest, &have);
    let part = root.join(format!("{}.part-{}", manifest.version, std::process::id()));
    let _ = std::fs::remove_dir_all(&part);
    std::fs::create_dir_all(&part).with_context(|| format!("creating {}", part.display()))?;
    let result = (|| -> Result<()> {
        if let Some((_, from)) = current {
            for w in &plan.reuse {
                let to = part.join(&w.local);
                if let Some(d) = to.parent() {
                    std::fs::create_dir_all(d)?;
                }
                std::fs::copy(from.join(&w.local), &to)
                    .with_context(|| format!("copying {}", w.local))?;
            }
        }
        let total = plan.fetch.len();
        progress(0, total);
        rt.block_on(pricer_net::pob_copy::fetch(
            contact_email,
            raw,
            tag,
            &plan.fetch,
            &part,
            &|n| progress(n, total),
        ))?;
        let files: BTreeMap<&str, &str> = plan
            .reuse
            .iter()
            .chain(&plan.fetch)
            .map(|w| (w.local.as_str(), w.sha1.as_str()))
            .collect();
        std::fs::write(part.join(FILES), serde_json::to_string(&files)?)?;
        std::fs::write(part.join(DONE), &manifest.version)?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&part);
        return Err(e);
    }
    let dir = root.join(&manifest.version);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::rename(&part, &dir).with_context(|| format!("naming {}", dir.display()))?;
    Ok(dir)
}

/// Removes copies other than the one in use and the one before it (and
/// unfinished ones). One a helper still has open is left for next time.
fn prune(cache_dir: &Path, state: &State) {
    let keep: Vec<&str> = [state.in_use.as_deref(), state.previous.as_deref()]
        .into_iter()
        .flatten()
        .collect();
    let Ok(entries) = std::fs::read_dir(copies_dir(cache_dir)) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if e.path().is_dir() && !keep.contains(&name.as_str()) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Why there is no copy to run yet, and what to do about it: shown wherever
/// a number of Path of Building's would be.
pub fn not_ready(cache_dir: &Path) -> String {
    match load_state(cache_dir).held_back {
        Some(h) => format!(
            "The build calculations ({}) didn't pass the app's checks ({}), so there are no numbers \
             yet. To try again: Settings > Build calculations > Update.",
            h.version, h.reason
        ),
        None => "The app hasn't finished setting up its build calculations. It fetches them by \
                 itself soon after its first start, once your contact email is set. To do it \
                 now: Settings > Build calculations > Update."
            .to_owned(),
    }
}

/// Back to the version used before: `Some((from, to))`, or `None` when
/// there's none to go back to.
pub fn go_back(cache_dir: &Path) -> Result<Option<(String, String)>> {
    let mut state = load_state(cache_dir);
    let Some(previous) = state.previous.clone() else {
        return Ok(None);
    };
    if copy_of(cache_dir, &previous).is_none() {
        bail!("the copy of PoB {previous} is gone");
    }
    let from = state.in_use.clone().unwrap_or_default();
    state.go_back();
    save_state(cache_dir, &state)?;
    Ok(Some((from, previous)))
}

/// The checks a new version must pass before it's used: the helper starts
/// on it, and a build (the fixture's) is loaded, an item compared, the
/// next passives and the support gems worked out, all with numbers.
pub fn check(dir: &Path, cache_dir: &Path) -> Result<()> {
    let scratch = cache_dir.join("pob-check");
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch)?;
    let build = scratch.join("check.xml");
    std::fs::write(&build, CHECK_BUILD)?;
    let mut calc =
        crate::pob_calc::Calc::start(dir, &scratch.join("calc")).context("PoB doesn't start")?;
    let b = calc.load(&build).context("loading a build")?.clone();
    if !b.dps.is_some_and(|d| d > 0.0) || !b.life.is_some_and(|l| l > 0.0) {
        bail!("a build loads without numbers: {b:?}");
    }
    let (slots, _) = calc
        .compare(CHECK_ITEM, None)
        .context("comparing an item")?;
    if !slots.iter().any(|s| s.dps_after.is_some()) {
        bail!("comparing an item gives no numbers");
    }
    let passives = calc.passives(2, None).context("working out passives")?;
    if passives.nodes.is_empty() {
        bail!("no passives worked out");
    }
    let gems = calc.gems(None, None).context("working out support gems")?;
    if gems.candidates.is_empty() {
        bail!("no support gems worked out");
    }
    drop(calc);
    let _ = std::fs::remove_dir_all(&scratch);
    Ok(())
}

/// The build and item a new version is checked with.
const CHECK_BUILD: &str = include_str!("../../../fixtures/pob/build.xml");
const CHECK_ITEM: &str = "Item Class: Rings\nRarity: Rare\nGlyph Loop\nAmethyst Ring\n--------\n\
    Item Level: 80\n--------\n+12% to Chaos Resistance (implicit)\n--------\n\
    +80 to maximum Life\n+40% to Fire Resistance\n+20 to Dexterity";

/// `poe2-pricer pob-update`.
pub fn run(contact_email: &str, cache_dir: &Path, force: bool, back: bool) -> Result<()> {
    if back {
        match go_back(cache_dir)? {
            Some((from, to)) => println!("Back to PoB {to} (from {from})."),
            None => println!("There's no earlier PoB copy to go back to."),
        }
        return Ok(());
    }
    // Multi-threaded: a current-thread runtime's handle doesn't drive I/O.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let outcome = update(
        rt.handle(),
        contact_email,
        cache_dir,
        &raw_base(),
        force,
        &|dir| check(dir, cache_dir),
        &|n, total| {
            if n == 0 || n == total || n.is_multiple_of(100) {
                eprintln!("PoB files: {n} of {total}");
            }
        },
    )?;
    println!("{outcome}.");
    if let Some((v, dir)) = in_use(cache_dir) {
        println!("In use: PoB {v} at {}", dir.display());
    }
    Ok(())
}

/// A copy of `version` with nothing in it, in use in `cache_dir`: for tests
/// of what runs on a copy.
#[cfg(test)]
pub fn stand_in(cache_dir: &Path, version: &str) {
    let dir = copies_dir(cache_dir).join(version);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Launch.lua"), "").unwrap();
    std::fs::write(dir.join(DONE), "").unwrap();
    let state = State {
        in_use: Some(version.to_owned()),
        ..State::default()
    };
    save_state(cache_dir, &state).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha1::{Digest, Sha1};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const CONTACT: &str = "test@example.com";

    fn sha1(b: &str) -> String {
        Sha1::digest(b.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// A stand-in PoB repository: `version` released, with these files
    /// (repo path, text); counts the file fetches.
    async fn stand_in_release(server: &MockServer, version: &str, files: &[(&str, &str)]) {
        let mut xml = format!("<PoBVersion><Version number=\"{version}\"/>");
        for (p, text) in files {
            let (name, part) = match p.strip_prefix("src/") {
                Some(n) => (n, "program"),
                None => (p.strip_prefix("runtime/").unwrap(), "runtime"),
            };
            xml.push_str(&format!(
                "<File name=\"{name}\" part=\"{part}\" sha1=\"{}\"/>",
                sha1(text)
            ));
            Mock::given(method("GET"))
                .and(path(format!("/{}/v{version}/{p}", pob_copy::REPO)))
                .respond_with(ResponseTemplate::new(200).set_body_string(*text))
                .mount(server)
                .await;
        }
        xml.push_str("</PoBVersion>");
        for at in ["master".to_owned(), format!("v{version}")] {
            Mock::given(method("GET"))
                .and(path(format!("/{}/{at}/manifest.xml", pob_copy::REPO)))
                .respond_with(ResponseTemplate::new(200).set_body_string(xml.clone()))
                .mount(server)
                .await;
        }
    }

    fn fetches(requests: &[wiremock::Request]) -> usize {
        requests
            .iter()
            .filter(|r| !r.url.path().ends_with("manifest.xml"))
            .count()
    }

    #[test]
    fn a_new_version_is_fetched_checked_and_used_and_the_old_one_kept() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let ok = |dir: &Path| -> Result<()> {
            assert!(dir.join("Launch.lua").is_file());
            Ok(())
        };
        let quiet = |_: usize, _: usize| {};
        let server = rt.block_on(MockServer::start());
        rt.block_on(stand_in_release(
            &server,
            "0.26.0",
            &[
                ("src/Launch.lua", "-- 26"),
                ("src/Modules/Calcs.lua", "calcs"),
                ("runtime/lua/dkjson.lua", "json"),
            ],
        ));
        let out = update(
            rt.handle(),
            CONTACT,
            cache.path(),
            &server.uri(),
            false,
            &ok,
            &quiet,
        )
        .unwrap();
        assert_eq!(
            out,
            Outcome::Switched {
                from: None,
                to: "0.26.0".into()
            }
        );
        let (v, dir) = in_use(cache.path()).unwrap();
        assert_eq!(v, "0.26.0");
        assert_eq!(
            std::fs::read_to_string(dir.join("lua/dkjson.lua")).unwrap(),
            "json"
        );
        assert_eq!(
            fetches(&rt.block_on(server.received_requests()).unwrap()),
            3
        );

        // Asked again: one request, nothing fetched.
        let out = update(
            rt.handle(),
            CONTACT,
            cache.path(),
            &server.uri(),
            false,
            &ok,
            &quiet,
        )
        .unwrap();
        assert_eq!(
            out,
            Outcome::UpToDate {
                version: Some("0.26.0".into())
            }
        );

        // 0.27.0 changes one file: only it is fetched.
        let server = rt.block_on(MockServer::start());
        rt.block_on(stand_in_release(
            &server,
            "0.27.0",
            &[
                ("src/Launch.lua", "-- 27"),
                ("src/Modules/Calcs.lua", "calcs"),
                ("runtime/lua/dkjson.lua", "json"),
            ],
        ));
        let landed = AtomicUsize::new(0);
        let out = update(
            rt.handle(),
            CONTACT,
            cache.path(),
            &server.uri(),
            false,
            &ok,
            &|n, _| {
                landed.store(n, Ordering::SeqCst);
            },
        )
        .unwrap();
        assert_eq!(
            out,
            Outcome::Switched {
                from: Some("0.26.0".into()),
                to: "0.27.0".into()
            }
        );
        assert_eq!(
            fetches(&rt.block_on(server.received_requests()).unwrap()),
            1
        );
        assert_eq!(landed.load(Ordering::SeqCst), 1);
        let (_, dir) = in_use(cache.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("Launch.lua")).unwrap(),
            "-- 27"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("Modules/Calcs.lua")).unwrap(),
            "calcs"
        );

        // Back to 0.26.0, whose copy was kept; 0.27.0 is then held back.
        assert_eq!(
            go_back(cache.path()).unwrap(),
            Some(("0.27.0".into(), "0.26.0".into()))
        );
        assert_eq!(in_use(cache.path()).unwrap().0, "0.26.0");
        let out = update(
            rt.handle(),
            CONTACT,
            cache.path(),
            &server.uri(),
            false,
            &ok,
            &quiet,
        )
        .unwrap();
        assert_eq!(
            out,
            Outcome::UpToDate {
                version: Some("0.26.0".into())
            }
        );
        // Unless asked for by hand.
        let out = update(
            rt.handle(),
            CONTACT,
            cache.path(),
            &server.uri(),
            true,
            &ok,
            &quiet,
        )
        .unwrap();
        assert_eq!(
            out,
            Outcome::Switched {
                from: Some("0.26.0".into()),
                to: "0.27.0".into()
            }
        );
    }

    #[test]
    fn a_version_that_fails_its_checks_is_held_back_and_the_old_one_stays() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let quiet = |_: usize, _: usize| {};
        let server = rt.block_on(MockServer::start());
        rt.block_on(stand_in_release(
            &server,
            "0.26.0",
            &[("src/Launch.lua", "-- 26")],
        ));
        update(
            rt.handle(),
            CONTACT,
            cache.path(),
            &server.uri(),
            false,
            &|_| Ok(()),
            &quiet,
        )
        .unwrap();

        let server = rt.block_on(MockServer::start());
        rt.block_on(stand_in_release(
            &server,
            "0.27.0",
            &[("src/Launch.lua", "-- 27")],
        ));
        let fail = |_: &Path| -> Result<()> { bail!("gems: no answer") };
        let out = update(
            rt.handle(),
            CONTACT,
            cache.path(),
            &server.uri(),
            false,
            &fail,
            &quiet,
        )
        .unwrap();
        assert_eq!(
            out,
            Outcome::HeldBack {
                version: "0.27.0".into(),
                reason: "gems: no answer".into()
            }
        );
        assert_eq!(in_use(cache.path()).unwrap().0, "0.26.0");
        // Not fetched or tried again by itself.
        let before = rt.block_on(server.received_requests()).unwrap().len();
        let out = update(
            rt.handle(),
            CONTACT,
            cache.path(),
            &server.uri(),
            false,
            &|_| Ok(()),
            &quiet,
        )
        .unwrap();
        assert_eq!(
            out,
            Outcome::UpToDate {
                version: Some("0.26.0".into())
            }
        );
        assert_eq!(
            rt.block_on(server.received_requests()).unwrap().len(),
            before + 1
        );
        // Only the copy in use is left (the failed one is removed).
        let dirs: Vec<_> = std::fs::read_dir(copies_dir(cache.path()))
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(dirs, ["0.26.0"]);
    }

    /// Nobody is expected to have PoB installed, so a first start whose
    /// newest PoB fails its checks takes the version the app knows.
    #[test]
    fn with_no_copy_a_failed_newest_gives_way_to_the_known_good_one() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let server = rt.block_on(MockServer::start());
        // The later mock of `master` would lose to the first: newest first.
        rt.block_on(stand_in_release(
            &server,
            "0.28.0",
            &[("src/Launch.lua", "-- 28")],
        ));
        rt.block_on(stand_in_release(
            &server,
            "0.27.0",
            &[("src/Launch.lua", "-- 27")],
        ));
        let go = |check: &dyn Fn(&Path) -> Result<()>| {
            update_or(
                rt.handle(),
                CONTACT,
                cache.path(),
                &server.uri(),
                false,
                "0.27.0",
                check,
                &|_, _| {},
            )
            .unwrap()
        };
        // Both fail: the newest is held back, neither is fetched again.
        go(&|_| bail!("no numbers"));
        assert!(in_use(cache.path()).is_none());
        let held = load_state(cache.path()).held_back.unwrap();
        assert_eq!(held.version, "0.28.0");
        assert!(not_ready(cache.path()).contains("no numbers"));
        let before = rt.block_on(server.received_requests()).unwrap().len();
        go(&|_| Ok(()));
        let after = rt.block_on(server.received_requests()).unwrap().len();
        assert_eq!(after, before + 1, "only the newest manifest is asked for");

        // Only the newest fails: the known one is used.
        std::fs::remove_dir_all(copies_dir(cache.path())).unwrap();
        let out = go(&|dir| {
            let text = std::fs::read_to_string(dir.join("Launch.lua"))?;
            if text.contains("28") {
                bail!("gems: no answer")
            }
            Ok(())
        });
        assert_eq!(
            out,
            Outcome::Switched {
                from: None,
                to: "0.27.0".into()
            }
        );
        assert_eq!(in_use(cache.path()).unwrap().0, "0.27.0");
        // And the newest stays held back.
        assert_eq!(
            go(&|_| Ok(())),
            Outcome::UpToDate {
                version: Some("0.27.0".into())
            }
        );
    }

    /// PoB 0.28.1 (2026-12-24) was on the released branch with no `v0.28.1`
    /// tag: every update stopped at "answered HTTP 404".
    #[test]
    fn a_release_with_no_tag_is_taken_from_the_released_branch() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let server = rt.block_on(MockServer::start());
        let xml = format!(
            "<PoBVersion><Version number=\"0.28.1\"/><File name=\"Launch.lua\" part=\"program\" sha1=\"{}\"/></PoBVersion>",
            sha1("-- 28.1")
        );
        // Only `master` answers; anything at `v0.28.1` is a 404.
        for (at, text) in [
            ("manifest.xml", xml.as_str()),
            ("src/Launch.lua", "-- 28.1"),
        ] {
            rt.block_on(
                Mock::given(method("GET"))
                    .and(path(format!("/{}/master/{at}", pob_copy::REPO)))
                    .respond_with(ResponseTemplate::new(200).set_body_string(text))
                    .mount(&server),
            );
        }
        let go = |known_good: &str, check: &dyn Fn(&Path) -> Result<()>| {
            update_or(
                rt.handle(),
                CONTACT,
                cache.path(),
                &server.uri(),
                false,
                known_good,
                check,
                &|_, _| {},
            )
        };
        assert_eq!(
            go("0.27.0", &|_| Ok(())).unwrap(),
            Outcome::Switched {
                from: None,
                to: "0.28.1".into()
            }
        );
        let (_, dir) = in_use(cache.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("Launch.lua")).unwrap(),
            "-- 28.1"
        );

        // An older version with no tag is never swapped for what the branch
        // holds: the 404 is still the answer.
        std::fs::remove_dir_all(copies_dir(cache.path())).unwrap();
        let err = go("0.27.0", &|_| bail!("no numbers")).unwrap_err();
        assert!(format!("{err:#}").contains("404"), "{err:#}");
        assert!(in_use(cache.path()).is_none());
    }

    #[test]
    fn a_download_that_fails_leaves_no_copy_behind() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let server = rt.block_on(MockServer::start());
        let xml = format!(
            "<PoBVersion><Version number=\"0.26.0\"/><File name=\"Launch.lua\" part=\"program\" sha1=\"{}\"/></PoBVersion>",
            sha1("x")
        );
        for at in ["master", "v0.26.0"] {
            rt.block_on(
                Mock::given(method("GET"))
                    .and(path(format!("/{}/{at}/manifest.xml", pob_copy::REPO)))
                    .respond_with(ResponseTemplate::new(200).set_body_string(xml.clone()))
                    .mount(&server),
            );
        }
        let err = update(
            rt.handle(),
            CONTACT,
            cache.path(),
            &server.uri(),
            false,
            &|_| Ok(()),
            &|_, _| {},
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("404"), "{err:#}");
        assert!(in_use(cache.path()).is_none());
        let left: Vec<_> = std::fs::read_dir(copies_dir(cache.path()))
            .map(|d| d.flatten().collect())
            .unwrap_or_default();
        assert!(left.is_empty(), "{left:?}");
    }

    /// PoB's real latest release from GitHub, fetched and checked by
    /// running it: run by hand (`cargo build`, then `--ignored`), with
    /// `POE2_PRICER_CONTACT` set.
    #[test]
    #[ignore]
    fn the_real_latest_pob_is_fetched_and_passes_its_checks() {
        let contact = std::env::var("POE2_PRICER_CONTACT").expect("POE2_PRICER_CONTACT");
        let cache = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let started = std::time::Instant::now();
        let out = update(
            rt.handle(),
            &contact,
            cache.path(),
            pob_copy::RAW,
            false,
            &|dir| check(dir, cache.path()),
            &|n, total| {
                if n.is_multiple_of(200) || n == total {
                    println!("{n} of {total}");
                }
            },
        )
        .unwrap();
        println!("{out} in {:.0}s", started.elapsed().as_secs_f64());
        assert!(matches!(out, Outcome::Switched { .. }), "{out}");
    }
}
