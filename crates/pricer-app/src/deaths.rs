//! The death journal's files, shared by the overlay's window
//! (`gui/deaths.rs`) and `poe2-pricer deaths` (for agents): `journal.json`
//! and the summaries' pictures, in the cache's `deaths` folder. What is in
//! it is `pricer_core::death`'s; the deaths come from the same reading of
//! the game's log as the Road to 100's numbers (`road.rs`).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use pricer_core::death::{Death, Journal};

use crate::icons::write_atomically;
use crate::recap::Picture;

/// Pictures kept, the newest: about 1 MB each. What was read off the older
/// ones stays.
#[cfg_attr(not(windows), allow(dead_code))]
const PICTURES: usize = 60;

pub fn folder(cache_dir: &Path) -> PathBuf {
    cache_dir.join("deaths")
}

fn journal_file(cache_dir: &Path) -> PathBuf {
    folder(cache_dir).join("journal.json")
}

/// The journal kept; none before the first is. A damaged one is set aside
/// rather than written over: what was read off the pictures can't be had
/// again, unlike the deaths.
pub fn load(cache_dir: &Path) -> Option<Journal> {
    let path = journal_file(cache_dir);
    let bytes = std::fs::read(&path).ok()?;
    match serde_json::from_slice(&bytes) {
        Ok(journal) => Some(journal),
        Err(e) => {
            tracing::warn!(error = %e, "the death journal is damaged; it starts over");
            let _ = std::fs::rename(&path, path.with_extension("damaged.json"));
            None
        }
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn save(cache_dir: &Path, journal: &Journal) -> Result<()> {
    std::fs::create_dir_all(folder(cache_dir))
        .with_context(|| format!("creating {}", folder(cache_dir).display()))?;
    write_atomically(
        &journal_file(cache_dir),
        &serde_json::to_vec_pretty(journal)?,
    )
}

/// A death's picture file: its time, in a name Windows takes.
#[cfg_attr(not(windows), allow(dead_code))]
fn picture_name(death: &pricer_core::death::Key) -> String {
    let when: String = death
        .0
        .to_string()
        .chars()
        .map(|c| if c.is_ascii_digit() { c } else { '-' })
        .collect();
    format!("{when}.png")
}

/// Writes a death's picture, and deletes those past the newest
/// [`PICTURES`]; its file name.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn save_picture(
    cache_dir: &Path,
    death: &pricer_core::death::Key,
    picture: &Picture,
) -> Result<String> {
    let dir = folder(cache_dir);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let png = pricer_bundle::dds::to_png(&pricer_bundle::dds::Image {
        width: picture.width,
        height: picture.height,
        rgba: picture.rgba.clone(),
    })?;
    let name = picture_name(death);
    write_atomically(&dir.join(&name), &png)?;
    // Named by their time, so the oldest sort first.
    let mut all: Vec<PathBuf> = std::fs::read_dir(&dir)?
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    all.sort();
    for old in &all[..all.len().saturating_sub(PICTURES)] {
        let _ = std::fs::remove_file(old);
    }
    Ok(name)
}

/// Every death in the log, read from its start: for a journal begun after
/// the Road to 100 had read the log already.
pub fn from_log(log: &Path, cache_dir: &Path) -> Result<Vec<Death>> {
    let mut kept = crate::road::Kept::default();
    if let Some(list) = crate::campaign::load_account(cache_dir) {
        kept.account(&list, false);
    }
    kept.catch_up(log)?;
    Ok(kept.road.take_deaths())
}

/// `poe2-pricer deaths`: a character's deaths as JSON, newest first, and
/// what they have in common. Writes nothing.
pub fn run(
    game_dir: &str,
    cache_dir: &Path,
    file: Option<PathBuf>,
    character: Option<&str>,
) -> Result<()> {
    let mut journal = load(cache_dir).unwrap_or_default();
    let log = file.or_else(|| crate::campaign::find_log(game_dir));
    if let Some(log) = &log {
        for death in from_log(log, cache_dir)? {
            journal.add(death);
        }
    }
    let name = character
        .map(str::to_owned)
        .or_else(|| journal.characters().first().map(|n| (*n).to_owned()))
        .context("no deaths known: give --file if the game's log wasn't found")?;
    let deaths: Vec<&Death> = journal.of(&name).collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "character": name,
            "pattern": journal.pattern(&name),
            "pictures": folder(cache_dir),
            "deaths": deaths,
        }))?
    );
    Ok(())
}

/// `poe2-pricer deaths --picture FILE`: what is read in a picture of a
/// Death Summary, as the overlay reads it.
#[cfg(windows)]
pub fn read_picture(file: &Path) -> Result<()> {
    let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    let ([width, height], rgba) = crate::gui::png_rgba(&bytes).map_err(anyhow::Error::msg)?;
    let picture = Picture {
        width,
        height,
        rgba,
    };
    match crate::recap::read(&picture) {
        Ok((recap, _)) => println!("{}", serde_json::to_string_pretty(&recap)?),
        Err(problem) => anyhow::bail!("{problem}"),
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn read_picture(_file: &Path) -> Result<()> {
    anyhow::bail!("reading a picture needs Windows' own text reading")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(dir: &Path) -> PathBuf {
        let path = dir.join("Client.txt");
        let lines = [
            "10:00:00 : Hero (Assassin) is now level 92",
            "10:01:00 Generating level 79 area \"MapOasis\" with seed 5",
            "10:05:00 : Hero has been slain.",
            "10:06:00 : Hero has been slain.",
        ];
        let text: String = lines
            .iter()
            .map(|l| {
                let (time, message) = l.split_once(' ').unwrap();
                format!("2026/12/25 {time} 1 a [INFO Client 1] {message}\r\n")
            })
            .collect();
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn deaths_from_before_the_journal_are_found_in_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let deaths = from_log(&log(dir.path()), dir.path()).unwrap();
        assert_eq!(deaths.len(), 2);
        assert_eq!((deaths[0].level, deaths[0].area_level), (Some(92), 79));
    }

    #[test]
    fn the_journal_and_its_newest_pictures_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).is_none());
        let mut journal = Journal::default();
        for d in from_log(&log(dir.path()), dir.path()).unwrap() {
            journal.add(d);
        }
        save(dir.path(), &journal).unwrap();
        assert_eq!(load(dir.path()), Some(journal.clone()));

        let picture = Picture {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
        };
        let mut key = journal.deaths[0].key();
        let mut names = Vec::new();
        for n in 0..PICTURES + 2 {
            (key.0.hour, key.0.minute) = ((n / 60) as u8, (n % 60) as u8);
            names.push(save_picture(dir.path(), &key, &picture).unwrap());
        }
        assert_eq!(names[0], "2026-12-25-00-00-00.png");
        let there = |name: &String| folder(dir.path()).join(name).exists();
        assert_eq!(names.iter().filter(|n| there(n)).count(), PICTURES);
        assert!(!there(&names[0]) && there(names.last().unwrap()));
    }

    #[test]
    fn a_damaged_journal_is_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(folder(dir.path())).unwrap();
        std::fs::write(journal_file(dir.path()), "{").unwrap();
        assert!(load(dir.path()).is_none());
        assert!(folder(dir.path()).join("journal.damaged.json").exists());
    }
}
