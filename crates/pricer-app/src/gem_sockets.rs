//! How many support sockets each skill gem of a build's character has,
//! kept beside the builds (cache `pob-calc/gem-sockets.json`, by build
//! file): the character import writes it, the optimizer reads it to know
//! which sockets are empty. With them, what the supports Path of Building
//! doesn't know need, for the build's requirements. A file of the app's own because Path of
//! Building's build has no place for the number, and drops what it doesn't
//! know when it saves. A build never imported into has none, and the
//! optimizer then only swaps the supports it finds.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use pricer_core::account::GemSockets;

type Kept = BTreeMap<String, Vec<GemSockets>>;

/// The file, for a helper whose folder is `calc_dir`: `pob-calc` itself or
/// a folder in it (each of the long search's workers has its own).
fn store(calc_dir: &Path) -> PathBuf {
    calc_dir
        .ancestors()
        .find(|d| d.file_name().is_some_and(|n| n == "pob-calc"))
        .unwrap_or(calc_dir)
        .join("gem-sockets.json")
}

fn kept(file: &Path) -> Kept {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// The sockets of the character `build` was last imported from (empty: not
/// known).
pub fn of(calc_dir: &Path, build: &Path) -> Vec<GemSockets> {
    kept(&store(calc_dir))
        .remove(&crate::rotation::build_key(build))
        .unwrap_or_default()
}

/// Keeps `sockets` for `build`, in place of an earlier import's.
/// (Only the import calls it, which only Windows has.)
#[cfg_attr(not(windows), allow(dead_code))]
pub fn keep(cache_dir: &Path, build: &Path, sockets: Vec<GemSockets>) -> Result<()> {
    let file = store(&cache_dir.join("pob-calc"));
    let mut all = kept(&file);
    let key = crate::rotation::build_key(build);
    // The import runs every few minutes, mostly with nothing new.
    if all.get(&key) == Some(&sockets) {
        return Ok(());
    }
    all.insert(key, sockets);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    crate::pob_calc::files::write_replacing(&file, &serde_json::to_string_pretty(&all)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_builds_sockets_are_kept_and_found_by_the_workers_too() {
        let cache = tempfile::tempdir().unwrap();
        let build = Path::new("a.xml");
        let three = vec![GemSockets {
            name: "Viper Strike".into(),
            sockets: 3,
            unknown_needs: pricer_core::account::Needs {
                str: 0,
                dex: 5,
                int: 0,
            },
        }];
        keep(cache.path(), build, three.clone()).unwrap();
        keep(cache.path(), Path::new("b.xml"), Vec::new()).unwrap();
        let calc = cache.path().join("pob-calc");
        assert_eq!(of(&calc, build), three);
        assert_eq!(of(&calc.join("long").join("w1"), build), three);
        assert!(of(&calc, Path::new("c.xml")).is_empty());
    }
}
