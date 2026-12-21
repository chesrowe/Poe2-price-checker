//! The game's data tables the overlay uses (areas, the Currency
//! Exchange's categories, gems' pictures, skills' icons), read from the install once and kept in the cache
//! folder as `game/data.json`; read again when the game's index changes (a
//! patch), as the icons are.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use pricer_bundle::{GameFiles, tables};
use pricer_core::game_data::GameData;
use serde::{Deserialize, Serialize};

use crate::icons;

const FILE: &str = "data.json";

/// Bumped when the way a table is read changes: the cache is read again
/// from the game's files then, not only after a patch.
const LAYOUT: &str = "6";

/// What `data.json` holds: the tables, and which install and index they
/// came from.
#[derive(Serialize, Deserialize)]
struct Cached {
    source: String,
    data: GameData,
}

pub struct Loaded {
    pub data: GameData,
    pub game_dir: PathBuf,
    /// Read from the game's files this time (not from the cache).
    pub extracted: bool,
}

pub fn file(cache_dir: &Path) -> PathBuf {
    cache_dir.join("game").join(FILE)
}

/// The tables of the install `game_dir` names (empty: the Steam install
/// found), from the cache when it is of the same index.
pub fn load(game_dir: &str, cache_dir: &Path) -> Result<Loaded> {
    let game_dir = icons::install(game_dir)?;
    // The index, and what this build reads from it: a new table or layout
    // makes the cache stale too.
    let source = format!(
        "{}layout {LAYOUT}: {}\n",
        icons::stamp(&game_dir)?,
        tables::ALL.join(", ")
    );
    let path = file(cache_dir);
    let cached: Option<Cached> = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    if let Some(c) = cached.filter(|c| c.source == source) {
        return Ok(Loaded {
            data: c.data,
            game_dir,
            extracted: false,
        });
    }
    let files = GameFiles::open_for(&game_dir, tables::ALL)
        .with_context(|| format!("reading the game's index in {}", game_dir.display()))?;
    let data = tables::read(&files).context("reading the game's data tables")?;
    let dir = path.parent().unwrap_or(cache_dir);
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let cached = Cached { source, data };
    icons::write_atomically(&path, &serde_json::to_vec(&cached)?)?;
    Ok(Loaded {
        data: cached.data,
        game_dir,
        extracted: true,
    })
}

/// Puts the tables to use: stackables are routed by the exchange's
/// categories. Says which categories have no poe.ninja type yet.
pub fn apply(data: &GameData) {
    if let Some(e) = &data.gem_art_error {
        tracing::warn!(error = %e, "no gems' pictures from the game's tables: EE2's are used");
    }
    pricer_core::items::use_gem_art(&data.gem_art);
    pricer_core::items::use_item_art(&data.item_art);
    if let Some(e) = &data.skill_art_error {
        tracing::warn!(error = %e, "no skills' icons from the game's tables: gems' pictures are used");
    }
    pricer_core::items::use_skill_art(&data.skill_art);
    let unknown = pricer_core::route::use_exchange(&data.exchange);
    if !unknown.is_empty() {
        tracing::warn!(
            categories = ?unknown,
            "exchange categories with no poe.ninja type: their items are routed by name"
        );
    }
}

/// Where Path of Building's helper finds the anoints (its settings folder,
/// `<cache>/pob-calc`): the game's recipes, as PoB's 1.0 tree has none.
pub fn anoints_file(calc_dir: &Path) -> PathBuf {
    calc_dir.join("anoints.json")
}

/// Puts the anoints where PoB's helper reads them: each notable's id (its
/// `stringId` in PoB's tree) and its three emotions, the first recipe for
/// a notable kept. Written only when they changed.
fn keep_anoints(data: &GameData, cache_dir: &Path) -> Result<()> {
    if let Some(e) = &data.anoint_error {
        tracing::warn!(error = %e, "no anoints from the game's tables");
    }
    if data.anoints.is_empty() {
        return Ok(());
    }
    let mut by_node = serde_json::Map::new();
    for a in &data.anoints {
        by_node
            .entry(a.node.clone())
            .or_insert_with(|| serde_json::json!(a.emotions));
    }
    let bytes = serde_json::to_vec(&by_node)?;
    let dir = cache_dir.join("pob-calc");
    let path = anoints_file(&dir);
    if std::fs::read(&path).ok().as_deref() == Some(bytes.as_slice()) {
        return Ok(());
    }
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    icons::write_atomically(&path, &bytes)
}

/// Loads and applies the tables, or says why not: without them, routing
/// goes by item names as before and the log shows area ids.
pub fn load_and_apply(game_dir: &str, cache_dir: &Path) -> Option<GameData> {
    match load(game_dir, cache_dir) {
        Ok(loaded) => {
            if let Err(e) = keep_anoints(&loaded.data, cache_dir) {
                tracing::warn!(error = %e, "the anoints aren't kept for Path of Building");
            }
            if loaded.extracted {
                tracing::info!(
                    areas = loaded.data.areas.len(),
                    exchange = loaded.data.exchange.len(),
                    gem_pictures = loaded.data.gem_art.len(),
                    item_pictures = loaded.data.item_art.len(),
                    game = %loaded.game_dir.display(),
                    "read the game's data tables"
                );
            }
            apply(&loaded.data);
            Some(loaded.data)
        }
        Err(e) => {
            tracing::warn!(
                error = format!("{e:#}"),
                "no game data: routing by item names"
            );
            None
        }
    }
}
