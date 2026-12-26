//! The crafting simulator's data: the game's mods, bases and stat
//! descriptions (read from the install once and kept in the cache as
//! `game/craft.json`, read again after a patch, as `game_data` is), and
//! Craft of Exile's pools and weights (fetched at most daily, kept in the
//! cache's `coe` folder).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use pricer_bundle::{GameFiles, craft_tables};
use pricer_core::craft::CraftData;
use serde::{Deserialize, Serialize};

use crate::icons;

const FILE: &str = "craft.json";

/// Bumped when the way a table is read changes.
const LAYOUT: &str = "5";

/// The environment variable that points Craft of Exile's client at another
/// server (tests, the harness's stand-in).
pub const COE_URL_VAR: &str = "POE2_PRICER_COE_URL";

#[derive(Serialize, Deserialize)]
struct Cached {
    source: String,
    data: CraftData,
}

pub fn file(cache_dir: &Path) -> PathBuf {
    cache_dir.join("game").join(FILE)
}

/// The game's crafting data for the install `game_dir` names (empty: the
/// Steam install found), from the cache when it is of the same index.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn load(game_dir: &str, cache_dir: &Path) -> Result<CraftData> {
    let game_dir = icons::install(game_dir)?;
    let source = format!(
        "{}layout {LAYOUT}: {}\n",
        icons::stamp(&game_dir)?,
        craft_tables::FILES.join(", ")
    );
    let path = file(cache_dir);
    let cached: Option<Cached> = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    if let Some(c) = cached.filter(|c| c.source == source) {
        return Ok(c.data);
    }
    let files = GameFiles::open_for(&game_dir, craft_tables::FILES)
        .with_context(|| format!("reading the game's index in {}", game_dir.display()))?;
    let data = craft_tables::read(&files).context("reading the game's mod tables")?;
    tracing::info!(
        mods = data.mods.len(),
        bases = data.bases.len(),
        game = %game_dir.display(),
        "read the game's crafting data"
    );
    let dir = path.parent().unwrap_or(cache_dir);
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let cached = Cached { source, data };
    icons::write_atomically(&path, &serde_json::to_vec(&cached)?)?;
    Ok(cached.data)
}

/// Where Craft of Exile's client asks: the site, or a stand-in.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn coe_url() -> String {
    std::env::var(COE_URL_VAR).unwrap_or_else(|_| pricer_core::craft::coe::SITE.to_owned())
}

/// Path of Building's list of uniques' mods (`Data/Uniques/*.lua` in its
/// copy at `pob_dir`), for an Orb of Chance's unique. Empty when PoB isn't
/// there: the unique is then priced by its name alone.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn pob_uniques(pob_dir: &Path) -> Vec<pricer_core::craft::uniques::UniqueDef> {
    let dir = pob_dir.join("Data").join("Uniques");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "lua"))
        .collect();
    files.sort();
    let uniques: Vec<_> = files
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .flat_map(|text| pricer_core::craft::uniques::parse_pob(&text))
        .collect();
    tracing::info!(count = uniques.len(), dir = %dir.display(), "read Path of Building's uniques");
    uniques
}

/// Which Bloodforged modifiers each base takes, from the same copy
/// (`Data/ModBloodmarked.lua` and `Data/Bases`). Empty when it isn't there,
/// or is from before 1.0: the Bloodvials then say why they can't be used.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn pob_blood(pob_dir: &Path) -> pricer_core::craft::forge::Blood {
    let data = pob_dir.join("Data");
    let Ok(mods) = std::fs::read_to_string(data.join("ModBloodmarked.lua")) else {
        return Default::default();
    };
    let bases: Vec<String> = std::fs::read_dir(data.join("Bases"))
        .into_iter()
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.ok()?.path()).ok())
        .collect();
    pricer_core::craft::forge::Blood::parse_pob(&mods, bases.iter().map(String::as_str))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pobs_uniques_are_read_from_its_install_or_none() {
        let dir = tempfile::tempdir().unwrap();
        assert!(pob_uniques(dir.path()).is_empty(), "no PoB there");
        let uniques = dir.path().join("Data").join("Uniques");
        std::fs::create_dir_all(&uniques).unwrap();
        std::fs::write(
            uniques.join("ring.lua"),
            "return {\n[[\nAndvarius\nGold Ring\nImplicits: 1\n(6-15)% increased Rarity of Items found\n(50-70)% increased Rarity of Items found\n]],\n}",
        )
        .unwrap();
        std::fs::write(uniques.join("notes.txt"), "[[\nNot\nA Unique\n]]").unwrap();
        let read = pob_uniques(dir.path());
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].name, "Andvarius");
        assert_eq!(read[0].lines.len(), 1);
    }

    /// Against a clone of Path of Building (`POE2_PRICER_POB_DIR`): how many
    /// Bloodforged modifiers each base takes agrees with a published table
    /// (poe2crafting.com, 2026-12-26), whose odds are one in that many.
    #[test]
    #[ignore = "needs a clone of PathOfBuilding-PoE2"]
    fn a_copy_of_pobs_source_gives_the_bloodforged_modifiers_of_each_base() {
        let Ok(dir) = std::env::var("POE2_PRICER_POB_DIR") else {
            panic!("set POE2_PRICER_POB_DIR to a clone");
        };
        let dir = PathBuf::from(dir);
        let src = dir.join("src");
        let blood = pob_blood(if src.is_dir() { &src } else { &dir });
        for (base, count) in [
            ("Weapons/OneHandWeapons/Daggers/FourDagger1", 4),
            ("Rings/FourRing1", 5),
            ("Amulets/FourAmulet1", 9),
            ("Belts/FourBelt1", 8),
            ("Armours/Helmets/FourHelmetStrInt5Endgame", 3),
            ("Armours/BodyArmours/FourBodyInt5", 5),
        ] {
            let id = format!("Metadata/Items/{base}");
            assert_eq!(blood.pool(&id, None).len(), count, "{base}");
        }
    }
}
