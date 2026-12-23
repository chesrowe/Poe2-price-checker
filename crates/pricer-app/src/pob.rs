//! The Path of Building build whose gear the panel compares items with:
//! found in the usual folders, read with [`pricer_core::pob`], and
//! read again whenever it is saved (its modified time changes), so a
//! character imported again shows on the next price check.
//!
//! Nobody is expected to have Path of Building installed: the app imports
//! characters into builds of its own ([`own_folder`]). Builds in PoB's own
//! folder are found too, for those who have some. Only read here; PoB's `Settings.xml` (which holds its sign-in) is never
//! opened.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use anyhow::{Context, Result};
use pricer_core::pob::{self, Build};

/// PoB (PoE2)'s builds folder: `Documents\Path of Building (PoE2)\Builds`
/// (Documents wherever Windows keeps it, OneDrive included). There only if
/// PoB was installed at some time, or an app from before 2026-12-23 made it.
fn pob_folder() -> Option<PathBuf> {
    let docs = directories::UserDirs::new()?.document_dir()?.to_owned();
    Some(docs.join("Path of Building (PoE2)").join("Builds"))
}

/// The app's own builds folder, beside its config
/// (`%APPDATA%\poe2-pricer\builds`): not in the cache, which may be deleted.
fn own_folder() -> Option<PathBuf> {
    let config = crate::paths::Paths::discover().ok()?.config_file;
    Some(config.parent()?.join("builds"))
}

/// Names the build (a file, or a folder of them) to use instead of the
/// character's own: for tests, the harness and agents. Not a setting: the
/// app follows the character being played (Ches, 2026-12-23).
const BUILD_VAR: &str = "POE2_PRICER_POB_BUILD";

/// The harness's change of [`place`] in a running app (`pob_build` step).
static PLACE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Where builds are read from: empty (always, for users) means the usual
/// folders, by the character playing. What the functions here call "the
/// setting".
pub fn place() -> String {
    let set = PLACE.lock().unwrap().clone();
    set.or_else(|| std::env::var(BUILD_VAR).ok())
        .unwrap_or_default()
}

/// Changes [`place`] for this run.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn set_place(place: String) {
    *PLACE.lock().unwrap() = Some(place);
}

/// Where builds are looked for when the setting is empty: PoB's folder and
/// the app's own, whichever exist.
fn default_folders() -> Vec<PathBuf> {
    [pob_folder(), own_folder()].into_iter().flatten().collect()
}

/// Where a new build goes when the setting is empty: beside the builds
/// already in PoB's folder (`pob_s`) when there is such a folder, else the
/// app's own. So nobody's builds move, and nobody without PoB gets a PoB
/// folder in their Documents.
fn new_builds_folder(pob_s: Option<PathBuf>, own: Option<PathBuf>) -> Option<PathBuf> {
    pob_s.filter(|p| p.is_dir()).or(own)
}

/// The most build files looked at under a folder (PoB allows subfolders).
const MAX_FILES: usize = 2000;
/// Folder entries looked at, at most (a setting naming a whole drive).
const MAX_ENTRIES: usize = 50_000;
/// The most builds read to find one with gear on.
const MAX_READ: usize = 20;

/// The build files the setting names, newest first: the file itself, or
/// every `.xml` under the folder it names, or under the usual folders
/// ([`default_folders`]) when empty.
pub fn candidates(setting: &str) -> Vec<(PathBuf, SystemTime)> {
    let setting = setting.trim();
    if setting.is_empty() {
        return candidates_in(default_folders());
    }
    candidates_in(vec![PathBuf::from(setting)])
}

/// [`candidates`] for these places (each a file or a folder).
fn candidates_in(places: Vec<PathBuf>) -> Vec<(PathBuf, SystemTime)> {
    let modified = |p: &Path| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH)
    };
    let mut found = Vec::new();
    let mut stack = Vec::new();
    for path in places {
        if !path.is_file() {
            stack.push(path);
        } else if !is_pob_settings(&path) {
            let t = modified(&path);
            found.push((path, t));
        }
    }
    let mut seen = 0usize;
    'walk: while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let entries: Vec<_> = entries.flatten().collect();
        // A folder holding PoB's Settings.xml is PoB's own: its loose files
        // (copies of the settings a sync left, like `Settings-PC.xml`) are
        // never builds; only its folders (Builds) are looked in.
        let pob_s_own = entries.iter().any(|e| settings_named(&e.path()));
        for entry in entries {
            seen += 1;
            if seen > MAX_ENTRIES {
                break 'walk;
            }
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(path);
            } else if !pob_s_own
                && path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
                // By name (a walk sees each file's own name); a link's
                // target too.
                && !settings_named(&path)
                && !(meta.file_type().is_symlink() && is_pob_settings(&path))
            {
                let t = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                found.push((path, t));
            }
        }
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.1));
    found.truncate(MAX_FILES);
    found
}

/// PoB's own settings file (it holds PoB's sign-in): never a build, never
/// opened, even when the setting names PoB's folder or the file itself.
fn is_pob_settings(path: &Path) -> bool {
    // The name as given, then as the file system resolves it (a link; no
    // data is read for that).
    settings_named(path) || std::fs::canonicalize(path).is_ok_and(|p| settings_named(&p))
}

/// Named Settings.xml, as Windows spells it more ways: a trailing dot or
/// space, a `::$DATA` stream. (No 8.3 alias exists: the name already fits.)
fn settings_named(path: &Path) -> bool {
    path.file_name().is_some_and(|n| {
        let n = n.to_string_lossy();
        let n = n.split(':').next().unwrap_or_default();
        n.trim_end_matches(['.', ' '])
            .eq_ignore_ascii_case("Settings.xml")
    })
}

/// Reads a build file.
pub fn load(path: &Path) -> Result<Build> {
    Ok(load_printed(path)?.0)
}

/// [`load`], with a fingerprint of the file's text ([`Watched::print`]).
fn load_printed(path: &Path) -> Result<(Build, u64)> {
    use std::hash::{Hash, Hasher};
    if is_pob_settings(path) {
        anyhow::bail!(
            "{} is Path of Building's settings file, not a build (it is never read)",
            path.display()
        );
    }
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let build = pob::read(&text).with_context(|| path.display().to_string())?;
    // Only compared within this run, so std's hasher (whose sums may
    // change between Rust versions) will do.
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    Ok((build, hasher.finish()))
}

/// Where a character's own build is looked for, and a new one made: the
/// folder the setting names, the folder of the file it names, or when
/// empty the usual one ([`new_builds_folder`]).
pub fn builds_folder(setting: &str) -> Option<PathBuf> {
    let setting = setting.trim();
    if setting.is_empty() {
        return new_builds_folder(pob_folder(), own_folder());
    }
    let path = PathBuf::from(setting);
    if path.is_file() {
        return path.parent().map(Path::to_owned);
    }
    // A build file that isn't there (moved, or a drive unplugged): its
    // folder, not a new folder with the file's name.
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
        && !path.is_dir()
    {
        return path.parent().map(Path::to_owned);
    }
    Some(path)
}

/// Why there is no build, with the setting empty.
pub const NO_BUILD: &str = "no build for your character yet";

/// What to do about there being no build, for a window's text. The app
/// makes a build by importing the character, so that needs the GGG sign-in
/// and nothing else.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn no_build_advice(problem: Option<&str>, signed_in: bool) -> String {
    let next = if signed_in {
        "Import your character and the app makes their build."
    } else {
        "Sign in to GGG and the app imports your character and makes their build."
    };
    let problem = problem.unwrap_or(NO_BUILD);
    // A sentence, whichever message it is.
    let mut chars = problem.chars();
    let problem: String = chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default();
    format!("{}. {next}", problem.trim_end_matches('.'))
}

/// The command line's advice when there is no build.
pub const CLI_NO_BUILD: &str =
    ": import your character (`poe2-pricer pob-import`), or name one with --file";

/// The most builds read when looking for a character's own.
const MAX_READ_THEIRS: usize = 200;

/// A file name for a character's new build in `folder`: `<name>.xml`, or
/// `<name> (2).xml`... when taken. Characters' names are letters, digits
/// and underscores; anything else is left out.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn new_build_path(folder: &Path, character: &str) -> PathBuf {
    let mut stem: String = character
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-' || *c == ' ')
        .collect();
    stem = stem.trim().to_owned();
    if stem.is_empty() {
        stem = "Character".to_owned();
    }
    let mut path = folder.join(format!("{stem}.xml"));
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("{stem} ({n}).xml"));
        n += 1;
    }
    path
}

/// The build in use: from a folder, the newest that wears something (a
/// new empty build doesn't take its place). Each file is read again only
/// when its modified time changes.
#[derive(Default)]
pub struct Watched {
    /// Each file read, by its modified time: the build, or why it isn't
    /// one (not read again until it changes).
    read: HashMap<PathBuf, (SystemTime, Result<Arc<Build>, String>)>,
    /// Each build read's fingerprint: its text's hash.
    prints: HashMap<PathBuf, u64>,
    chosen: Option<PathBuf>,
    /// Why there is none (shown in Settings), once looked for.
    pub problem: Option<String>,
    /// The character the game's log says is playing: from a folder, the
    /// build last imported from it comes first (another character's
    /// newer build doesn't take its place).
    pub playing: Option<String>,
}

impl Watched {
    /// A file read, or why it isn't a build: read again only when its
    /// modified time changed.
    fn read_cached(&mut self, path: &Path, modified: SystemTime) -> Result<Arc<Build>, String> {
        let fresh = self.read.get(path).is_some_and(|(t, _)| *t == modified);
        if !fresh {
            let read = match load_printed(path) {
                Ok((b, print)) => {
                    self.prints.insert(path.to_owned(), print);
                    tracing::info!(build = %path.display(), "read a Path of Building build");
                    Ok(Arc::new(b))
                }
                Err(e) => {
                    tracing::warn!(error = format!("{e:#}"), "could not read a PoB build");
                    Err(format!("{e:#}"))
                }
            };
            self.read.insert(path.to_owned(), (modified, read));
        }
        self.read[path].1.clone()
    }

    /// The newest build in the setting's folder (see [`builds_folder`];
    /// the usual ones when empty, so a build made in the app's own folder
    /// is still found once PoB's folder exists too)
    /// imported from the character `name`.
    pub fn theirs(&mut self, setting: &str, name: &str) -> Option<(PathBuf, Arc<Build>)> {
        let hash = pricer_net::account::character_hash(name);
        let found = if setting.trim().is_empty() {
            candidates(setting)
        } else {
            candidates(&builds_folder(setting)?.to_string_lossy())
        };
        for (path, modified) in found.into_iter().take(MAX_READ_THEIRS) {
            if let Ok(build) = self.read_cached(&path, modified)
                && build
                    .character_hash
                    .as_deref()
                    .is_some_and(|h| h.eq_ignore_ascii_case(&hash))
            {
                return Some((path, build));
            }
        }
        None
    }

    /// The build the setting names, as last saved. Cheap when nothing
    /// changed: a folder listing and the files' modified times. With a
    /// character playing, their own build comes first, from the folder
    /// even when the setting names another character's file.
    pub fn current(&mut self, setting: &str) -> Option<Arc<Build>> {
        if let Some(name) = self.playing.clone().filter(|n| !n.trim().is_empty())
            && let Some((path, build)) = self.theirs(setting, &name)
        {
            self.chosen = Some(path);
            self.problem = None;
            return Some(build);
        }
        let found = candidates(setting);
        if found.is_empty() {
            self.chosen = None;
            self.problem = Some(if setting.trim().is_empty() {
                NO_BUILD.to_owned()
            } else {
                format!("no build at {setting}")
            });
            return None;
        }
        let mut first_read = None;
        let mut first_geared = None;
        let mut problem = None;
        let playing = self
            .playing
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .map(pricer_net::account::character_hash);
        for (path, modified) in found.into_iter().take(MAX_READ) {
            let build = match self.read_cached(&path, modified) {
                Ok(b) => b,
                Err(e) => {
                    problem.get_or_insert(e);
                    continue;
                }
            };
            let theirs = playing.is_some()
                && build
                    .character_hash
                    .as_deref()
                    .is_some_and(|h| Some(h.to_ascii_lowercase()) == playing);
            if theirs {
                self.chosen = Some(path);
                self.problem = None;
                return Some(build);
            }
            if !build.equipped().is_empty() {
                // Without a character playing, the newest with gear on.
                if playing.is_none() {
                    self.chosen = Some(path);
                    self.problem = None;
                    return Some(build);
                }
                first_geared.get_or_insert((path.clone(), Arc::clone(&build)));
            }
            first_read.get_or_insert((path, build));
        }
        // None imported from the character playing: the newest with gear on.
        if let Some((path, build)) = first_geared {
            self.chosen = Some(path);
            self.problem = None;
            return Some(build);
        }
        // None wears anything: the newest that reads.
        match first_read {
            Some((path, build)) => {
                self.chosen = Some(path);
                self.problem = None;
                Some(build)
            }
            None => {
                self.chosen = None;
                self.problem = problem;
                None
            }
        }
    }

    /// The file in use, once read.
    pub fn path(&self) -> Option<&Path> {
        self.chosen.as_deref()
    }

    /// When the file in use was last saved (its modified time when read).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn saved(&self) -> Option<SystemTime> {
        let path = self.chosen.as_ref()?;
        self.read.get(path).map(|(t, _)| *t)
    }

    /// The file in use's fingerprint: the same for as long as it says the
    /// same. The character is imported into it every `pob_import_minutes`,
    /// which writes the file again with nothing in it changed (PoB writes
    /// an unchanged character the same, byte for byte); numbers that take
    /// PoB a minute go by this, not [`Watched::saved`], or each import
    /// would start them again.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn print(&self) -> Option<u64> {
        self.prints.get(self.chosen.as_ref()?).copied()
    }
}

/// "Poison Shadow, last saved 2 days ago": which build the gear comes from
/// and how old it is, so gear changed in game since the last import shows
/// as old.
pub fn saved_note(path: &Path, saved: SystemTime, now: SystemTime) -> String {
    let name = path
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    // A time ahead of now (a clock moved): "just now".
    let secs = now.duration_since(saved).map(|d| d.as_secs()).unwrap_or(0);
    format!("{name}, last saved {}", pricer_core::history::ago(secs))
}

/// Where Path of Building's calculations run from (`pob --dps`).
pub struct CalcPlace {
    /// Where PoB keeps its settings for us.
    pub calc_dir: PathBuf,
    /// The skill to be told by (empty: the build's own main skill).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub skill: String,
}

/// `poe2-pricer pob`: the build's character and gear, and with an item,
/// how it compares (and with `calc`, what PoB's own calculation says).
pub fn run(
    setting: &str,
    file: Option<&Path>,
    item: Option<&Path>,
    json: bool,
    calc: Option<CalcPlace>,
) -> Result<()> {
    let (path, build) = match file {
        Some(f) => (f.to_owned(), Arc::new(load(f)?)),
        None => {
            let mut watched = Watched::default();
            let build = watched
                .current(setting)
                .with_context(|| watched.problem.clone().unwrap_or_default() + CLI_NO_BUILD)?;
            (watched.path().unwrap_or(Path::new("")).to_owned(), build)
        }
    };
    let parsed = item.map(crate::parse_file).transpose()?;
    let compared = parsed.as_ref().map(|i| pob::compare(i, &build));
    let pob_says = match (calc, &parsed) {
        (Some(place), Some(item)) => Some(ask_pob(&place, &path, &item.copied)?),
        _ => None,
    };
    if json {
        let worn: Vec<_> = build
            .equipped()
            .into_iter()
            .map(|(slot, item)| serde_json::json!({ "slot": slot, "item": item }))
            .collect();
        let out = serde_json::json!({
            "file": path,
            "level": build.level,
            "class": build.class,
            "ascendancy": build.ascendancy,
            "stats": build.stats,
            "equipped": worn,
            "compared": compared,
            "pob": pob_says.as_ref().map(|(b, slots)| serde_json::json!({ "build": b, "slots": slots })),
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    println!("build: {}", path.display());
    if let Ok(saved) = std::fs::metadata(&path).and_then(|m| m.modified()) {
        println!("{}", saved_note(&path, saved, SystemTime::now()));
    }
    println!("{}", character(&build));
    for (slot, item) in build.equipped() {
        println!("  {slot:<12} {}", item.title());
    }
    if let Some(compared) = compared {
        if compared.is_empty() {
            println!("\nnothing worn to compare it with");
        }
        for y in compared {
            println!("\nvs your {} ({}):", y.slot, y.item.title());
            if y.deltas.is_empty() {
                println!("  {}", pob::NO_TOTALS_CHANGE);
            }
            for d in &y.deltas {
                match &d.note {
                    Some(n) => println!("  {} ({n})", d.text()),
                    None => println!("  {}", d.text()),
                }
            }
        }
    }
    if let Some((b, slots)) = pob_says {
        let skill = b.main_name().unwrap_or("the main skill");
        let whose = if b.minion { " (its minion)" } else { "" };
        println!("\nPath of Building, for {skill}{whose}:");
        if b.skills.len() > 1 {
            let names: Vec<&str> = b.skills.iter().map(|s| s.name.as_str()).collect();
            println!("  (the build's skills, for --skill: {})", names.join(", "));
        }
        if slots.is_empty() {
            println!("  no slot takes it");
        }
        for s in slots {
            let replacing = s
                .replacing
                .as_deref()
                .map(|r| format!(", replacing {r}"))
                .unwrap_or_default();
            let dps = s.dps_text().map(|d| format!(": {d}")).unwrap_or_default();
            println!("  in {}{replacing}{dps}", s.slot);
            for line in &s.lines {
                println!("    {}", line.text);
            }
        }
    }
    Ok(())
}

/// The build file a command works on: `--file`, else the one the overlay
/// would use ([`place`]).
fn build_path(setting: &str, file: Option<&Path>) -> Result<PathBuf> {
    Ok(match file {
        Some(f) => f.to_owned(),
        None => {
            let mut watched = Watched::default();
            watched
                .current(setting)
                .with_context(|| watched.problem.clone().unwrap_or_default() + CLI_NO_BUILD)?;
            watched.path().unwrap_or(Path::new("")).to_owned()
        }
    })
}

/// The build's name as PoB has it (its file's name without `.xml`), which
/// is the name the in-game planner's file goes by.
pub fn build_name(setting: &str, file: Option<&Path>) -> Result<String> {
    let path = build_path(setting, file)?;
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .with_context(|| format!("no build name in {}", path.display()))
}

/// `planner`: the build, with its plan, written for PoE2's in-game Build
/// Planner (to `out`, or the game's folder).
pub fn planner(
    setting: &str,
    file: Option<&Path>,
    place: &CalcPlace,
    name: Option<&str>,
    out: Option<&Path>,
) -> Result<()> {
    let path = build_path(setting, file)?;
    let dir = crate::pob_calc::resolve(place.calc_dir.parent().unwrap_or(&place.calc_dir))?;
    let mut calc = crate::pob_calc::Calc::start(&dir, &place.calc_dir)?;
    calc.load(&path)?;
    println!("build: {}", path.display());
    if calc.edits().unsaved {
        // The plan is what's sent: that's how an optimizer result (put in
        // the plan) reaches the game without touching the build's file.
        println!("  with its plan (edits not saved)");
    }
    let made = calc.planner(name)?;
    let sent = crate::planner::write(&made, out)?;
    println!("{}", sent.line());
    println!("  {}", sent.path.display());
    Ok(())
}

/// `pob-edit`: the changes made in turn to the build in PoB's memory, each
/// with PoB's lines for what it does; then saved if `save` (`Some(anyway)`).
pub fn edit(
    setting: &str,
    file: Option<&Path>,
    place: &CalcPlace,
    changes: &[String],
    save: Option<bool>,
    drop: bool,
) -> Result<()> {
    let path = build_path(setting, file)?;
    // Every change read before PoB starts: a typo costs nothing.
    let steps = changes
        .iter()
        .map(|c| match c.trim() {
            "undo" | "redo" => Ok(None),
            text => serde_json::from_str::<pob::Change>(text)
                .map(Some)
                .with_context(|| format!("the change {text}")),
        })
        .collect::<Result<Vec<_>>>()?;
    let dir = crate::pob_calc::resolve(place.calc_dir.parent().unwrap_or(&place.calc_dir))?;
    let mut calc = crate::pob_calc::Calc::start(&dir, &place.calc_dir)?;
    let mut start = calc.load(&path)?.clone();
    println!("build: {}", path.display());
    if calc.edits().unsaved {
        if drop {
            start = calc.drop_plan()?.clone();
            println!("  the plan on it dropped");
        } else {
            println!("  with its plan (edits not saved; --drop drops it)");
        }
    }
    let main = start.skill_named(&place.skill);
    let numbers = |b: &pob::CalcBuild| {
        let dps = match (b.dps, b.dps_stat.as_deref()) {
            (Some(v), Some(stat)) => format!("{} {stat}", pob::dps_number(v)),
            _ => "no DPS".to_owned(),
        };
        let life = b.life.map(|l| format!(", {l:.0} life")).unwrap_or_default();
        format!("{dps}{life}")
    };
    println!("  {}", numbers(&start));
    for (text, step) in changes.iter().zip(steps) {
        let edited = match step {
            Some(change) => calc.edit(&change, main),
            None if text.trim() == "undo" => calc.undo(main),
            None => calc.redo(main),
        }
        .with_context(|| format!("the change {}", text.trim()))?;
        println!("{}: {}", text.trim(), numbers(&edited.build));
        for line in &edited.lines {
            println!("    {}", line.text);
        }
    }
    match save {
        Some(anyway) => {
            let backup = calc.save(anyway)?;
            println!(
                "saved {} (the old one: {})",
                path.display(),
                backup.display()
            );
        }
        None => {
            let edits = calc.edits();
            if edits.unsaved {
                println!(
                    "not saved: kept as the build's plan (--save writes it, --drop drops it); \
                     {} edits to undo",
                    edits.undo
                );
            }
        }
    }
    Ok(())
}

/// Path of Building's own answer for the item: its build summary and each
/// slot's changes.
fn ask_pob(
    place: &CalcPlace,
    build: &Path,
    item_text: &str,
) -> Result<(pob::CalcBuild, Vec<pob::CalcSlot>)> {
    let dir = crate::pob_calc::resolve(place.calc_dir.parent().unwrap_or(&place.calc_dir))?;
    let mut calc = crate::pob_calc::Calc::start(&dir, &place.calc_dir)?;
    let main = calc.load(build)?.skill_named(&place.skill);
    if main.is_none() && !place.skill.trim().is_empty() {
        tracing::warn!(skill = %place.skill, "the build has no such skill: its main skill is used");
    }
    let (slots, b) = calc.compare(item_text, main)?;
    Ok((b, slots))
}

/// `level 92 Witchhunter (Mercenary) · 2450 life · res 75/75/75/-3`.
pub fn character(build: &Build) -> String {
    let mut parts = Vec::new();
    let who = match (&build.ascendancy, &build.class) {
        (Some(a), Some(c)) => format!("{a} ({c})"),
        (None, Some(c)) => c.clone(),
        _ => "character".to_owned(),
    };
    parts.push(match build.level {
        Some(l) => format!("level {l} {who}"),
        None => who,
    });
    if let Some(life) = build.stat("Life") {
        parts.push(format!("{life:.0} life"));
    }
    if let Some(es) = build.stat("EnergyShield").filter(|v| *v > 0.0) {
        parts.push(format!("{es:.0} ES"));
    }
    let res: Vec<String> = ["Fire", "Cold", "Lightning", "Chaos"]
        .iter()
        .filter_map(|e| build.stat(&format!("{e}Resist")))
        .map(|v| format!("{v:.0}"))
        .collect();
    if res.len() == 4 {
        parts.push(format!("res {}", res.join("/")));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/pob/build.xml");

    fn touch(path: &Path, secs_from_now: u64) {
        let t = SystemTime::now() + std::time::Duration::from_secs(secs_from_now);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }

    #[test]
    fn a_folder_s_newest_build_with_gear_on() {
        let dir = tempfile::tempdir().unwrap();
        let geared = dir.path().join("geared.xml");
        std::fs::copy(FIXTURE, &geared).unwrap();
        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        // Newer, but nothing worn: not chosen.
        let empty = sub.join("new.xml");
        std::fs::write(
            &empty,
            "<PathOfBuilding2><Build level=\"1\"/></PathOfBuilding2>",
        )
        .unwrap();
        touch(&empty, 60);
        std::fs::write(sub.join("notes.txt"), "not a build").unwrap();
        let folder = dir.path().to_str().unwrap();
        let listed: Vec<PathBuf> = candidates(folder).into_iter().map(|(p, _)| p).collect();
        assert_eq!(listed, vec![empty.clone(), geared.clone()]);
        let mut w = Watched::default();
        assert_eq!(w.current(folder).unwrap().level, Some(90));
        assert_eq!(w.path(), Some(geared.as_path()));
        // A file named is used even with nothing worn.
        let mut w = Watched::default();
        assert_eq!(w.current(empty.to_str().unwrap()).unwrap().level, Some(1));
        assert!(candidates(&format!("{folder}/missing")).is_empty());
    }

    /// Ches (2026-12-23: Next passives "takes a while to calculate now"):
    /// each import wrote the same build again, and the passives' numbers
    /// started over, as they went by the file's time.
    #[test]
    fn a_build_written_again_the_same_keeps_its_print() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("build.xml");
        std::fs::copy(FIXTURE, &path).unwrap();
        let setting = path.to_str().unwrap();
        let mut w = Watched::default();
        w.current(setting).unwrap();
        let (saved, print) = (w.saved(), w.print());
        assert!(print.is_some());
        touch(&path, 60);
        w.current(setting).unwrap();
        assert_ne!(w.saved(), saved, "written again");
        assert_eq!(w.print(), print, "but it says the same");
        // A level gained is a change.
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text.replace("level=\"90\"", "level=\"91\"")).unwrap();
        touch(&path, 120);
        assert_eq!(w.current(setting).unwrap().level, Some(91));
        assert_ne!(w.print(), print);
    }

    #[test]
    fn the_build_of_the_character_playing_comes_first() {
        let dir = tempfile::tempdir().unwrap();
        let fixture = std::fs::read_to_string(FIXTURE).unwrap();
        let of = |name: &str| {
            fixture.replace(
                "<Import exportParty=\"false\"/>",
                &format!(
                    "<Import exportParty=\"false\" lastCharacterHash=\"{}\"/>",
                    pricer_net::account::character_hash(name)
                ),
            )
        };
        let shadow = dir.path().join("Poison Shadow.xml");
        std::fs::write(&shadow, of("PoisonShadow")).unwrap();
        let ranger = dir.path().join("Bleed Ranger.xml");
        std::fs::write(&ranger, of("BleedRanger")).unwrap();
        touch(&ranger, 60);
        let folder = dir.path().to_str().unwrap();
        // Nobody playing: the newest.
        let mut w = Watched::default();
        w.current(folder).unwrap();
        assert_eq!(w.path(), Some(ranger.as_path()));
        // The Shadow playing: its build, though older.
        w.playing = Some("PoisonShadow".into());
        w.current(folder).unwrap();
        assert_eq!(w.path(), Some(shadow.as_path()));
        // A character with no build: the newest with gear on.
        w.playing = Some("NewWitch".into());
        w.current(folder).unwrap();
        assert_eq!(w.path(), Some(ranger.as_path()));
    }

    /// Ches (2026-12-23): nothing may assume PoB is installed. A first
    /// character's build used to go into a PoB folder made for it.
    #[test]
    fn without_pob_s_folder_builds_go_in_the_app_s_own() {
        let dir = tempfile::tempdir().unwrap();
        let pob_s = dir.path().join("Path of Building (PoE2)").join("Builds");
        let own = dir.path().join("poe2-pricer").join("builds");
        let new = || new_builds_folder(Some(pob_s.clone()), Some(own.clone()));
        assert_eq!(new(), Some(own.clone()));
        // Builds already in PoB's folder: new ones go beside them.
        std::fs::create_dir_all(&pob_s).unwrap();
        assert_eq!(new(), Some(pob_s.clone()));
        // Both are looked in, so neither's builds are lost.
        std::fs::create_dir_all(&own).unwrap();
        std::fs::copy(FIXTURE, pob_s.join("old.xml")).unwrap();
        std::fs::copy(FIXTURE, own.join("new.xml")).unwrap();
        assert_eq!(candidates_in(vec![pob_s, own]).len(), 2);
    }

    #[test]
    fn no_build_says_how_to_get_one_from_the_app() {
        let out = no_build_advice(None, false);
        assert!(
            out.starts_with("No build for your character yet. Sign in"),
            "{out}"
        );
        let named = no_build_advice(Some("no build at Z:/x.xml"), true);
        assert_eq!(
            named,
            "No build at Z:/x.xml. Import your character and the app makes their build."
        );
        for text in [out, named] {
            assert!(!text.contains("Path of Building"), "{text}");
        }
    }

    #[test]
    fn a_file_named_gives_way_to_the_build_of_the_character_playing() {
        let dir = tempfile::tempdir().unwrap();
        let fixture = std::fs::read_to_string(FIXTURE).unwrap();
        let of = |name: &str| {
            fixture.replace(
                "<Import exportParty=\"false\"/>",
                &format!(
                    "<Import exportParty=\"false\" lastCharacterHash=\"{}\"/>",
                    pricer_net::account::character_hash(name)
                ),
            )
        };
        let shadow = dir.path().join("Poison Shadow.xml");
        std::fs::write(&shadow, of("PoisonShadow")).unwrap();
        let ranger = dir.path().join("Bleed Ranger.xml");
        std::fs::write(&ranger, of("BleedRanger")).unwrap();
        let named = shadow.to_str().unwrap();
        let mut w = Watched::default();
        w.current(named).unwrap();
        assert_eq!(w.path(), Some(shadow.as_path()));
        // Another character playing: theirs, from the named file's folder.
        w.playing = Some("BleedRanger".into());
        w.current(named).unwrap();
        assert_eq!(w.path(), Some(ranger.as_path()));
        assert_eq!(
            w.theirs(named, "BleedRanger").map(|t| t.0),
            Some(ranger.clone())
        );
        // One with none: the file named, as before.
        w.playing = Some("NewWitch".into());
        w.current(named).unwrap();
        assert_eq!(w.path(), Some(shadow.as_path()));
        assert!(w.theirs(named, "NewWitch").is_none());
        // Where a new character's build goes: beside, never over another.
        assert_eq!(builds_folder(named), Some(dir.path().to_owned()));
        // Beside a file that's gone too, not in a folder named after it.
        let gone = dir.path().join("Gone.xml");
        assert_eq!(
            builds_folder(gone.to_str().unwrap()),
            Some(dir.path().to_owned())
        );
        assert_eq!(
            builds_folder(dir.path().to_str().unwrap()),
            Some(dir.path().to_owned())
        );
        assert_eq!(
            new_build_path(dir.path(), "NewWitch"),
            dir.path().join("NewWitch.xml")
        );
        std::fs::write(dir.path().join("NewWitch.xml"), "x").unwrap();
        assert_eq!(
            new_build_path(dir.path(), "NewWitch"),
            dir.path().join("NewWitch (2).xml")
        );
        assert_eq!(
            new_build_path(dir.path(), "../..\\x:y"),
            dir.path().join("xy.xml")
        );
        assert_eq!(
            new_build_path(dir.path(), "/.."),
            dir.path().join("Character.xml")
        );
    }

    #[test]
    fn the_build_s_name_and_when_it_was_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Poison Shadow.xml");
        std::fs::copy(FIXTURE, &path).unwrap();
        let mut w = Watched::default();
        assert_eq!(w.saved(), None);
        w.current(path.to_str().unwrap()).unwrap();
        let saved = w.saved().unwrap();
        assert_eq!(saved, std::fs::metadata(&path).unwrap().modified().unwrap());
        let day = std::time::Duration::from_secs(86_400);
        assert_eq!(
            saved_note(&path, saved, saved + 2 * day),
            "Poison Shadow, last saved 2 days ago"
        );
        assert_eq!(
            saved_note(&path, saved, saved + day / 24),
            "Poison Shadow, last saved 1 h ago"
        );
        // A clock behind the file's time.
        assert_eq!(
            saved_note(&path, saved + day, saved),
            "Poison Shadow, last saved just now"
        );
        // A newer save is what it says.
        touch(&path, 60);
        w.current(path.to_str().unwrap()).unwrap();
        assert!(w.saved().unwrap() > saved);
    }

    #[test]
    fn the_build_is_read_again_when_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.xml");
        std::fs::copy(FIXTURE, &path).unwrap();
        let setting = path.to_str().unwrap();
        let mut w = Watched::default();
        let first = w.current(setting).unwrap();
        assert_eq!(first.level, Some(90));
        // Unchanged: the same build, not read again.
        assert!(Arc::ptr_eq(&first, &w.current(setting).unwrap()));
        // Saved again with another level.
        let text = std::fs::read_to_string(FIXTURE)
            .unwrap()
            .replace("level=\"90\"", "level=\"91\"");
        std::fs::write(&path, text).unwrap();
        touch(&path, 60);
        assert_eq!(w.current(setting).unwrap().level, Some(91));
        // Broken: none, and why.
        std::fs::write(&path, "<Other/>").unwrap();
        touch(&path, 120);
        assert!(w.current(setting).is_none());
        assert!(
            w.problem
                .as_deref()
                .unwrap()
                .contains("not a Path of Building build")
        );
    }

    #[test]
    fn pob_s_settings_file_is_never_a_build() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Builds")).unwrap();
        let build = dir.path().join("Builds").join("b.xml");
        std::fs::copy(FIXTURE, &build).unwrap();
        // Newer, and built like a build: still left out, never opened.
        let settings = dir.path().join("SETTINGS.xml");
        std::fs::copy(FIXTURE, &settings).unwrap();
        touch(&settings, 60);
        // A sync's copy of it, beside it: left out too.
        let copy = dir.path().join("Settings-DESKTOP.xml");
        std::fs::copy(FIXTURE, &copy).unwrap();
        touch(&copy, 90);
        let folder = dir.path().to_str().unwrap();
        let listed: Vec<PathBuf> = candidates(folder).into_iter().map(|(p, _)| p).collect();
        assert_eq!(listed, vec![build]);
        assert!(candidates(settings.to_str().unwrap()).is_empty());
        // Nor by another spelling, nor through `--file`.
        let s = settings.to_str().unwrap();
        let mut others = vec![s.to_owned()];
        if cfg!(windows) {
            others.extend([format!("{s}."), format!("{s} "), format!("{s}::$DATA")]);
        }
        for other in others {
            assert!(candidates(&other).is_empty(), "{other}");
            let err = load(Path::new(&other)).unwrap_err().to_string();
            assert!(err.contains("settings file"), "{other}: {err}");
        }
        let err = load(&settings).unwrap_err().to_string();
        assert!(err.contains("settings file"), "{err}");
    }

    #[test]
    fn the_character_line() {
        let build = load(Path::new(FIXTURE)).unwrap();
        assert_eq!(
            character(&build),
            "level 90 Witchhunter (Mercenary) · 2450 life · res 75/75/75/-3"
        );
    }
}
