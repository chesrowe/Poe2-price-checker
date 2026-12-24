//! The pure part of poe2-pricer: everything between "item text in hand" and
//! "price summary out", with no I/O and no async, so it builds and tests on any OS.

#![forbid(unsafe_code)]

pub mod account;
pub mod alerts;
pub mod backtest;
pub mod base;
pub mod build_compare;
pub mod bulk;
pub mod campaign;
pub mod category;
pub mod client_log;
pub mod config;
pub mod craft;
pub mod data;
pub mod debuffs;
pub mod drivers;
pub mod estimate;
pub mod filler;
pub mod find;
pub mod free_search;
pub mod game_data;
pub mod gems;
pub mod hideout;
pub mod history;
pub mod inventory;
pub mod item;
pub mod items;
pub mod kalguuran;
pub mod links;
pub mod live;
pub mod long_search;
pub mod loot_filter;
pub mod market;
pub mod matching;
pub mod ninja;
pub mod numbers;
pub mod optimize;
pub mod pack_layout;
pub mod parse;
pub mod passives;
pub mod planner;
pub mod pob;
pub mod pob_config;
pub mod pob_copy;
pub mod pob_items;
pub mod pob_skills;
pub mod pob_tree;
pub mod price;
pub mod pseudo;
pub mod query;
pub mod quick;
pub mod rotation;
pub mod route;
pub mod sheet;
pub mod socketables;
pub mod stats;
pub mod trade;
pub mod trader;
pub mod triage;
pub mod update;
pub mod versus;
pub mod waystone;

pub use config::{Config, ConfigError, ListingStatus};
pub use item::ParsedItem;
pub use parse::{ParseError, parse};
