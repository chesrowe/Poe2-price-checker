//! Currency icons, taken from the game's own files and kept as PNGs in the
//! cache folder: `icons/<currency id>.png`, one per id in the trade site's
//! currency list. `icons/source.txt` records which install and index they
//! came from; when the index changes (a patch), they are extracted again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use pricer_bundle::{GameFiles, dds, locate};
use pricer_core::trade::CurrencyList;

const DIR: &str = "icons";
const STAMP: &str = "source.txt";

/// The icons folder under the cache folder.
pub fn dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join(DIR)
}

/// The icon file for a currency id (it may not exist). Only the Windows
/// overlay draws icons.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn file(cache_dir: &Path, id: &str) -> Option<PathBuf> {
    safe_id(id).then(|| dir(cache_dir).join(format!("{id}.png")))
}

/// Ids become file names, so only plain ones are used.
fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[derive(Debug)]
pub struct Outcome {
    pub game_dir: PathBuf,
    /// Icons written this time (0 when all were up to date).
    pub written: usize,
    /// Ids whose art couldn't be read or decoded.
    pub failed: Vec<String>,
}

/// Makes sure each currency in `list` has its icon, extracting from the
/// install `game_dir` names (empty: the Steam install found).
pub fn update(game_dir: &str, list: &CurrencyList, cache_dir: &Path) -> Result<Outcome> {
    let configured = Some(game_dir.trim())
        .filter(|d| !d.is_empty())
        .map(Path::new);
    let game_dir = locate::find(configured).ok_or_else(|| match configured {
        Some(dir) => anyhow!(
            "game_dir {} holds no Bundles2\\_.index.bin (only the Steam install can be read)",
            dir.display()
        ),
        None => anyhow!("Path of Exile 2's Steam install wasn't found; set game_dir"),
    })?;
    let dir = dir(cache_dir);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;

    let wanted: Vec<(&str, &str)> = list
        .entries
        .iter()
        .filter(|e| safe_id(&e.id))
        .filter_map(|e| Some((e.id.as_str(), e.art.as_deref()?)))
        .collect();
    let stamp = stamp(&game_dir)?;
    let all_there = wanted
        .iter()
        .all(|(id, _)| dir.join(format!("{id}.png")).is_file());
    if all_there && std::fs::read_to_string(dir.join(STAMP)).ok().as_deref() == Some(&stamp) {
        return Ok(Outcome {
            game_dir,
            written: 0,
            failed: Vec::new(),
        });
    }

    let mut arts: Vec<&str> = wanted.iter().map(|(_, art)| *art).collect();
    arts.sort_unstable();
    arts.dedup();
    let files = GameFiles::open_for(&game_dir, &arts)
        .with_context(|| format!("reading the game's index in {}", game_dir.display()))?;
    // Several ids share one picture (greater and perfect orbs).
    let mut pngs: HashMap<&str, Option<Vec<u8>>> = HashMap::new();
    let mut written = 0;
    let mut failed = Vec::new();
    for (id, art) in &wanted {
        let png = pngs.entry(art).or_insert_with(|| {
            let png = files
                .read(art)
                .and_then(|bytes| dds::decode(&bytes))
                .and_then(|image| dds::to_png(&image));
            png.inspect_err(|e| tracing::warn!(id, art, error = %e, "no icon"))
                .ok()
        });
        match png {
            Some(png) => {
                write_atomically(&dir.join(format!("{id}.png")), png)?;
                written += 1;
            }
            None => failed.push((*id).to_owned()),
        }
    }
    write_atomically(&dir.join(STAMP), stamp.as_bytes())?;
    Ok(Outcome {
        game_dir,
        written,
        failed,
    })
}

/// Which index the icons come from: the install, and the index's size and
/// modification time.
fn stamp(game_dir: &Path) -> Result<String> {
    let index = game_dir.join("Bundles2").join("_.index.bin");
    let meta = std::fs::metadata(&index).with_context(|| format!("reading {}", index.display()))?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    Ok(format!(
        "{}\n{}\n{}\n",
        game_dir.display(),
        meta.len(),
        modified
    ))
}

fn write_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_ids_become_file_names() {
        let cache = Path::new("cache");
        assert_eq!(
            file(cache, "greater-orb-of-transmutation"),
            Some(cache.join("icons").join("greater-orb-of-transmutation.png"))
        );
        assert_eq!(file(cache, "../evil"), None);
        assert_eq!(file(cache, ""), None);
    }

    #[test]
    fn a_folder_without_the_game_is_a_clear_error() {
        let dir = tempfile::tempdir().unwrap();
        let err = update(
            &dir.path().display().to_string(),
            &CurrencyList::default(),
            dir.path(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("holds no Bundles2"), "{err}");
    }
}
