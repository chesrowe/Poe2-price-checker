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
const LAYOUT: &str = "3";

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
