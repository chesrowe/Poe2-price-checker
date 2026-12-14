//! Reading and writing the config file. What the file says is
//! `pricer_core::config`'s; this module only moves it to and from disk.

use std::fs;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use pricer_core::Config;

/// A config as loaded from disk.
#[derive(Debug)]
pub struct Loaded {
    pub config: Config,
    /// The file did not exist and was written with the defaults.
    pub created: bool,
    /// Keys in the file that no setting answers to.
    pub unknown_keys: Vec<String>,
}

/// Loads the config at `path`, writing the defaults there first if it doesn't exist.
pub fn load_or_create(path: &Path) -> Result<Loaded> {
    if !path.exists() {
        let config = Config::default();
        save(path, &config)?;
        return Ok(Loaded {
            config,
            created: true,
            unknown_keys: Vec::new(),
        });
    }
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let parsed = Config::from_toml(&text).with_context(|| format!("in {}", path.display()))?;
    Ok(Loaded {
        config: parsed.config,
        created: false,
        unknown_keys: parsed.unknown_keys,
    })
}

/// Writes `config` to `path`: to a temporary file beside it, flushed to disk,
/// then renamed over the old one, so a crash never leaves half a file.
pub fn save(path: &Path, config: &Config) -> Result<()> {
    config.validate()?;
    write_atomically(path, config.to_toml().as_bytes())
}

/// Saves what this program changed (`before` -> `after`) over the file as
/// it is now, so a key edited by hand while the program ran is kept. A file
/// that can't be read (gone, or broken) is written from `after`. Returns
/// what was saved, which the program uses from then on.
// Only the overlay (Windows) saves over a running config.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn save_merged(path: &Path, before: &Config, after: &Config) -> Result<Config> {
    let on_disk = fs::read_to_string(path)
        .ok()
        .and_then(|text| Config::from_toml(&text).ok())
        .map(|parsed| parsed.config);
    let config = match on_disk {
        Some(disk) => Config::merged(before, after, &disk),
        None => after.clone(),
    };
    save(path, &config)?;
    Ok(config)
}

/// Writes `bytes` to `path` the same safe way: a temporary file beside it
/// (`<name>.tmp`), flushed to disk, then renamed over the old one.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    // A name of its own (this process, this write): two writers of one
    // file, or of `a.png` and `a.json`, never share a temp file.
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}-{n}.tmp", std::process::id()));
    let tmp = std::path::PathBuf::from(tmp);
    let mut file = fs::File::create(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pricer_core::ListingStatus;

    #[test]
    fn first_load_writes_the_defaults_and_second_reads_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("config.toml");
        let first = load_or_create(&path).unwrap();
        assert!(first.created);
        assert_eq!(first.config, Config::default());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            Config::default().to_toml()
        );
        let second = load_or_create(&path).unwrap();
        assert!(!second.created);
        assert_eq!(second.config, Config::default());
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let config = Config {
            contact_email: "me@example.com".into(),
            listing_status: ListingStatus::Any,
            stat_range_pct: 0,
            ..Config::default()
        };
        save(&path, &config).unwrap();
        save(&path, &config).unwrap(); // over an existing file too
        assert_eq!(load_or_create(&path).unwrap().config, config);
        let left: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(left.is_empty(), "no temp file is left: {left:?}");
    }

    #[test]
    fn a_merged_save_keeps_the_files_own_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let running = Config::default();
        save(&path, &running).unwrap();
        // Edited by hand while the app runs.
        let text = fs::read_to_string(&path).unwrap();
        let text = text.replace("league = \"\"", "league = \"Standard\"");
        assert!(text.contains("league = \"Standard\""), "{text}");
        fs::write(&path, text).unwrap();
        // The app saves a change of its own.
        let changed = Config {
            market_y: 120,
            ..running.clone()
        };
        let saved = save_merged(&path, &running, &changed).unwrap();
        assert_eq!((saved.league.as_str(), saved.market_y), ("Standard", 120));
        assert_eq!(load_or_create(&path).unwrap().config, saved);
        // A broken file: written from the app's config.
        fs::write(&path, "league = [").unwrap();
        assert_eq!(save_merged(&path, &running, &changed).unwrap(), changed);
    }

    #[test]
    fn a_broken_file_is_an_error_naming_it_and_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "stat_range_pct = \"ten\"").unwrap();
        let err = format!("{:#}", load_or_create(&path).unwrap_err());
        assert!(err.contains("config.toml"), "{err}");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "stat_range_pct = \"ten\""
        );
    }

    #[test]
    fn an_invalid_config_is_not_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert!(
            save(
                &path,
                &Config {
                    stat_range_pct: 101,
                    ..Config::default()
                }
            )
            .is_err()
        );
        assert!(!path.exists());
    }
}
