//! The loot filter, put together and written: NeverSink's file (fetched and
//! kept in the cache), poe.ninja's prices, the player's settings
//! (`loot_filter.json` beside the config), and `pricer_core::loot_filter`'s
//! rules, written to the game's filter folder for the game to load.
//!
//! The game reads the file when the player picks it in Options > Game >
//! Item Filter (or reloads it there). With "Reload it in the game" on, the
//! overlay tells it to after the next loading screen (`gui/loot_filter.rs`,
//! CLAUDE.md rule 1); nothing here sends the game anything.
//!
//! `poe2-pricer loot-filter` runs one update from the command line; the
//! overlay's Loot filter window runs them on its schedule.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, anyhow};
use pricer_core::Config;
use pricer_core::loot_filter::{self, Settings, Stats};

use crate::config_file::write_atomically;

/// Names another folder to write the filter to (the harness and tests: the
/// player's own game folder is never written by them).
pub const DIR_VAR: &str = "POE2_PRICER_FILTER_DIR";
/// Points the NeverSink download at a stand-in (mock_sites.py serves one at
/// `/neversink/`).
pub const NEVERSINK_VAR: &str = "POE2_PRICER_NEVERSINK_URL";
/// The settings' file, beside the config.
const SETTINGS_FILE: &str = "loot_filter.json";

/// Where the settings are kept: beside the config file.
pub fn settings_path(config_file: &Path) -> PathBuf {
    config_file
        .parent()
        .map_or_else(|| PathBuf::from(SETTINGS_FILE), |d| d.join(SETTINGS_FILE))
}

/// The kept settings; the defaults when there are none. A file that doesn't
/// read gives the defaults too, with a warning, and is left as it is on
/// disk until the player saves (so a hand edit with a typo isn't lost).
pub fn load_settings(path: &Path) -> Settings {
    match std::fs::read_to_string(path) {
        Ok(text) => Settings::from_json(&text).unwrap_or_else(|e| {
            tracing::warn!(error = %e, path = %path.display(), "loot filter settings don't read; using the defaults");
            Settings::default()
        }),
        Err(_) => Settings::default(),
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn save_settings(path: &Path, settings: &Settings) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    write_atomically(path, settings.to_json().as_bytes())
}

/// The game's filter folder: `Documents\My Games\Path of Exile 2` (where
/// the game lists filters from), or the folder [`DIR_VAR`] names.
/// `Documents` is the known folder, so a Documents moved to OneDrive or
/// another drive is found too.
pub fn filter_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(DIR_VAR).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let docs = directories::UserDirs::new()?.document_dir()?.to_path_buf();
    Some(docs.join("My Games").join("Path of Exile 2"))
}

/// What an update did.
#[derive(Debug, Clone)]
pub struct Written {
    /// The file written.
    pub path: PathBuf,
    pub stats: Stats,
    pub league: String,
    /// When it was written.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub at: SystemTime,
    /// poe.ninja categories it lacked this time.
    pub missing: Vec<String>,
    /// Why NeverSink's file is an old copy, when it is.
    pub neversink_stale: Option<String>,
    /// Where the exceptional bases' prices came from, and how many.
    pub exceptional_source: crate::exceptional_scan::Source,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub exceptional_prices: usize,
    /// Why MrW's published scan couldn't be refreshed, when it couldn't.
    pub exceptional_stale: Option<String>,
    /// Our own slow scan should run (MrW's prices aren't current).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub scan_due: bool,
    /// The stackables poe.ninja priced, uncut gems aside (they have their
    /// own sliders): the window lists them under their kinds so each can be
    /// shown or hidden by name.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub currency: Vec<pricer_core::loot_filter::prices::CurrencyPrice>,
}

impl Written {
    /// One line for the window and the CLI.
    pub fn summary(&self) -> String {
        let s = &self.stats;
        use crate::exceptional_scan::Source;
        let from = match self.exceptional_source {
            Source::Shared => "MrW's scan",
            Source::Own => "our own scan",
            Source::None => "no prices yet",
        };
        format!(
            "{} valuable and {} cheap stackables, {} valuable and {} cheap unique bases, \
             {} valuable and {} cheap exceptional bases ({from}), {} stack rules ({} league)",
            s.valuable_currency,
            s.cheap_currency,
            s.valuable_uniques,
            s.cheap_uniques,
            s.valuable_exceptional,
            s.cheap_exceptional,
            s.stack_rules,
            self.league
        )
    }

    /// The notes worth the player's eye: names the game wouldn't know,
    /// categories missing, an old NeverSink, the rules' own warnings.
    pub fn notes(&self) -> Vec<String> {
        let mut out = self.stats.warnings.clone();
        if !self.stats.unknown_names.is_empty() {
            out.push(format!(
                "Left out {} name(s) the game wouldn't know (it refuses a filter naming one): {}",
                self.stats.unknown_names.len(),
                self.stats.unknown_names.join(", ")
            ));
        }
        if !self.missing.is_empty() {
            out.push(format!(
                "poe.ninja didn't give {} this time: those items are left to NeverSink.",
                self.missing.join(", ")
            ));
        }
        if let Some(why) = &self.neversink_stale {
            out.push(format!("Using the kept copy of NeverSink's filter: {why}"));
        }
        if let Some(why) = &self.exceptional_stale {
            out.push(format!(
                "MrW's published base prices weren't refreshed: {why}"
            ));
        }
        out
    }
}

/// One update: NeverSink's file (kept 6 hours), poe.ninja's prices (each
/// answer kept an hour), the rules, the file written to `out` (default: the
/// game's folder, named by the settings). Blocking: it runs its own small
/// runtime, from the CLI or the overlay's worker thread.
pub fn update(
    config: &Config,
    cache_dir: &Path,
    settings: &Settings,
    out: Option<&Path>,
) -> Result<Written> {
    let contact = config.contact().ok_or_else(|| {
        anyhow!(
            "set contact_email in the Settings first: every request names the app and its contact"
        )
    })?;
    let path = match out {
        Some(p) => p.to_path_buf(),
        None => filter_dir()
            .ok_or_else(|| anyhow!("couldn't find the Documents folder for the game's filters"))?
            .join(format!("{}.filter", settings.filter_name)),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the network runtime")?;
    let pricer = pricer_net::Pricer::new(config, cache_dir, &crate::check::endpoints())?;
    let neversink_base = std::env::var(NEVERSINK_VAR)
        .ok()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| pricer_net::neversink::RAW_BASE.to_owned());
    let (copy, mut prices, (shared, exceptional_stale)) = runtime.block_on(async {
        let copy = pricer_net::neversink::ensure(
            contact,
            &neversink_base,
            &settings.neversink_file(),
            &cache_dir.join("neversink"),
        )
        .await
        .context("getting NeverSink's filter")?;
        let prices = pricer
            .loot_filter_prices()
            .await
            .context("getting poe.ninja's prices")?;
        let shared =
            crate::exceptional_scan::shared_prices(contact, cache_dir, &prices.league).await;
        anyhow::Ok((copy, prices, shared))
    })?;
    let at = SystemTime::now();
    // MrW's published prices while current, else our own scan's.
    let own = crate::exceptional_scan::OwnScan::load(cache_dir);
    let scan_due = crate::exceptional_scan::sweep_due(&shared, &own, &prices.league, at);
    let (exceptional, exceptional_source) =
        crate::exceptional_scan::choose(shared, &own, &prices.league, at);
    let max_age = match exceptional_source {
        crate::exceptional_scan::Source::Own => {
            pricer_core::loot_filter::exceptional::MAX_AGE_TO_HIDE_OWN
        }
        _ => pricer_core::loot_filter::exceptional::MAX_AGE_TO_HIDE_SHARED,
    };
    let exceptional_prices = exceptional.len();
    prices.prices.set_exceptional(exceptional, at, max_age);
    let (text, stats) = loot_filter::build(
        settings,
        &prices.prices,
        &copy.text,
        &loot_filter::utc_text(at),
    );
    let kinds = pricer_core::loot_filter::prices::currency_kinds();
    let currency = prices
        .prices
        .currency
        .iter()
        .filter(|c| kinds.contains(&c.category.as_str()))
        .cloned()
        .collect();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    write_atomically(&path, text.as_bytes())
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(Written {
        path,
        stats,
        league: prices.league,
        at,
        missing: prices.missing,
        neversink_stale: copy.stale.map(|e| e.to_string()),
        exceptional_source,
        exceptional_prices,
        exceptional_stale,
        scan_due,
        currency,
    })
}

/// NeverSink's filter as last kept (the bases our scan prices come from
/// its exceptional tiers), fetched first when none is kept.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn kept_neversink(cache_dir: &Path, settings: &Settings) -> Option<String> {
    std::fs::read_to_string(cache_dir.join("neversink").join(settings.neversink_file())).ok()
}

/// `poe2-pricer loot-filter --scan-bases`: one sweep of our own scan in
/// the foreground, its progress printed.
pub fn scan_bases(config: &Config, config_file: &Path, cache_dir: &Path) -> Result<()> {
    let settings = load_settings(&settings_path(config_file));
    if kept_neversink(cache_dir, &settings).is_none() {
        // Writing once fetches and keeps it.
        update(
            config,
            cache_dir,
            &settings,
            Some(&cache_dir.join("loot_filter").join("scratch.filter")),
        )?;
    }
    let neversink = kept_neversink(cache_dir, &settings)
        .ok_or_else(|| anyhow!("no NeverSink filter kept to take the bases from"))?;
    let stop = std::sync::atomic::AtomicBool::new(false);
    let done = crate::exceptional_scan::sweep(config, cache_dir, &neversink, &stop, |p| {
        eprintln!(
            "exceptional bases: {}/{} priced{}",
            p.done,
            p.total,
            p.error
                .as_deref()
                .map(|e| format!(" (last error: {e})"))
                .unwrap_or_default()
        );
    })?;
    if !done.finished {
        eprintln!("the sweep stopped early; run it again to carry on");
    }
    Ok(())
}

/// `poe2-pricer loot-filter`: one update, printed.
pub fn run(
    config: &Config,
    config_file: &Path,
    cache_dir: &Path,
    out: Option<PathBuf>,
) -> Result<()> {
    let settings_file = settings_path(config_file);
    let settings = load_settings(&settings_file);
    let written = update(config, cache_dir, &settings, out.as_deref())?;
    println!("wrote {}", written.path.display());
    println!("{}", written.summary());
    for note in written.notes() {
        println!("note: {note}");
    }
    if out.is_none() {
        println!(
            "In the game: Options > Game > Item Filter, pick \"{}\" (or reload it there).",
            settings.filter_name
        );
    }
    println!("Settings: {}", settings_file.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_sit_beside_the_config_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = settings_path(&dir.path().join("config.toml"));
        assert_eq!(path, dir.path().join("loot_filter.json"));
        assert_eq!(load_settings(&path), Settings::default());
        let s = Settings {
            min_value: 42.0,
            ..Settings::default()
        };
        save_settings(&path, &s).unwrap();
        assert_eq!(load_settings(&path), s);
        // A file that doesn't read: the defaults, the file left alone.
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(load_settings(&path), Settings::default());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
    }

    #[test]
    fn nothing_is_asked_without_a_contact() {
        let dir = tempfile::tempdir().unwrap();
        let err = update(
            &Config::default(),
            dir.path(),
            &Settings::default(),
            Some(&dir.path().join("x.filter")),
        )
        .unwrap_err();
        assert!(err.to_string().contains("contact_email"), "{err}");
        assert!(!dir.path().join("x.filter").exists());
    }
}
