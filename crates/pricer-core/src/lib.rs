//! The pure part of poe2-pricer: everything between "item text in hand" and
//! "price summary out", with no I/O and no async, so it builds and tests on any OS.

#![forbid(unsafe_code)]

pub mod config;
pub mod data;

pub use config::{Config, ConfigError, ListingStatus};
