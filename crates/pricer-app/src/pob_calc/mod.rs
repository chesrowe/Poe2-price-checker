//! Path of Building's own calculations: how an item would change the
//! build's DPS, life and defences, as PoB's item tooltip says it.
//!
//! The app's own copy of PoB (PoE2) is run without its window in a helper process,
//! `poe2-pricer pob-calc`: [`host()`] runs [`DRIVER`] with the LuaJIT built
//! into this program, which starts PoB as its headless mode does and
//! answers JSON lines. [`Calc`] starts the helper and asks it things. A
//! separate process, so nothing PoB does can stop the overlay. The copy is
//! fetched and kept up to date by [`crate::pob_copy`], not shipped.
//!
//! The driver keeps PoB to our cache folder: its settings live there (the
//! user's own `Settings.xml`, which holds PoB's sign-in, is never read),
//! it may write and remove files only there, and the network library is
//! never loaded.
//!
//! A file per subject: [`calc`] (one helper, asked one thing at a time),
//! [`service`] (the overlay's helpers and their queue), [`jobs`] (what is
//! asked and answered), [`optimize`] (the optimizer's runs), [`next_buys`] (a
//! result in the order to buy it), [`plan`] (unsaved changes kept beside a build), [`host`](mod@host) (what runs
//! inside the helper) and [`process`] (starting it). They were one file of
//! 3,300 lines until 2026-12-24. All of it is re-exported here, so the rest
//! of the app names `pob_calc::Calc` and needn't know which file holds it;
//! the imports below are shared by the files through `use super::*`.

// The overlay (Windows) uses all of it; the CLI, elsewhere, some.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, anyhow, bail};
use pricer_core::checkup;
use pricer_core::gems::GemsInfo;
use pricer_core::passives::{PassivesInfo, SmallRotation};
use pricer_core::pob::{
    CalcAnswer, CalcBuild, CalcSlot, Change, Edited, Edits, NewItem, NotesInfo, SkillAt,
};
use pricer_core::pob_config::ConfigInfo;
use pricer_core::pob_items::{ItemAnoints, ItemDb, ItemMods, ItemRunes, ItemsInfo};
use pricer_core::pob_skills::SkillsInfo;
use pricer_core::pob_tree::{NodeTip, RotationChange, TreeAlloc, TreeLayout};
use pricer_core::sheet::{Breakdown, CalcsInfo, SheetInfo};
use pricer_core::trader::{Score, SearchOptions, TraderInfo, UniquePick};
use serde_json::{Value, json};

mod calc;
pub mod files;
mod host;
mod jobs;
mod native;
mod next_buys;
mod optimize;
mod plan;
pub(crate) mod process;
mod service;
pub mod stopped;

pub use calc::*;
pub use host::*;
pub use jobs::*;
pub use next_buys::*;
pub use optimize::*;
pub use plan::*;
pub(crate) use process::*;
pub use service::*;

#[cfg(test)]
pub(crate) mod tests;
