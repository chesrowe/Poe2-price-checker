//! Who the app's borrowed parts come from, and their licences: `credits`, and
//! "Credits and licences" in the Settings.
//!
//! The text is inside the program because the licences (MIT and its like) ask
//! to go along with every copy, and the updater installs the bare exe: a file
//! in the zip alone would be missing from every copy that updated itself.

use std::path::{Path, PathBuf};

/// `CREDITS.md`, written by a person, then `THIRD-PARTY-LICENSES.txt`, made by
/// `scripts/third_party.py` (CI checks it is up to date).
pub const TEXT: &str = concat!(
    include_str!("../../../CREDITS.md"),
    "\n\n",
    include_str!("../../../THIRD-PARTY-LICENSES.txt"),
);

/// Puts the text in the cache folder, for the PC's own text viewer to show:
/// it is far too long for a window of the app's. Written anew each time, so
/// it is always this version's.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn write(cache_dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(cache_dir)?;
    let file = cache_dir.join("credits.txt");
    std::fs::write(&file, TEXT)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_source_whose_code_we_took_has_its_copyright_notice() {
        for notice in [
            "Copyright (c) 2020 Alexander Drozdov",
            "Copyright (c) 2016 David Gowor",
            "Copyright (c) 2026 kadircelebi",
            "Copyright (c) 2026 NeverSink",
            "Mike Pall",
            // egui's fonts are inside the program too.
            "SIL OPEN FONT LICENSE",
            "UBUNTU FONT LICENCE",
        ] {
            // Once in CREDITS.md for some; the licences are the second half.
            let licences = TEXT.split_once("Made by scripts/third_party.py").unwrap().1;
            assert!(licences.contains(notice), "{notice}");
        }
    }

    #[test]
    fn it_is_written_where_a_viewer_can_open_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = write(&dir.path().join("new")).unwrap();
        assert_eq!(std::fs::read_to_string(file).unwrap(), TEXT);
    }
}
