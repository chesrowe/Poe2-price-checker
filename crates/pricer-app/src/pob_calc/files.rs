//! The build file, changed by the app: replaced whole, its old text kept.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

/// The build backups kept.
pub const BACKUPS: usize = 10;

/// Keeps the build's old text, the newest [`BACKUPS`] only.
pub fn keep_backup(dir: &Path, build: &Path, text: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let stem = build
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "build".into());
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let path = dir.join(format!("{stem}-{ms}.xml"));
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
    let mut kept: Vec<_> = std::fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    kept.sort_by_key(|k| std::cmp::Reverse(k.0));
    for (_, old) in kept.into_iter().skip(BACKUPS) {
        let _ = std::fs::remove_file(old);
    }
    Ok(path)
}

/// Writes `text` to `path` whole or not at all: a file beside it, then
/// renamed over it.
pub fn write_replacing(path: &Path, text: &str) -> Result<()> {
    let dir = path.parent().context("no folder")?;
    let tmp = dir.join(format!(
        ".{}.poe2-pricer.tmp",
        path.file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default()
    ));
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_is_replaced_whole_and_backups_are_capped() {
        let dir = tempfile::tempdir().unwrap();
        let build = dir.path().join("My Build.xml");
        std::fs::write(&build, "old").unwrap();
        write_replacing(&build, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&build).unwrap(), "new");
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            1,
            "no temporary file left"
        );
        let backups = dir.path().join("backups");
        for _ in 0..(BACKUPS + 3) {
            keep_backup(&backups, &build, "old").unwrap();
        }
        assert!(std::fs::read_dir(&backups).unwrap().count() <= BACKUPS);
    }
}
