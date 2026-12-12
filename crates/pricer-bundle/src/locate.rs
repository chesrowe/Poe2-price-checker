//! Finding the game's install folder: the one holding `Bundles2/_.index.bin`.
//!
//! Steam's own folder comes from the registry (where Steam records it),
//! then the usual places. Steam lists its library folders in
//! `steamapps/libraryfolders.vdf`; the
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
    let mut out: Vec<PathBuf> = Vec::new();
    for l in libraries {
        let game = l.join("steamapps").join("common").join(GAME_FOLDER);
        if !out.iter().any(|o| same_folder(o, &game)) {
            out.push(game);
        }
    }
    out
}

fn steam_roots() -> Vec<PathBuf> {
    if cfg!(windows) {
        let mut roots = registered_steam();
        for usual in [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"] {
            let usual = PathBuf::from(usual);
            if !roots.iter().any(|r| same_folder(r, &usual)) {
                roots.push(usual);
            }
        }
        roots
    } else {
        std::env::var_os("HOME")
            .map(|h| vec![PathBuf::from(h).join(".local/share/Steam")])
            .unwrap_or_default()
    }
}

/// Where Steam says it is installed: the user's `SteamPath`, then the
/// machine's `InstallPath`. Read only; a missing key is just no answer.
#[cfg(windows)]
fn registered_steam() -> Vec<PathBuf> {
    use windows_registry::{CURRENT_USER, LOCAL_MACHINE};
    let read = |key: &windows_registry::Key, path: &str, name: &str| {
        key.open(path).and_then(|k| k.get_string(name)).ok()
    };
    let found = [
        read(CURRENT_USER, r"Software\Valve\Steam", "SteamPath"),
        read(
            LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Valve\Steam",
            "InstallPath",
        ),
        read(LOCAL_MACHINE, r"SOFTWARE\Valve\Steam", "InstallPath"),
    ];
    let mut roots: Vec<PathBuf> = Vec::new();
    for dir in found.into_iter().flatten() {
        let dir = steam_path(&dir);
        if !dir.as_os_str().is_empty() && !roots.iter().any(|r| same_folder(r, &dir)) {
            roots.push(dir);
        }
    }
    roots
}

#[cfg(not(windows))]
fn registered_steam() -> Vec<PathBuf> {
    Vec::new()
}

/// A path as Steam writes it in the registry (`c:/program files (x86)/steam`)
/// in Windows' own form.
#[cfg(any(windows, test))]
fn steam_path(value: &str) -> PathBuf {
    PathBuf::from(
        value
            .trim()
            .trim_end_matches(['/', '\\'])
            .replace('/', r"\"),
    )
}

/// The same folder, as Windows sees names: letter case doesn't count.
fn same_folder(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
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
    fn steam_registry_paths_take_windows_form_and_compare_without_case() {
        assert_eq!(
            steam_path("c:/program files (x86)/steam/"),
            PathBuf::from(r"c:\program files (x86)\steam")
        );
        assert_eq!(steam_path(r" D:\Steam\ "), PathBuf::from(r"D:\Steam"));
        assert!(same_folder(
            &steam_path("c:/program files (x86)/steam"),
            Path::new(r"C:\Program Files (x86)\Steam")
        ));
        assert!(!same_folder(Path::new(r"C:\Steam"), Path::new(r"D:\Steam")));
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
