//! The build file, changed by the app: replaced whole, its old text kept.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

/// The build backups kept.
pub const BACKUPS: usize = 10;

/// Keeps the build's old text, the newest [`BACKUPS`] of each build only
/// (one character's imports never push out another's backups).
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
    // This build's backups: `<stem>-<ms>.xml`.
    let ours = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy())
            .and_then(|n| {
                n.strip_prefix(&format!("{stem}-"))?
                    .strip_suffix(".xml")
                    .map(|ms| !ms.is_empty() && ms.bytes().all(|b| b.is_ascii_digit()))
            })
            .unwrap_or(false)
    };
    let mut kept: Vec<_> = std::fs::read_dir(dir)?
        .flatten()
        .filter(|e| ours(&e.path()))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    kept.sort_by_key(|k| std::cmp::Reverse(k.0));
    for (_, old) in kept.into_iter().skip(BACKUPS) {
        let _ = std::fs::remove_file(old);
    }
    Ok(path)
}

/// Moves `path` out of the way to `<stem>.<why>-<ms>.<ext>` beside it, and
/// says where: a file the app can't use (a damaged plan, an unreadable
/// rotations file) is kept to look at, never deleted or written over.
pub fn set_aside(path: &Path, why: &str) -> Result<PathBuf> {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned());
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned());
    let name = match ext {
        Some(ext) => format!("{}.{why}-{ms}.{ext}", stem.unwrap_or_default()),
        None => format!("{}.{why}-{ms}", stem.unwrap_or_default()),
    };
    let aside = path.with_file_name(name);
    std::fs::rename(path, &aside).with_context(|| format!("setting aside {}", path.display()))?;
    Ok(aside)
}

/// Writes `text` to `path` whole or not at all: a file beside it, flushed
/// to the disk, then renamed over it.
///
/// The file beside it has a name of its own to this write (the process
/// and a counter): with one fixed name (until the 2026-12-18 audit) two
/// writes at once, a save and an import, wrote into the same file and the
/// second's rename found it gone. It is flushed (`sync_all`) before the
/// rename, so a crash or power cut can't leave the build replaced by a file
/// whose text never reached the disk. A failed write removes its file.
pub fn write_replacing(path: &Path, text: &str) -> Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().context("no folder")?;
    let tmp = dir.join(format!(
        ".{}.{}-{}.poe2-pricer.tmp",
        path.file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let written = (|| {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("writing {}", tmp.display()));
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("replacing {}", path.display()));
    }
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

    /// Audit (2026-12-18): every write went through one fixed temporary
    /// name, so two writers at once (a save and an import) wrote into the
    /// same file and the second's rename found it gone.
    #[test]
    fn writers_at_once_each_replace_the_file_whole() {
        let dir = tempfile::tempdir().unwrap();
        let build = dir.path().join("My Build.xml");
        for _ in 0..50 {
            let a = std::thread::spawn({
                let b = build.clone();
                move || write_replacing(&b, &"a".repeat(200_000))
            });
            let b = std::thread::spawn({
                let b = build.clone();
                move || write_replacing(&b, &"b".repeat(200_000))
            });
            a.join().unwrap().unwrap();
            b.join().unwrap().unwrap();
            let text = std::fs::read_to_string(&build).unwrap();
            assert!(text == "a".repeat(200_000) || text == "b".repeat(200_000));
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn each_build_keeps_its_own_backups() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("backups");
        let a = dir.path().join("Poison Shadow.xml");
        let b = dir.path().join("Poison Shadow-2.xml");
        let first_a = keep_backup(&backups, &a, "a").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        for _ in 0..(BACKUPS + 3) {
            keep_backup(&backups, &b, "b").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(
            first_a.exists(),
            "another build's backups don't push it out"
        );
        let of_b = std::fs::read_dir(&backups)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("Poison Shadow-2-")
            })
            .count();
        assert_eq!(of_b, BACKUPS);
    }
}
