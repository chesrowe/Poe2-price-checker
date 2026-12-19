//! "Send to in-game planner": the Path of Building build (plan included)
//! written as a PoE2 Build Planner file (`pricer_core::planner`) to the
//! game's `BuildPlanner` folder, where the game's passive tree lists it.
//!
//! This only writes a file in the player's Documents, in the format GGG
//! documents for third-party tools; nothing of the game's is read or
//! touched, and nothing is sent anywhere. The game watches that folder, so
//! the build shows in its "Build Planner" drop-down without a restart.
//!
//! Each build has one file, named after it, so sending a build again
//! (a new plan, a new optimizer result) replaces its entry in the game's
//! list instead of piling up copies.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use pricer_core::planner::{self, Build, Made};

use crate::config_file::write_atomically;

/// The game's planner folder: `Documents\My Games\Path of Exile 2\
/// BuildPlanner`. It sits beside the loot filters, so it follows the same
/// rule for finding Documents (the known folder, OneDrive included) and
/// the same stand-in folder for the harness and tests
/// ([`crate::loot_filter::DIR_VAR`]): a test run never writes into the
/// player's own game folder.
pub fn dir() -> Option<PathBuf> {
    Some(crate::loot_filter::filter_dir()?.join(planner::DIR_NAME))
}

/// What a send did, for the window and the CLI.
#[derive(Debug, Clone)]
pub struct Sent {
    pub path: PathBuf,
    /// "120 passives, 6 skills, 9 gear slots".
    pub summary: String,
    /// Allocated passives PoB's data had no game id for (left out).
    pub missing: u32,
}

impl Sent {
    /// One line: where it went and what's in it, and what was left out.
    pub fn line(&self) -> String {
        let mut line = format!(
            "Sent to the in-game planner as {} ({})",
            self.path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            self.summary
        );
        if self.missing > 0 {
            line.push_str(&format!(
                "; {} passive{} had no game id and were left out",
                self.missing,
                if self.missing == 1 { "" } else { "s" }
            ));
        }
        line
    }
}

/// Writes the helper's answer into `dir` (the game's folder when `None`),
/// named by `file_name`, after checking it against the docs' rules: a file
/// the game couldn't read would only go missing from its list, silently.
pub fn write(made: &Made, dir: Option<&Path>) -> Result<Sent> {
    let build: &Build = &made.build;
    if let Some(problem) = build.problem() {
        bail!("the planner file wouldn't be one the game reads: {problem}");
    }
    let dir = match dir {
        Some(d) => d.to_owned(),
        None => self::dir().context("couldn't find the Documents folder for the game's planner")?,
    };
    let path = dir.join(planner::file_name(&build.name));
    write_atomically(&path, build.to_json().as_bytes())?;
    Ok(Sent {
        path,
        summary: build.summary(),
        missing: made.missing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(name: &str) -> Made {
        serde_json::from_value(serde_json::json!({
            "missing": 2,
            "build": {
                "name": name,
                "ascendancy": "Shadow1",
                "passives": [{"id": "dexterity12"}],
                "skills": [{"id": "Metadata/Items/Gems/SkillGemViperStrike"}],
            }
        }))
        .unwrap()
    }

    #[test]
    fn a_build_is_written_by_its_name_and_replaced_when_sent_again() {
        let dir = tempfile::tempdir().unwrap();
        let sent = write(&made("Poison Shadow"), Some(dir.path())).unwrap();
        assert_eq!(sent.path, dir.path().join("Poison Shadow.build"));
        assert!(sent.line().contains("1 passive, 1 skill, 0 gear slots"));
        assert!(sent.line().contains("2 passives had no game id"));
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&sent.path).unwrap()).unwrap();
        assert_eq!(v["ascendancy"], "Shadow1");

        // Again: the same file, no second entry in the game's list.
        write(&made("Poison Shadow"), Some(dir.path())).unwrap();
        let files: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(files.len(), 1, "{files:?}");
    }

    #[test]
    fn a_file_the_game_couldnt_read_isnt_written() {
        let dir = tempfile::tempdir().unwrap();
        let err = write(&made(" "), Some(dir.path())).unwrap_err();
        assert!(format!("{err}").contains("no name"), "{err}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
