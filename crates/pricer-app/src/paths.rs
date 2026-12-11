//! Where the app keeps its files.
//!
//! Windows: the config in `%APPDATA%\poe2-pricer\config.toml`, the cache and
//! logs under `%LOCALAPPDATA%\poe2-pricer\`. Other systems use their own
//! equivalents (`~/.config`, `~/.local/share`), for the CLI.

use std::path::PathBuf;

use anyhow::{Context, Result};

const APP: &str = "poe2-pricer";

#[derive(Debug, Clone)]
pub struct Paths {
    pub config_file: PathBuf,
    pub cache_dir: PathBuf,
    pub log_dir: PathBuf,
}

impl Paths {
    /// The standard places for this user.
    pub fn discover() -> Result<Self> {
        let base = directories::BaseDirs::new().context("could not find the user's home folder")?;
        let local = base.data_local_dir().join(APP);
        Ok(Self {
            config_file: base.config_dir().join(APP).join("config.toml"),
            cache_dir: local.join("cache"),
            log_dir: local.join("logs"),
        })
    }
}
