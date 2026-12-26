//! The Road to 100's files and log reading, shared by the overlay's window
//! (`gui/road.rs`) and `poe2-pricer road` (for agents): each character's
//! experience as GGG last gave it (`account_xp.json` in the cache, written
//! by whoever fetches a character), and what the game's log says of its
//! maps, deaths and omens (`road.json`, with the place in the log reading
//! stopped). The sums are `pricer_core::road`'s.
//!
//! It reads the log beside the campaign tracker, not through it: that one
//! needs the game's quest tables, and stops without them. Who is playing
//! is the same question for both, so it is asked of the same
//! [`Tracker`], here one with no quests to look for.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use pricer_core::account::CharacterSummary;
use pricer_core::campaign::{CampaignData, Tracker};
use pricer_core::road::{self, Road};
use serde::{Deserialize, Serialize};

use crate::icons::write_atomically;

/// A character's experience as GGG's answer gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    pub level: u32,
    /// In total, from level 1.
    pub experience: u64,
    /// When it was asked (unix seconds).
    pub asked: u64,
}

pub type AllTold = BTreeMap<String, Told>;

/// Each character's experience, last asked.
pub fn told_file(cache_dir: &Path) -> PathBuf {
    cache_dir.join("account_xp.json")
}

pub fn load_told(cache_dir: &Path) -> AllTold {
    std::fs::read(told_file(cache_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// The level and experience in a whole character answer.
fn told_by(character: &serde_json::Value) -> Option<(String, u32, u64)> {
    Some((
        character.get("name")?.as_str()?.to_owned(),
        u32::try_from(character.get("level")?.as_u64()?).ok()?,
        character.get("experience")?.as_u64()?,
    ))
}

/// Keeps the experience in a whole character answer just fetched; one
/// without any changes nothing.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn keep_told(cache_dir: &Path, character: &serde_json::Value) -> Result<()> {
    // The campaign tracker's thread and an import can both be at it, and
    // the second's copy would lack what the first just put in.
    static KEEPING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _keeping = KEEPING.lock().unwrap_or_else(|e| e.into_inner());
    let Some((name, level, experience)) = told_by(character) else {
        return Ok(());
    };
    let mut all = load_told(cache_dir);
    let asked = now_unix();
    // How soon GGG's number follows the game isn't documented: the log
    // tells, should the pace ever look wrong.
    tracing::debug!(
        level,
        experience,
        moved = all.get(&name).is_none_or(|t| t.experience != experience),
        "the character's experience from GGG"
    );
    all.insert(
        name,
        Told {
            level,
            experience,
            asked,
        },
    );
    std::fs::create_dir_all(cache_dir)
        .with_context(|| format!("creating {}", cache_dir.display()))?;
    write_atomically(&told_file(cache_dir), &serde_json::to_vec_pretty(&all)?)
}

/// What is kept between runs: the road, and who is playing with the place
/// in the log. In one file, so that a line is never counted in one and
/// not the other.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    #[serde(default)]
    pub road: Road,
    #[serde(default)]
    pub who: Tracker,
}

fn kept_file(cache_dir: &Path) -> PathBuf {
    cache_dir.join("road.json")
}

/// What was kept, or a new road (a damaged file is started over).
pub fn load(cache_dir: &Path) -> Kept {
    std::fs::read(kept_file(cache_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn save(cache_dir: &Path, kept: &Kept) -> Result<()> {
    std::fs::create_dir_all(cache_dir)
        .with_context(|| format!("creating {}", cache_dir.display()))?;
    write_atomically(&kept_file(cache_dir), &serde_json::to_vec(kept)?)
}

impl Kept {
    /// Tells it the account's characters. `fresh`: the list was made since
    /// the last login, so the one it says was played last is the one
    /// playing (the log doesn't name a character at a login).
    pub fn account(&mut self, list: &[CharacterSummary], fresh: bool) {
        crate::campaign::apply_account(&mut self.who, list);
        if fresh && let Some(last) = list.iter().find(|c| c.current) {
            self.who
                .account_playing(&CampaignData::default(), &last.name);
        }
    }

    /// Reads the log's new lines; whether there were any.
    pub fn catch_up(&mut self, log: &Path) -> Result<bool> {
        let none = CampaignData::default();
        let from = (self.who.log.clone(), self.who.log_pos);
        let road = &mut self.road;
        crate::campaign::new_lines(&mut self.who, log, |who, line| {
            // Who is playing first: this very line may name them.
            who.apply(&none, line);
            road.apply(line, who.current.as_deref());
        })?;
        Ok(from != (self.who.log.clone(), self.who.log_pos))
    }

    /// Takes GGG's answers.
    pub fn told(&mut self, all: &AllTold) {
        for (name, t) in all {
            self.road.account(name, t.level, t.experience, t.asked);
        }
    }

    /// The character playing (the one played last, between sessions).
    pub fn playing(&self) -> Option<&str> {
        self.who.current.as_deref()
    }

    /// The window's numbers for them.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn view(&self) -> Option<road::View> {
        self.road.view(self.playing()?)
    }
}

/// The whole log read from its start, for a tab younger than the reading of
/// it (the death journal, the map tracker). Writes nothing.
pub fn from_log(log: &Path, cache_dir: &Path) -> Result<Kept> {
    let mut kept = Kept::default();
    if let Some(list) = crate::campaign::load_account(cache_dir) {
        kept.account(&list, false);
    }
    kept.catch_up(log)?;
    Ok(kept)
}

/// `poe2-pricer road`: what the window shows, as JSON (agents read it).
/// Nothing is written: the overlay keeps its own place in the log.
pub fn run(
    game_dir: &str,
    cache_dir: &Path,
    file: Option<PathBuf>,
    character: Option<&str>,
) -> Result<()> {
    let log = match file {
        Some(f) => f,
        None => crate::campaign::find_log(game_dir)
            .context("no Path of Exile 2 log found: set game_dir in the config, or give --file")?,
    };
    let mut kept = load(cache_dir);
    if let Some(list) = crate::campaign::load_account(cache_dir) {
        kept.account(&list, false);
    }
    kept.catch_up(&log)?;
    kept.told(&load_told(cache_dir));
    let name = character
        .or(kept.playing())
        .context("the log names no character yet: give --character")?;
    let view = kept
        .road
        .view(name)
        .with_context(|| format!("{name}'s level isn't known yet"))?;
    println!("{}", serde_json::to_string_pretty(&view)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: &str = "2026/12/25";

    fn log(dir: &Path, lines: &[&str]) -> PathBuf {
        use std::io::Write;
        let path = dir.join("Client.txt");
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&path)
            .unwrap();
        for l in lines {
            let (time, message) = l.split_once(' ').unwrap();
            write!(f, "{DAY} {time} 1 a [INFO Client 1] {message}\r\n").unwrap();
        }
        path
    }

    fn answer(level: u32, experience: u64) -> serde_json::Value {
        serde_json::json!({"name": "Hero", "level": level, "experience": experience})
    }

    #[test]
    fn the_log_and_gggs_answers_meet_across_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let start = road::level_start(92);
        keep_told(dir.path(), &answer(92, start)).unwrap();
        let path = log(
            dir.path(),
            &[
                "09:59:00 : Hero (Assassin) is now level 92",
                "10:00:00 Generating level 79 area \"MapOasis\" with seed 5",
                "10:20:00 Generating level 79 area \"MapOasis\" with seed 6",
            ],
        );
        let mut kept = load(dir.path());
        kept.told(&load_told(dir.path()));
        assert!(kept.catch_up(&path).unwrap());
        assert!(!kept.catch_up(&path).unwrap(), "nothing new");
        save(dir.path(), &kept).unwrap();

        // The app again: the lines read aren't read twice.
        let mut kept = load(dir.path());
        log(
            dir.path(),
            &["10:40:00 Generating level 65 area \"HideoutFelled\" with seed 1"],
        );
        kept.catch_up(&path).unwrap();
        keep_told(dir.path(), &answer(92, start + road::level_size(92) / 10)).unwrap();
        kept.told(&load_told(dir.path()));
        let v = kept.view().unwrap();
        let pace = v.pace.unwrap();
        assert_eq!((v.name.as_str(), pace.maps, pace.secs), ("Hero", 2, 2400));
        assert_eq!(v.maps_left, Some(18));
    }

    #[test]
    fn a_fresh_list_names_who_logged_in() {
        let dir = tempfile::tempdir().unwrap();
        let path = log(
            dir.path(),
            &[
                "09:00:00 : Hero (Assassin) is now level 92",
                "09:30:00 Connected to dal.login.pathofexile2.com in 47ms.",
                "09:31:00 Generating level 2 area \"G1_2\" with seed 5",
            ],
        );
        let list = |current: &str| {
            ["Hero", "Alt"].map(|n| CharacterSummary {
                name: n.into(),
                class: String::new(),
                league: None,
                level: 1,
                current: n == current,
            })
        };
        let mut kept = Kept::default();
        kept.account(&list("Hero"), false);
        kept.catch_up(&path).unwrap();
        assert_eq!(kept.playing(), Some("Hero"));
        kept.account(&list("Alt"), true);
        assert_eq!(kept.playing(), Some("Alt"));
    }

    #[test]
    fn an_answer_without_experience_keeps_nothing() {
        let dir = tempfile::tempdir().unwrap();
        keep_told(dir.path(), &serde_json::json!({"name": "Hero", "level": 9})).unwrap();
        assert!(!told_file(dir.path()).exists());
    }
}
