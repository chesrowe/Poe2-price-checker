//! The map tracker's file (`maps.json` in the cache), shared by the
//! overlay's tab (`gui/maps.rs`) and `poe2-pricer maps` (for agents). What
//! is in it is `pricer_core::maps`'s; the runs come from the same reading of
//! the game's log as the Road to 100's numbers (`road.rs`).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use pricer_core::maps::{self, Journal, Run, Sort};

fn file(cache_dir: &Path) -> PathBuf {
    cache_dir.join("maps.json")
}

/// The runs kept; none before the first are. A damaged file is set aside
/// rather than written over: the waystones and the experience can't be had
/// from the log again.
pub fn load(cache_dir: &Path) -> Option<Journal> {
    let path = file(cache_dir);
    let bytes = std::fs::read(&path).ok()?;
    match serde_json::from_slice(&bytes) {
        Ok(journal) => Some(journal),
        Err(e) => {
            tracing::warn!(error = %e, "the map tracker's file is damaged; it starts over");
            let _ = std::fs::rename(&path, path.with_extension("damaged.json"));
            None
        }
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn save(cache_dir: &Path, journal: &Journal) -> Result<()> {
    std::fs::create_dir_all(cache_dir)
        .with_context(|| format!("creating {}", cache_dir.display()))?;
    crate::icons::write_atomically(&file(cache_dir), &serde_json::to_vec(journal)?)
}

/// `poe2-pricer maps`: what the tab shows, as JSON. Writes nothing.
pub fn run(
    game_dir: &str,
    cache_dir: &Path,
    log: Option<PathBuf>,
    character: Option<&str>,
) -> Result<()> {
    let mut journal = load(cache_dir).unwrap_or_default();
    if let Some(log) = log.or_else(|| crate::campaign::find_log(game_dir)) {
        for run in crate::road::from_log(&log, cache_dir)?.road.take_runs() {
            journal.put(run);
        }
    }
    let name = character
        .map(str::to_owned)
        .or_else(|| journal.characters().first().map(|n| (*n).to_owned()))
        .context("no maps known: give --file if the game's log wasn't found")?;
    let sorted = |mut groups: Vec<maps::Group>| {
        maps::sort(&mut groups, Sort::Runs);
        groups
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "character": name,
            "average": journal.whole(&name, None),
            "by_map": sorted(journal.by_map(&name, None)),
            "by_mod": sorted(journal.by_mod(&name, None)),
            "runs": journal.of(&name).collect::<Vec<&Run>>(),
        }))?
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runs_are_read_from_the_log_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("Client.txt");
        let text: String = [
            "10:00:00 : Hero (Assassin) is now level 92",
            "10:01:00 Generating level 79 area \"MapOasis\" with seed 5",
            "10:05:00 : Hero has been slain.",
            "10:07:00 Generating level 65 area \"HideoutFelled\" with seed 1",
        ]
        .iter()
        .map(|l| {
            let (time, message) = l.split_once(' ').unwrap();
            format!("2026/12/25 {time} 1 a [INFO Client 1] {message}\r\n")
        })
        .collect();
        std::fs::write(&log, text).unwrap();
        assert!(load(dir.path()).is_none());
        let mut journal = Journal::default();
        let mut whole = crate::road::from_log(&log, dir.path()).unwrap();
        for run in whole.road.take_runs() {
            journal.put(run);
        }
        let average = journal.whole("Hero", None);
        assert_eq!(
            (average.runs, average.secs, average.deaths),
            (1, 360.0, 1.0)
        );
        save(dir.path(), &journal).unwrap();
        assert_eq!(load(dir.path()), Some(journal));
        std::fs::write(file(dir.path()), "{").unwrap();
        assert!(load(dir.path()).is_none());
        assert!(dir.path().join("maps.damaged.json").exists());
    }
}
