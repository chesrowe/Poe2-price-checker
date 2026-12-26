//! Reads files out of Path of Exile 2's Steam install (`Bundles2/`) and
//! decodes the game's DDS images and data tables (`dat`, `tables`), and
//! follows its log (`client_log`).
//! Read-only: nothing in the game folder is ever written.
//!
//! The format is the one `poe_data_tools` and LibGGPK3 read: an index bundle
//! names every file by a hash of its path, and each file is a byte range in
//! one Oodle-compressed bundle.

#![forbid(unsafe_code)]

pub mod bundle;
pub mod campaign_tables;
pub mod client_log;
pub mod craft_tables;
pub mod dat;
pub mod dds;
pub mod index;
pub mod locate;
pub mod tables;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use bundle::Bundle;
use index::{FileLoc, Index, path_hash};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("unexpected game file format: {0}")]
    Format(String),
    #[error("could not decompress: {0}")]
    Decompress(String),
    #[error("not in the game's files: {0}")]
    NotFound(String),
    #[error("image: {0}")]
    Image(String),
}

/// The game's files, read through the bundle index.
pub struct GameFiles {
    bundles_dir: PathBuf,
    index: Index,
}

impl GameFiles {
    /// Opens the install at `game_dir` (the folder holding `Bundles2`),
    /// indexing every file: a second or two, and a few hundred MB.
    pub fn open(game_dir: &Path) -> Result<Self, Error> {
        Self::open_with(game_dir, None)
    }

    /// Opens the install for reading only `paths`: as slow, far less memory.
    pub fn open_for(game_dir: &Path, paths: &[&str]) -> Result<Self, Error> {
        let wanted: HashSet<u64> = paths.iter().map(|p| path_hash(p)).collect();
        Self::open_with(game_dir, Some(&wanted))
    }

    fn open_with(game_dir: &Path, wanted: Option<&HashSet<u64>>) -> Result<Self, Error> {
        let bundles_dir = game_dir.join("Bundles2");
        let index_bundle = read_bundle(&bundles_dir.join("_.index.bin"), "_.index.bin")?;
        let index = Index::parse(&index_bundle, wanted)?;
        Ok(Self { bundles_dir, index })
    }

    /// Every file's path in the install at `game_dir`: several seconds and
    /// some hundreds of MB, for looking around the files.
    pub fn all_paths(game_dir: &Path) -> Result<Vec<String>, Error> {
        let index_bundle = read_bundle(&game_dir.join("Bundles2/_.index.bin"), "_.index.bin")?;
        index::all_paths(&index_bundle)
    }

    pub fn file_count(&self) -> usize {
        self.index.files.len()
    }

    pub fn contains(&self, path: &str) -> bool {
        self.index.files.contains_key(&path_hash(path))
    }

    /// One file's bytes, e.g. `Art/2DItems/Currency/CurrencyRerollRare.dds`.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, Error> {
        let loc = self
            .index
            .files
            .get(&path_hash(path))
            .ok_or_else(|| Error::NotFound(path.to_owned()))?;
        let name = &self.index.bundles[loc.bundle as usize];
        let bundle = read_bundle(&self.bundles_dir.join(format!("{name}.bundle.bin")), name)?;
        bundle.read(loc.offset as usize, loc.size as usize)
    }

    /// Reads many files, handing each to `each` as it comes. They come
    /// bundle by bundle, not in the order given: the game packs hundreds of
    /// pictures into one bundle, and [`GameFiles::read`] opens the whole
    /// bundle again for every one of them. One bundle is held at a time.
    pub fn read_each(&self, paths: &[&str], mut each: impl FnMut(&str, Result<Vec<u8>, Error>)) {
        // Which files each bundle holds. Ordered, so two runs hand the files
        // over in the same order.
        let mut by_bundle: BTreeMap<u32, Vec<(&str, FileLoc)>> = BTreeMap::new();
        for path in paths {
            match self.index.files.get(&path_hash(path)) {
                Some(loc) => by_bundle.entry(loc.bundle).or_default().push((path, *loc)),
                None => each(path, Err(Error::NotFound((*path).to_owned()))),
            }
        }
        for (bundle, files) in by_bundle {
            let name = &self.index.bundles[bundle as usize];
            let file = self.bundles_dir.join(format!("{name}.bundle.bin"));
            match read_bundle(&file, name) {
                Ok(opened) => {
                    for (path, loc) in files {
                        each(path, opened.read(loc.offset as usize, loc.size as usize));
                    }
                }
                // Every file in it fails, and the other bundles still come:
                // one bundle not downloaded mustn't lose the rest.
                Err(e) => {
                    let why = e.to_string();
                    for (path, _) in files {
                        each(path, Err(Error::Format(why.clone())));
                    }
                }
            }
        }
    }
}

fn read_bundle(path: &Path, name: &str) -> Result<Bundle, Error> {
    let data = std::fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    Bundle::parse(data, name)
}
