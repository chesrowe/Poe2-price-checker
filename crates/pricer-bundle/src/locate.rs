//! Finding the game's install folder: the one holding `Bundles2/_.index.bin`.
//!
//! Steam lists its library folders in `steamapps/libraryfolders.vdf`; the
//! game is `steamapps/common/Path of Exile 2` in one of them. When several
//! hold it, the one whose index changed last is taken (the one being played).
//! The standalone client keeps its files in `Content.ggpk`, which isn't read.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

const GAME_FOLDER: &str = "Path of Exile 2";

/// Whether `dir` is an install this crate can read.
pub fn has_bundles(dir: &Path) -> bool {
    dir.join("Bundles2").join("_.index.bin").is_file()
}

/// The install to read: `configured` when given, else the newest one found.
pub fn find(configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = configured {
        return has_bundles(dir).then(|| dir.to_owned());
    }
    candidates()
        .into_iter()
        .filter(|d| has_bundles(d))
        .max_by_key(|d| index_time(d))
}

fn index_time(dir: &Path) -> SystemTime {
    std::fs::metadata(dir.join("Bundles2").join("_.index.bin"))
        .and_then(|m| m.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Places the game may be: in every Steam library, then in the usual
/// library folders on each drive.
pub fn candidates() -> Vec<PathBuf> {
    let mut libraries: Vec<PathBuf> = Vec::new();
    for steam in steam_roots() {
        libraries.push(steam.clone());
        if let Ok(text) =
            std::fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf"))
        {
            libraries.extend(library_paths(&text).into_iter().map(PathBuf::from));
        }
    }
    for drive in drives() {
        libraries.push(drive.join("SteamLibrary"));
        libraries.push(drive.join("Steam"));
        libraries.push(drive.join("Games").join("Steam"));
    }
    let mut out: Vec<PathBuf> = libraries
        .into_iter()
        .map(|l| l.join("steamapps").join("common").join(GAME_FOLDER))
        .collect();
    out.dedup();
    out
}

fn steam_roots() -> Vec<PathBuf> {
    if cfg!(windows) {
        vec![
            PathBuf::from(r"C:\Program Files (x86)\Steam"),
            PathBuf::from(r"C:\Program Files\Steam"),
        ]
    } else {
        std::env::var_os("HOME")
            .map(|h| vec![PathBuf::from(h).join(".local/share/Steam")])
            .unwrap_or_default()
    }
}

fn drives() -> Vec<PathBuf> {
    if cfg!(windows) {
        (b'C'..=b'Z')
            .map(|l| PathBuf::from(format!("{}:\\", l as char)))
            .filter(|d| d.is_dir())
            .collect()
    } else {
        Vec::new()
    }
}

/// The `"path"` values in a `libraryfolders.vdf`, unescaped.
pub fn library_paths(vdf: &str) -> Vec<String> {
    vdf.lines()
        .filter_map(|line| {
            let mut quoted = line.split('"').skip(1).step_by(2);
            (quoted.next()? == "path").then(|| quoted.next())?
        })
        .map(|p| p.replace(r"\\", r"\"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_library_paths_are_read_and_unescaped() {
        let vdf = r#""libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
		"apps"
		{
			"228980"		"1158322"
		}
	}
	"1"
	{
		"path"		"F:\\SteamLibrary"
	}
}"#;
        assert_eq!(
            library_paths(vdf),
            [r"C:\Program Files (x86)\Steam", r"F:\SteamLibrary"]
        );
    }

    #[test]
    fn a_configured_folder_is_used_only_if_it_holds_the_bundles() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(find(Some(dir.path())), None);
        std::fs::create_dir(dir.path().join("Bundles2")).unwrap();
        std::fs::write(dir.path().join("Bundles2").join("_.index.bin"), b"").unwrap();
        assert_eq!(find(Some(dir.path())), Some(dir.path().to_owned()));
    }
}
