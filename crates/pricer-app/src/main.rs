//! `poe2-pricer`: the price-check overlay on Windows, and a CLI that runs the
//! same pipeline from a saved item text on any OS.

mod ask;
mod backtest;
mod boss_times;
#[cfg_attr(not(windows), allow(dead_code, unused_imports, unused_macros))]
mod build_asks;
mod build_history;
mod build_part;
mod campaign;
mod check;
mod checkup;
mod clip_watch;
mod compare;
mod config_file;
mod craft_data;
mod deaths;
mod exceptional_scan;
mod flips;
mod free_memory;
mod game_data;
mod game_log;
mod game_ui;
mod gem_sockets;
mod gems;
#[cfg(windows)]
mod gui;
mod icons;
mod log_capture;
mod logging;
mod long_control;
mod long_search;
mod long_start;
mod loot_filter;
mod maps;
mod optimize;
mod passives;
mod paths;
mod planner;
mod pob;
mod pob_calc;
mod pob_copy;
#[cfg(windows)]
mod pob_import;
#[cfg_attr(not(windows), allow(dead_code))]
mod recap;
mod road;
mod rotation;
mod screen;
mod self_update;
mod shop;
mod trade_search;
mod trader;
mod tree_art;
mod ui_art;
mod upgrade_watch;
mod waystone;
// Only the overlay has windows; its rules are tested everywhere.
#[cfg_attr(not(windows), allow(dead_code))]
mod window_tabs;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

/// GGG's developer docs ask third-party tools to say this.
pub const NOT_AFFILIATED: &str =
    "This product isn't affiliated with or endorsed by Grinding Gear Games in any way.";

#[derive(Debug, Parser)]
#[command(
    name = "poe2-pricer",
    version,
    about = "Price-check Path of Exile 2 items",
    after_help = NOT_AFFILIATED
)]
struct Cli {
    /// Use this config file instead of the standard one.
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<PathBuf>,

    /// Keep downloaded data here instead of the standard cache folder.
    #[arg(long, global = true, value_name = "PATH")]
    cache_dir: Option<PathBuf>,

    /// Set when the app restarts itself after an update: wait for the
    /// process it replaces (this id) to end first.
    #[arg(long, hide = true, value_name = "PID")]
    wait_for: Option<u32>,

    /// Set when the app restarts itself after an update: the version it
    /// replaces (the "Updated to" notice says what changed since).
    #[arg(long, hide = true, value_name = "VERSION")]
    updated_from: Option<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum BacktestAction {
    /// Take a sample of rare listings into a folder: per category, ten
    /// listings in each of 18 price brackets, one search and one fetch a
    /// minute (about 3 hours for the default 11 categories). Run again to
    /// carry on. The overlay also keeps every rare listing its own checks
    /// fetch in `<cache>/backtest/observed`, a sample `run` reads too.
    Collect {
        /// The folder for the sample.
        #[arg(long)]
        out: PathBuf,
        /// Trade categories, comma-separated (default: every gear slot and
        /// the meta's weapons).
        #[arg(long, value_delimiter = ',')]
        categories: Vec<String>,
        /// Listings kept a category and price bracket (at most 10: one fetch).
        #[arg(long, default_value_t = 10)]
        per_bracket: usize,
        /// Trade league (default: the config's, else the current challenge league).
        #[arg(long)]
        league: Option<String>,
    },
    /// Replay checks against a sample and print the scores (offline).
    Run {
        /// The folder `collect` made.
        #[arg(long)]
        sample: PathBuf,
        /// Also write every replayed check here, as JSON lines.
        #[arg(long)]
        outcomes: Option<PathBuf>,
    },
}

// The command is parsed once and lives for the program's whole run, so
// the size of its biggest variant (`Optimize`, with its many options)
// costs nothing worth boxing fields for; boxing would only make the
// options harder to read where they're used. (A merge had left this on
// the backtest's actions, put in above it.)
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Subcommand)]
enum Command {
    /// Parse an item's clipboard text and print it as JSON.
    Parse {
        /// A file holding the item text the game copied (`-` for standard input).
        #[arg(long)]
        file: PathBuf,
    },
    /// Print the trade search an item would send, without sending it.
    Query {
        /// A file holding the item text the game copied (`-` for standard input).
        #[arg(long)]
        file: PathBuf,
        /// Print the whole plan (every stat, on or off) instead of the request.
        #[arg(long)]
        plan: bool,
    },
    /// Price items: the whole pipeline, network included. Give several
    /// files (or one twice) to see later checks answered from the cache.
    Check {
        /// A file holding the item text the game copied (`-` for standard input).
        #[arg(long, required = true)]
        file: Vec<PathBuf>,
        /// Trade league to search (default: the config's, else the current challenge league).
        #[arg(long)]
        league: Option<String>,
        /// Print each result as JSON.
        #[arg(long)]
        json: bool,
        /// Also ask the trade site's bulk exchange (currency, runes and
        /// other stackables): one more request an item.
        #[arg(long)]
        bulk: bool,
        /// With --bulk: only sellers with at least this many in stock.
        #[arg(long, requires = "bulk")]
        min_stock: Option<u32>,
    },
    /// Price an item in the overlay's panel and save a screenshot of it, then
    /// quit (Windows). No game, hotkey or mouse needed.
    Preview {
        /// A file holding the item text the game copied (`-` for standard input).
        #[arg(long, required_unless_present = "market")]
        file: Option<PathBuf>,
        /// The PNG to write.
        #[arg(long)]
        out: PathBuf,
        /// Show this listing's tooltip, as if hovered (0 is the first row).
        #[arg(long)]
        hover: Option<usize>,
        /// Where the "cursor" is, in screen pixels: the panel opens beside it.
        #[arg(long, num_args = 2, value_names = ["X", "Y"], default_values_t = [200, 150])]
        at: Vec<i32>,
        /// Where the panel shows: `other` (a monitor other than the main
        /// one, or off every screen if there is just one), `off` or `main`.
        /// `--at` is read as if on the main monitor either way.
        #[arg(long, value_enum, default_value_t)]
        screen: screen::Screen,
        /// For a stackable, press "Bulk offers" and show them too.
        #[arg(long)]
        bulk: bool,
        /// For an item that waits for Search (a rare, say), press Search.
        #[arg(long)]
        search: bool,
        /// Show the first filler mod's tooltip, as if hovered.
        #[arg(long)]
        hover_filler: bool,
        /// Press "Live alert" on the trade search and show the Live tab once
        /// listings come. Only against a stand-in trade site
        /// (POE2_PRICER_TRADE_URL), with a made-up session.
        #[arg(long)]
        live: bool,
        /// Show "Market at a glance" at this tab (e.g. Currency, Omens,
        /// "Soul Cores", Recent or Favourites) instead of pricing an item.
        #[arg(long)]
        market: Option<String>,
    },
    /// Run a script of steps against the overlay (Windows): price items,
    /// open the Market, hover, click, type, take pictures, dump the widgets
    /// and the app's state, check what shows. The steps are listed in
    /// `crates/pricer-app/src/gui/harness.rs`; `scripts/harness_mock.py`
    /// runs a script offline against the stand-in sites.
    Harness {
        /// The script: a JSON array of steps.
        #[arg(long)]
        script: PathBuf,
        /// Where pictures, dumps and `transcript.jsonl` go.
        #[arg(long)]
        out_dir: PathBuf,
        /// Where the "cursor" is, in screen pixels: panels open beside it.
        #[arg(long, num_args = 2, value_names = ["X", "Y"], default_values_t = [200, 150])]
        at: Vec<i32>,
        /// Where panels show: `other` (a monitor other than the main one, or
        /// off every screen if there is just one), `off` or `main`. `--at`
        /// is read as if on the main monitor either way.
        #[arg(long, value_enum, default_value_t)]
        screen: screen::Screen,
    },
    /// How well the pricer prices real rares: take a sample of listings
    /// from the trade site once (`collect`), then replay a check for each
    /// against the rest, offline, and score the estimates (`run`).
    Backtest {
        #[command(subcommand)]
        action: BacktestAction,
    },
    /// "Market at a glance": what poe.ninja says each item of a category is
    /// worth, and the rates between divine, exalted and chaos.
    Market {
        /// The category: Currency, Omens, "Soul Cores", Runes, Essences,
        /// Abyss, Forgemarks, Breach, Delirium, Expedition, Fragments,
        /// Idols, "Uncut Gems" or Verisium.
        #[arg(long, default_value = "Currency")]
        tab: String,
        /// Trade league (default: the config's, else the current challenge league).
        #[arg(long)]
        league: Option<String>,
        /// Print the board as JSON.
        #[arg(long)]
        json: bool,
        /// Show at most this many items.
        #[arg(long, default_value_t = 25)]
        top: usize,
    },
    /// What the game's log (Client.txt) says lately: areas entered,
    /// level-ups, deaths, whispers and buyers, trades, rewards, NPC speech.
    /// Only read and shown; nothing is sent to the game.
    Log {
        /// The log file (default: the configured install's, else the newest
        /// install's).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// Show this many of the latest events.
        #[arg(long, default_value_t = 30)]
        last: usize,
        /// Keep showing new events as the game writes them (Ctrl+C stops).
        #[arg(long)]
        follow: bool,
        /// Print events as JSON lines.
        #[arg(long)]
        json: bool,
        /// Show public chat too (global, trade, party, guild); whispers
        /// are always shown.
        #[arg(long)]
        chat: bool,
    },
    /// The Path of Building build the panel compares items with: its
    /// character and gear, and with --item, how that item compares. Only
    /// reads PoB's saved build files.
    Pob {
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// An item's text: compare it with what the build wears in its slot.
        #[arg(long, value_name = "PATH")]
        item: Option<PathBuf>,
        /// Print it as JSON.
        #[arg(long)]
        json: bool,
        /// With --item: also ask Path of Building's calculations how the
        /// item changes the build's DPS, life and defences (Windows).
        #[arg(long, requires = "item")]
        dps: bool,
        /// With --dps: the skill PoB's numbers are for (default: the
        /// config's pob_skill, else the build's own main skill).
        #[arg(long, requires = "dps", value_name = "NAME")]
        skill: Option<String>,
    },
    /// Edit the Path of Building build as PoB's own tabs do, without
    /// opening PoB: each change in turn, with what it does to the build's
    /// numbers. Nothing is written to the build without --save (the old
    /// file is kept in the cache): edits not saved are kept as the build's
    /// plan, here and in the overlay, until saved or dropped (--drop). A change is JSON: {"kind":"alloc","node":N},
    /// {"kind":"dealloc","node":N}, {"kind":"config","var":"enemyIsBoss",
    /// "value":"Uber"}, {"kind":"gem","group":1,"gem":2,"level":20},
    /// {"kind":"group","group":1,"enabled":false} (or "weapon_sets":[2]), {"kind":"equip","slot":
    /// "Ring 1","item":"<item text>"}, {"kind":"unequip","slot":"Gloves"},
    /// {"kind":"level","level":90}, or "undo" / "redo".
    PobEdit {
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// The skill PoB's numbers are for (default: the config's
        /// pob_skill, else the build's own main skill).
        #[arg(long, value_name = "NAME")]
        skill: Option<String>,
        /// Write the edited build to its file.
        #[arg(long)]
        save: bool,
        /// With --save: even if the file changed while editing.
        #[arg(long, requires = "save")]
        anyway: bool,
        /// Drop the plan on the build (edits not saved, kept between runs
        /// and shared with the overlay) before any change.
        #[arg(long, conflicts_with = "save")]
        drop: bool,
        /// The changes, in order.
        #[arg(required_unless_present = "drop", value_name = "CHANGE")]
        changes: Vec<String>,
    },
    /// Send the Path of Building build (with its plan, e.g. the optimizer's
    /// changes put in by pob-edit or the overlay) to PoE2's in-game Build
    /// Planner: writes it as a `.build` file to Documents\My Games\Path of
    /// Exile 2\BuildPlanner, the folder the game's passive tree lists
    /// (its "Build Planner" button, top left). The game picks it up while
    /// running. Sending the same build again replaces its file.
    Planner {
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// The name the game lists it by (default: the build's own).
        #[arg(long, value_name = "NAME")]
        name: Option<String>,
        /// Write to this folder instead of the game's.
        #[arg(long, value_name = "DIR")]
        out: Option<PathBuf>,
        /// Take the build (by --name, else the build file's name) off the
        /// game's list instead: deletes its file, if the app wrote it.
        #[arg(long)]
        remove: bool,
        /// Take every build the app sent off the game's list (files others
        /// wrote, like poe.ninja's, stay).
        #[arg(long, conflicts_with_all = ["remove", "name", "file"])]
        remove_all: bool,
    },
    /// Import your character into the Path of Building build, as PoB's
    /// Import tab does, without opening PoB (Windows): signs in to GGG the
    /// first time (in the browser, as Path of Building does), fetches the
    /// character and runs PoB's own import code, then saves the build (the
    /// old one is kept in the cache).
    PobImport {
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// The character (default: the one playing, else the one the build
        /// was imported from, else the last one played).
        #[arg(long)]
        character: Option<String>,
        /// Items and skills only: leave the passive tree as it is.
        #[arg(long)]
        items_only: bool,
        /// Sign in again first.
        #[arg(long)]
        sign_in: bool,
        /// Forget the sign-in, and import nothing.
        #[arg(long, conflicts_with_all = ["sign_in", "file", "character"])]
        sign_out: bool,
    },
    /// Path of Building's "Trade for these items", as the Trader window
    /// does it (Windows): the build's slots; with --slot, PoB's weighted
    /// search for that slot; with --search, the listings it finds, scored
    /// by PoB against the build.
    Trader {
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// The slot: `Helmet`, `Ring 1`, `Weapon 1`...
        #[arg(long)]
        slot: Option<String>,
        /// Send the search to the trade site and score what it finds.
        #[arg(long, requires = "slot")]
        search: bool,
        /// Listings to fetch (default: the config's trader_listings).
        #[arg(long, requires = "search")]
        listings: Option<usize>,
        /// The trade site's listing status (default: the config's).
        #[arg(long, value_parser = ["securable", "available", "online", "any"])]
        status: Option<String>,
        /// The stats to weigh, as `trader_weights` takes them
        /// (`RotationDPS:1, TotalEHP:0.3`; RotationDPS is the build's
        /// kept skill rotation's DPS); default: the config's. Lets a run
        /// try weights without changing the config the overlay uses.
        #[arg(long)]
        weights: Option<String>,
        /// The weapon set (1, 2, or 3 where the build has a third) whose
        /// weapon slots are listed and whose numbers PoB works out;
        /// default: the one the build has in use.
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=3))]
        weapon_set: Option<u8>,
        /// Which of the build's kept skill rotations RotationDPS plays
        /// out, by name; default: the Skill rotation window's picked one.
        #[arg(long)]
        rotation: Option<String>,
        /// For a jewel socket (`--slot "Jewel 60735"`, as the slots are
        /// listed): the kind of jewel to look for; default: Regular.
        #[arg(long, requires = "slot", value_parser = jewel_kind)]
        jewel: Option<pricer_core::trader::JewelKind>,
        /// For a weapon slot: the kind of item to look for (Shield,
        /// Buckler, Focus, Sceptre, Dagger...: those the slots list);
        /// default: the kind worn.
        #[arg(long, requires = "slot")]
        kind: Option<String>,
        /// Print it as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Looks for upgrades within a budget, as the Trader's "Tell me about
    /// upgrades" does: one search and one fetch a look, each good find
    /// really worn in a copy of the build. Nothing is changed or kept.
    Upgrades {
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// The most to pay, such as "3 divine" (default: the config's).
        #[arg(long)]
        budget: Option<String>,
        /// The least gain, in percent (default: the config's).
        #[arg(long)]
        least: Option<u32>,
        /// The stats to weigh, as `trader --weights`.
        #[arg(long)]
        weights: Option<String>,
        /// The kept skill rotation RotationDPS plays out, by name.
        #[arg(long)]
        rotation: Option<String>,
        /// How many looks, one after the other (each is a trade search).
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=12))]
        looks: u8,
        /// Print each look as a line of JSON.
        #[arg(long)]
        json: bool,
    },
    /// Looks for items for sale under what others ask for much the same, to
    /// sell on, as the Market's Flips tab does: one trade search and one
    /// fetch a look. Nothing is kept.
    Flips {
        /// The most to pay for one item, such as "5 divine" (default: the
        /// config's).
        #[arg(long)]
        spend: Option<String>,
        /// The least one must make (default: the config's).
        #[arg(long)]
        profit: Option<String>,
        /// How many looks, a minute and a half apart: faster, and the trade
        /// site blocks the player's price checks too.
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=20))]
        looks: u8,
        /// The currency exchange's gaps instead (poe.ninja only).
        #[arg(long, conflicts_with = "looks")]
        currency: bool,
        /// Print it as JSON.
        #[arg(long)]
        json: bool,
    },
    /// What is wrong with the character right now, worst first, each with
    /// its fix, as the Check-up window lists it: attributes short, supports
    /// doing nothing, resistances under the cap, empty slots and sockets,
    /// points not spent, campaign rewards missed. Only the build is read.
    Checkup {
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// The findings hidden in the window too.
        #[arg(long)]
        all: bool,
        /// Print it as JSON.
        #[arg(long)]
        json: bool,
    },
    /// One part of the build as short JSON, with the numbers changes to it
    /// are made by (groups, gems, passives, items), for the chat with Claude
    /// and for agents. Only the build is read.
    BuildPart {
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// Which part.
        #[arg(long)]
        part: build_part::Part,
        /// Only what has all these words. For passives, a search of the
        /// whole tree; without, the allocated notables and keystones.
        #[arg(long)]
        words: Option<String>,
        /// With `--part changes`: a JSON list of changes (as `pob-edit`
        /// takes them; `-` for standard input), said in words.
        #[arg(long, value_name = "PATH")]
        changes: Option<PathBuf>,
    },
    /// Asks Claude a question, with the app's own commands as its tools, as
    /// the "Ask Claude" window does. The API key is read from
    /// ANTHROPIC_API_KEY and each question costs money. What Claude would
    /// change is printed, never done.
    Ask {
        /// The question.
        question: String,
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// The cheaper of the two models.
        #[arg(long)]
        cheaper: bool,
    },
    /// The build's history, as the Build window's History tab has it: the
    /// character at each import that changed it, with its damage and
    /// toughness, as JSON. Entries are named by their time (unix seconds).
    BuildHistory {
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// Keep this build file in its character's history first.
        #[arg(long, value_name = "PATH")]
        add: Option<PathBuf>,
        /// When the added build was the character's, in unix seconds
        /// (default: when its file was saved).
        #[arg(long, value_name = "UNIX", requires = "add")]
        at: Option<u64>,
        /// The skill rotation the damage is of, by name, or "main
        /// skill" for that skill alone (default: the config's build_history_damage, else a
        /// boss rotation).
        #[arg(long, value_name = "NAME")]
        rotation: Option<String>,
        /// Work out the numbers that aren't by today's rules first: half a
        /// minute an entry and more with a skill rotation.
        #[arg(long)]
        work: bool,
        /// Compare two entries instead: every stat that differs, and what
        /// changed on the character.
        #[arg(long, num_args = 2, value_names = ["FROM", "TO"], conflicts_with = "work")]
        compare: Option<Vec<u64>>,
    },
    /// The next passive points (Windows): each passive the PoB build's
    /// tree reaches within a few points, with what Path of Building says
    /// it and the passives on the way give, best per point first. Only the
    /// PoB build is read; nothing is allocated.
    Passives {
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// How many points away to look.
        #[arg(long, default_value_t = pricer_core::passives::DEFAULT_DEPTH,
              value_parser = clap::value_parser!(u32).range(1..=pricer_core::passives::MAX_DEPTH as i64))]
        depth: u32,
        /// What to rank by, per point spent: both, damage, defence,
        /// rotation (the build's kept skill rotation's DPS), or one of Path
        /// of Building's stats (PoisonDPS, BleedDPS, Armour...); default:
        /// the config's passives_rank.
        #[arg(long)]
        by: Option<String>,
        /// List small passives too.
        #[arg(long)]
        small: bool,
        /// With `--by rotation`: which of the build's kept skill rotations,
        /// by name (default: the config's passives_rotation, else the one
        /// picked in the Skill rotation window).
        #[arg(long)]
        rotation: Option<String>,
        /// The skill PoB's numbers are for (default: the config's
        /// pob_skill, else the build's own main skill).
        #[arg(long)]
        skill: Option<String>,
        /// How many to list.
        #[arg(long, default_value_t = 25)]
        top: usize,
        /// Print it as JSON.
        #[arg(long)]
        json: bool,
    },
    /// The skill gem planner (Windows): the main skill's supports and what
    /// each adds, then each support gem that can support it, by what Path
    /// of Building says it would change, best first. Only the PoB build is
    /// read; nothing is changed in it.
    Gems {
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// What to rank by: damage, both, defence, or one of Path of
        /// Building's stats (PoisonDPS, BleedDPS...).
        #[arg(long, default_value = "damage")]
        by: String,
        /// The skill to plan for, by name (default: the config's
        /// pob_skill, else the build's main skill).
        #[arg(long)]
        skill: Option<String>,
        /// List every gem: above the character's level, used by other
        /// skills, and losses too.
        #[arg(long)]
        all: bool,
        /// How many to list.
        #[arg(long, default_value_t = 25)]
        top: usize,
        /// Print it as JSON.
        #[arg(long)]
        json: bool,
    },
    /// The build optimizer: Path of Building searches the main skill's
    /// support gems, its uniques for each slot and the passive tree for
    /// the changes that give the most of a goal, keeping attribute
    /// requirements met and resistances where they were. Prints the
    /// changes in order; nothing is changed in the build.
    Optimize {
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// damage, defence, both, rotation (the skill rotation's DPS: the
        /// one picked in the Skill rotation window, or --rotation), or one
        /// of Path of Building's stats (PoisonDPS, BleedDPS, Armour...).
        #[arg(long, default_value = "damage")]
        goal: String,
        /// The build's skill rotation of this name, for --goal rotation
        /// (given alone, that goal).
        #[arg(long, value_name = "NAME")]
        rotation: Option<String>,
        /// Enemies in the pack for the rotation goal (default: the
        /// rotation's own).
        #[arg(long, value_name = "N")]
        pack: Option<u32>,
        /// Where the rotation goal's enemies stand (as `rotation
        /// --layout`; default: the rotation's own).
        #[arg(long, value_name = "LAYOUT[@SPACING]")]
        layout: Option<String>,
        /// How long the rotation goal's boss fight lasts (as `rotation
        /// --fight`; default: the rotation's own).
        #[arg(long, value_name = "SECONDS|off")]
        fight: Option<String>,
        /// The skill (default: the config's pob_skill, else the build's
        /// main skill).
        #[arg(long)]
        skill: Option<String>,
        /// Leave support gems as they are.
        #[arg(long)]
        no_gems: bool,
        /// Leave items as they are (no uniques tried).
        #[arg(long)]
        no_items: bool,
        /// Don't try anoints.
        #[arg(long)]
        no_anoints: bool,
        /// Don't try unique jewels in the tree's sockets.
        #[arg(long)]
        no_jewels: bool,
        /// Don't try runes, soul cores or idols in sockets.
        #[arg(long)]
        no_socketables: bool,
        /// Don't try unique flasks or charms.
        #[arg(long)]
        no_flasks: bool,
        /// Try no rare items.
        #[arg(long)]
        no_rares: bool,
        /// Make the rares from their bases' mods instead of buying them
        /// (by default each slot's rares are listings on the trade site,
        /// found by PoB's own weighted search: that needs the GGG sign-in
        /// with trade access, as the Trader does).
        #[arg(long)]
        craft_rares: bool,
        /// Try only these kinds of change (repeat for more): gems, uniques,
        /// rares, anoints, jewels, socketables, flasks, passives.
        #[arg(long, value_name = "KIND", value_parser = ["gems", "uniques", "rares", "anoints", "jewels", "socketables", "flasks", "passives"])]
        only: Vec<String>,
        /// Passive points to spend (default: those PoB counts unspent).
        #[arg(long)]
        points: Option<u32>,
        /// Allocated passives it may refund and spend elsewhere.
        #[arg(long, default_value_t = 0)]
        respec: u32,
        /// With --long: don't search whole passive trees (branches given up
        /// for ones further off), only add and refund a passive at a time.
        #[arg(long)]
        no_deep_passives: bool,
        /// A floor (percent) under the other side: EHP for a damage goal,
        /// damage for a defence goal; 0: none. None by default, but 90
        /// for the defence goal, which --balance doesn't weigh.
        #[arg(long, value_parser = clap::value_parser!(u32).range(0..=100))]
        keep: Option<u32>,
        /// Let resistances drop.
        #[arg(long)]
        any_resists: bool,
        /// Let movement speed drop.
        #[arg(long)]
        any_speed: bool,
        /// Let mana run out sooner while attacking nonstop.
        #[arg(long)]
        any_mana: bool,
        /// Let enemy hits stun more easily.
        #[arg(long)]
        any_stun: bool,
        /// Try gems and uniques above the character's level too.
        #[arg(long)]
        higher_level: bool,
        /// Stop after this many seconds (0: when nothing more gains).
        #[arg(long, default_value_t = 0)]
        seconds: u32,
        /// The most anything bought for a slot may cost (a unique by
        /// poe.ninja's price, a bought rare by its listing's), in the
        /// display currency, for slots without their own --slot-budget
        /// (uniques poe.ninja has no price for aren't tried then).
        #[arg(long)]
        budget: Option<f64>,
        /// A slot's own budget, as `SLOT=AMOUNT` with PoB's slot name
        /// (`"Ring 1=20"`); repeat for more.
        #[arg(long, value_name = "SLOT=AMOUNT", value_parser = slot_budget)]
        slot_budget: Vec<(String, f64)>,
        /// A slot to leave alone (PoB's name: `Helmet`, `Ring 1`,
        /// `Flask 2`...): nothing is bought for it, anointed or socketed
        /// in it; repeat for more.
        #[arg(long, value_name = "SLOT")]
        skip_slot: Vec<String>,
        /// The kinds a weapon slot may take, as `SLOT=KIND,KIND` with PoB's
        /// slot and base type names (`"Weapon 1=Dagger"`,
        /// `"Weapon 2=Shield,Focus"`), or `SLOT=any` for whatever fits; a
        /// weapon slot not named keeps the kind worn. Repeat for more.
        #[arg(long, value_name = "SLOT=KINDS", value_parser = slot_kind)]
        slot_kind: Vec<(String, Vec<String>)>,
        /// The window's DPS to EHP slider, in percent of DPS: 100 the goal
        /// alone, 0 EHP alone; between, the score is goal^share *
        /// EHP^(1 - share) (75: 1% more of the goal counts as much as 3%
        /// more EHP). Not for the defence and both goals.
        #[arg(long, default_value_t = pricer_core::optimize::BALANCE_START, value_parser = clap::value_parser!(u32).range(0..=100))]
        balance: u32,
        /// Count the life got back in this many seconds of a fight as EHP:
        /// regeneration, leech and gains on hit, less what the main skill
        /// costs in life (the window's "Look for life regen too"; it starts
        /// at 10). Needs --balance under 100, as it's part of EHP's side. To
        /// search for regeneration alone: --goal LifeRegen.
        #[arg(long, value_name = "SECONDS", value_parser = clap::value_parser!(u32).range(1..=60))]
        recovery: Option<u32>,
        /// poe.ninja's unique prices from a file (as `--save-prices`
        /// writes), instead of asking poe.ninja.
        #[arg(long, value_name = "PATH")]
        prices: Option<PathBuf>,
        /// Write the unique prices used to this file.
        #[arg(long, value_name = "PATH")]
        save_prices: Option<PathBuf>,
        /// A passive the build must have, by name or node id (repeat for
        /// more): kept from refunds, taken first when not allocated.
        #[arg(long, value_name = "PASSIVE")]
        always: Vec<String>,
        /// List the tree's passives whose name or text has these words
        /// (for --always), and stop.
        #[arg(long, value_name = "WORDS")]
        find_passive: Option<String>,
        /// Search both weapon sets together: weapon set 2 is told by this
        /// skill (set 1 by --skill and --goal). Set 2's weapons count for
        /// set 2 only, armour and jewellery for both, and passives may go
        /// to one set.
        #[arg(long, value_name = "SKILL")]
        set2_skill: Option<String>,
        /// Weapon set 2's goal: damage or one of Path of Building's stats.
        #[arg(
            long,
            value_name = "GOAL",
            default_value = "damage",
            requires = "set2_skill"
        )]
        set2_goal: String,
        /// How much weapon set 1 counts, in percent (set 2 counts the rest).
        #[arg(long, value_name = "PERCENT", default_value_t = 50, requires = "set2_skill",
            value_parser = clap::value_parser!(u32).range(0..=100))]
        set1_weight: u32,
        /// Then put the result in the order to buy it (the window's "Next
        /// buys"): each step the most for its price that leaves nothing
        /// broken. With --json, under `next_buys`.
        #[arg(long, conflicts_with = "long")]
        next_buys: bool,
        /// Print the answer as JSON.
        #[arg(long)]
        json: bool,
        /// The long search: whole passive trees first, then the
        /// optimizer's answer, then every unique alone, every two uniques (noting pairs worth more
        /// together), threes and fours of the most promising only, then
        /// exploring guided by those, for as long as it's let run. Rares
        /// as the set-up says: bought from trade within the slot's budget,
        /// or crafted with --craft-rares. Below normal priority, paused
        /// while the game is in front (unless the config's
        /// long_search_while_playing is on); kept on disk and resumed where it
        /// was when started again with the same set-up.
        #[arg(long)]
        long: bool,
        /// With --long: helpers searching at once (default: half the
        /// cores, at most 4).
        #[arg(long, requires = "long")]
        workers: Option<u32>,
        /// With --long: stop after this many hours (default: when asked).
        #[arg(long, requires = "long")]
        hours: Option<f64>,
        /// With --long: start again, forgetting what was found.
        #[arg(long, requires = "long")]
        fresh: bool,
        /// With --long: don't pause while the game is in front, whatever
        /// long_search_while_playing in the config says.
        #[arg(long, requires = "long")]
        no_pause: bool,
        /// With --long: print where every long search is, and stop.
        #[arg(long, requires = "long")]
        status: bool,
        /// With --long: ask every long search running to stop.
        #[arg(long, requires = "long")]
        stop: bool,
        /// The optimizer window's set-up (JSON), instead of these options
        /// (the window starts long searches this way).
        #[arg(long, value_name = "PATH")]
        ask_file: Option<PathBuf>,
        /// Print to this file (Windows; how a search started apart from
        /// everything has a log: long_start.rs).
        #[arg(long, value_name = "PATH", hide = true)]
        log: Option<PathBuf>,
    },
    /// The long searches (`optimize --long`) seen and steered from
    /// anywhere, also ones the optimizer window started or that died. For
    /// agents: add --json. Each waits until what it asked for has happened,
    /// and fails if it hasn't. Without --search: the one it can only mean,
    /// else it lists them.
    LongSearch {
        /// status: every search kept, or --search's. stop: keeps what it
        /// found, gives its memory back. pause: holds it until resume, its
        /// memory kept (about 1 GB a worker). resume: lets a paused one go
        /// on. continue: starts a stopped or dead one again from where it
        /// was, as its own program that outlives this one and whatever ran
        /// it (without --search: the one heard from last). restart: stop,
        /// then continue; also moves a search to this version of the app.
        #[arg(value_enum)]
        what: long_control::What,
        /// Which search: its id in status, or the start of it.
        #[arg(long, value_name = "ID")]
        search: Option<String>,
        /// With restart: from nothing, with the same set-up. What it had
        /// found is kept beside it, in a file ending in .before.
        #[arg(long)]
        fresh: bool,
        /// With continue and restart: workers at once (default: as many as
        /// it had; another number starts its stages again).
        #[arg(long, value_name = "N")]
        workers: Option<u32>,
        /// How many seconds to wait for it (a step can take minutes).
        #[arg(long, value_name = "SECONDS", default_value_t = 300)]
        wait: u64,
        /// Print the searches as JSON.
        #[arg(long)]
        json: bool,
    },
    /// The skill rotation's damage: Path of Building works out each step's
    /// skill under the step's own settings (Ambushing, the enemy Poisoned),
    /// and the rotation is played out over time (cooldowns, the poison
    /// limit, Necrotic Poison, Viper's Bite turning poisons Necrotic, poisons
    /// re-inflicted). Nothing is changed in the build.
    Rotation {
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// A step, in order (repeat for each): the skill's name, then `+`
        /// and any of ambush, no-ambush, poisoned, not-poisoned, necrotic,
        /// no-necrotic, triggered, x<N> (times in a row), part<N>,
        /// then=<setting>/<next|N|afterN>, no-effects, targets=<N|all>
        /// (enemies of the pack it reaches), spread=<N|all|none> (enemies
        /// it spreads the main target's strongest poison to, as Necrotic),
        /// distance=<metres> (how far the enemy is when it's used; default:
        /// as the build's Configuration has it).
        /// A step after Shroud Ambushes; Viper's Bite turns poisons
        /// Necrotic; Pestilent Volley spreads to the whole pack.
        /// None: the build's kept rotation.
        #[arg(long, value_name = "STEP")]
        step: Vec<String>,
        /// The skill used while a step waits for its cooldown (default:
        /// the last step's).
        #[arg(long, value_name = "SKILL")]
        filler: Option<String>,
        /// The skill used instead of the filler while the enemy isn't
        /// Poisoned (Viper Strike, with Viper's Bite the filler); `none`
        /// for the filler whatever the poison.
        #[arg(long, value_name = "SKILL")]
        filler_unpoisoned: Option<String>,
        /// Wait out cooldowns, using nothing meanwhile.
        #[arg(long, conflicts_with_all = ["filler", "filler_unpoisoned"])]
        wait: bool,
        /// Enemies in the pack (1 to 50): each step reaches as many as
        /// its targets= says, and the pack's DPS shows beside the main
        /// target's.
        #[arg(long, value_name = "N")]
        pack: Option<u32>,
        /// Where the enemies stand, in metres: `boss`, `clump` (6 within
        /// 0.8 m), `loose` (8 over 3 m), `line` (6, 1.5 m apart), `adds` (a
        /// boss and 4 adds 2.5 m off); `@N` stretches the gaps
        /// (`loose@1.5`). Each step then reaches the enemies within its
        /// area (Path of Building's radius). `none`: the pack on one spot,
        /// reached by targets=, as before the grid. Sets the pack's size.
        #[arg(long, value_name = "LAYOUT[@SPACING]")]
        layout: Option<String>,
        /// Leave out the skills the steps trigger by themselves (Virulent
        /// Burst after an Ambush, Impaling Blade, Cloud of Vipers).
        #[arg(long)]
        no_triggers: bool,
        /// Enemies of the pack Viper's Bite's serpent reaches (`all`, the
        /// default: it hits in an area around the bitten enemy).
        #[arg(long, value_name = "N|all")]
        serpent_targets: Option<String>,
        /// The enemies die, a fresh pack following each one killed (for
        /// Bursting Plague's Plague Burst, which goes off on a death): each
        /// one's life (`--kills 5000`), or `pob` (the default with no value:
        /// Path of Building's normal monster at its enemy level), or `off`.
        /// The answer says how fast a pack dies.
        #[arg(long, value_name = "LIFE|pob|off", num_args = 0..=1, default_missing_value = "pob")]
        kills: Option<String>,
        /// With --kills: one enemy of the pack (the one nearest you, struck
        /// first; on `adds` the boss) has N times the others' life, a rare
        /// or a boss (`--tough 8`), or `off`. The answer says when it dies,
        /// and on a pack the same rotation on it alone.
        #[arg(long, value_name = "N|off")]
        tough: Option<String>,
        /// What every step is worked out against: `normal`, `rare`, `boss`
        /// (a unique at the character's level), `pinnacle` (level 82), or
        /// `config` (the default: the build's Configuration, or map
        /// monsters with --kills). "Against Rare or Unique Enemies" counts
        /// on all but `normal`.
        #[arg(long, value_name = "KIND")]
        enemy: Option<String>,
        /// About how many seconds the boss lives (`--fight 10`): the DPS is
        /// then over that fight from its first second, so damage that pays
        /// late (long poisons) counts only as far as it's dealt by then. Or
        /// `off` (the default): the long run, once all has built up. Of no
        /// account with --kills.
        #[arg(long, value_name = "SECONDS|off")]
        fight: Option<String>,
        /// Traps set before the boss wakes, going off as you break Stealth
        /// and costing the fight no time ("Shrapnel Trap x4, Poison Trap
        /// x3": one of each in turn, the first named first), or `off` / `on` for the ones the rotation has. Needs a
        /// fight's length (--fight); the DPS without them is shown too.
        #[arg(long, value_name = "TRAPS|off|on")]
        opener: Option<String>,
        /// Which of the build's named rotations (default: the one picked
        /// in the Skill rotation window). With --step and --save, a name
        /// the build hasn't yet makes a new rotation.
        #[arg(long, value_name = "NAME")]
        name: Option<String>,
        /// Print the rotation (the steps given, else the build's) as the
        /// code the Skill rotation window's "Paste rotation" reads, to send
        /// to someone, and nothing else. --name names it. With --step it
        /// needs no build and no Path of Building, so skill names aren't
        /// checked: spell them as the game does.
        #[arg(long, conflicts_with_all = ["save", "json", "paste"])]
        copy: bool,
        /// Work out the rotation in this code ("Copy rotation", or --copy)
        /// on the build. With --save it's added beside the build's own and
        /// picked, never written over one.
        #[arg(long, value_name = "CODE", conflicts_with_all = ["step", "name"])]
        paste: Option<String>,
        /// Keep these steps as the build's rotation (the Skill rotation
        /// window shows them); with --name, that rotation is picked.
        #[arg(long)]
        save: bool,
        /// Print the answer as JSON.
        #[arg(long)]
        json: bool,
    },
    /// What a waystone's mods do to the build, by Path of Building: the
    /// hits survived, recovery and killing time in a map without mods and
    /// in this one, and what each mod does (the panel's waystone check).
    Waystone {
        /// The waystone's text, as the game copies it (Ctrl+Alt+C).
        #[arg(long, value_name = "PATH")]
        file: PathBuf,
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        build: Option<PathBuf>,
        /// Print the answer as JSON.
        #[arg(long)]
        json: bool,
    },
    /// For agents: the build and named variants of it, worked out side by
    /// side by Path of Building, on a scratch copy (the build, its plan and
    /// the kept rotations are never written; nothing to clean up). Each
    /// variant is a list of pob-edit changes, and optionally its own
    /// rotation steps and settings; each starts from the base. Reports PoB
    /// output stats (default: the headline DPS, Life, EnergyShield,
    /// TotalEHP) and the rotation's DPS, single target and pack, with
    /// deltas against the base. --variant 'trap=[{"kind":"add_gem",
    /// "group":0,"name":"Poison Trap"}]', or a variant object: {"name":
    /// "trap","changes":[...],"steps":["Poison Trap","Viper Strike"],
    /// "filler":"..","filler_unpoisoned":"..","wait":false,"pack":5,
    /// "no_triggers":false,"serpent_targets":"all","kills":"pob"|5000|"off",
    /// "tough":8|"off","enemy":"rare","fight":10|"off",
    /// "opener":"Shrapnel Trap x4"|"off"}. Exits 1 if a variant failed (its error is in the output; the others still run).
    Compare {
        /// The build file (default: your character's, else the newest).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// The skill PoB's numbers are for (default: the config's
        /// pob_skill, else the build's own main skill).
        #[arg(long, value_name = "NAME")]
        skill: Option<String>,
        /// A variant: NAME=JSON, the JSON a list of changes or a variant
        /// object (repeat for each).
        #[arg(long, value_name = "NAME=JSON")]
        variant: Vec<String>,
        /// A JSON file with a list of variant objects (or {"variants":
        /// [...]}); `-` reads standard input. Runs before any --variant.
        #[arg(long, value_name = "PATH")]
        variants: Option<PathBuf>,
        /// A PoB output key to report (repeat; e.g. TotalEHP, FireResist,
        /// PoisonDPS, Minion.TotalDPS). Default: Life, EnergyShield,
        /// TotalEHP (the headline DPS is always reported, as `dps`).
        #[arg(long, value_name = "KEY")]
        stat: Vec<String>,
        /// Every number PoB has too (in --json; the table adds every stat
        /// a variant changed). The way to find a stat's key.
        #[arg(long)]
        all_stats: bool,
        /// The base rotation's steps, as `rotation --step` (default: the
        /// build's kept rotation; none kept: stats only).
        #[arg(long, value_name = "STEP")]
        step: Vec<String>,
        /// Which of the build's kept rotations (default: the picked one).
        #[arg(long, value_name = "NAME")]
        name: Option<String>,
        /// As `rotation --filler`.
        #[arg(long, value_name = "SKILL")]
        filler: Option<String>,
        /// As `rotation --filler-unpoisoned` (`none` for none).
        #[arg(long, value_name = "SKILL")]
        filler_unpoisoned: Option<String>,
        /// Wait out cooldowns, using nothing meanwhile.
        #[arg(long, conflicts_with_all = ["filler", "filler_unpoisoned"])]
        wait: bool,
        /// Enemies in the pack (1 to 50) for the rotation's pack DPS.
        #[arg(long, value_name = "N")]
        pack: Option<u32>,
        /// As `rotation --layout`.
        #[arg(long, value_name = "LAYOUT[@SPACING]")]
        layout: Option<String>,
        /// As `rotation --no-triggers`.
        #[arg(long)]
        no_triggers: bool,
        /// As `rotation --serpent-targets`.
        #[arg(long, value_name = "N|all")]
        serpent_targets: Option<String>,
        /// As `rotation --kills`.
        #[arg(long, value_name = "LIFE|pob|off", num_args = 0..=1, default_missing_value = "pob")]
        kills: Option<String>,
        /// As `rotation --tough`.
        #[arg(long, value_name = "N|off")]
        tough: Option<String>,
        /// As `rotation --enemy`.
        #[arg(long, value_name = "KIND")]
        enemy: Option<String>,
        /// As `rotation --fight`.
        #[arg(long, value_name = "SECONDS|off")]
        fight: Option<String>,
        /// As `rotation --opener`.
        #[arg(long, value_name = "TRAPS|off|on")]
        opener: Option<String>,
        /// Only PoB's stats: leave the rotation out (quicker).
        #[arg(long, conflicts_with_all = ["step", "name"])]
        no_rotation: bool,
        /// The base is the build as saved: its plan (edits not saved,
        /// which every window and this command otherwise include) left out.
        #[arg(long)]
        saved: bool,
        /// Print the answer as JSON.
        #[arg(long)]
        json: bool,
    },
    /// The app's own copy of Path of Building: fetches PoB's newest
    /// release from its GitHub, checks it by running it, and uses it from
    /// then on (the version before is kept).
    PobUpdate {
        /// Fetch and check the newest even if it was held back.
        #[arg(long)]
        now: bool,
        /// Go back to the version used before.
        #[arg(long, conflicts_with = "now")]
        back: bool,
    },
    /// Path of Building's calculations, for the overlay and `pob --dps`:
    /// runs PoB without its window, answering on standard input and
    /// output.
    #[command(hide = true)]
    PobCalc {
        #[arg(long)]
        pob_dir: PathBuf,
    },
    /// The overlay's login window for pathofexile.com, which answers with
    /// the session on standard output (see `gui/login.rs`).
    #[cfg(windows)]
    #[command(hide = true)]
    LoginWindow {
        #[arg(long)]
        site: String,
        #[arg(long)]
        profile: PathBuf,
        /// Off every screen, for harness runs.
        #[arg(long)]
        out_of_the_way: bool,
    },
    /// The campaign's permanent rewards (the passive tree's ring of bonuses,
    /// the Books of Specialisation) and which of them a character has, as
    /// the game's log tells. Only reads the log and the game's files.
    Campaign {
        /// The log file (default: the configured install's, else the newest
        /// install's).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// The character (default: the one the log last saw playing).
        #[arg(long)]
        character: Option<String>,
        /// Print it as JSON.
        #[arg(long)]
        json: bool,
        /// Ask GGG for the character's passives first (Windows; signed
        /// in for the PoB import): the bonuses it has.
        #[arg(long)]
        ask: bool,
    },
    /// The death journal as JSON: a character's deaths, newest first, what
    /// was read off each Death Summary's picture, and which damage did the
    /// most lately. Reads the game's log and the journal; writes nothing.
    Deaths {
        /// The log file (default: the game's).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// The character (default: the one who died last).
        #[arg(long)]
        character: Option<String>,
        /// Instead, read this picture (PNG) of a Death Summary as the
        /// overlay does, and print what it says (Windows only).
        #[arg(long, value_name = "PNG", conflicts_with_all = ["file", "character"])]
        picture: Option<PathBuf>,
    },
    /// The boss timer's kills and averages as JSON, newest first: how long
    /// the player's bosses take to die.
    BossTimes {
        /// Only this character's.
        #[arg(long)]
        character: Option<String>,
        /// Instead, look for a boss's health bar and the "Map Completed"
        /// notice in this picture (PNG) of the whole screen, as the timer
        /// does when it starts and stops by itself (Windows only).
        #[arg(long, value_name = "PNG", conflicts_with = "character")]
        picture: Option<PathBuf>,
    },
    /// The map tracker as JSON: a character's maps, newest first (time,
    /// deaths, experience, the waystone's mods where known), and the
    /// averages by map and by waystone mod. Reads the game's log and what
    /// the overlay kept; writes nothing.
    Maps {
        /// The log file (default: the game's).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// The character (default: the one who ran a map last).
        #[arg(long)]
        character: Option<String>,
    },
    /// The Road to 100 window's numbers as JSON: the character's
    /// experience, its pace and maps to the next level, what a death costs
    /// in play, the omen. Reads the game's log and what GGG last answered;
    /// asks nothing (`campaign --ask` does) and writes nothing.
    Road {
        /// The log file (default: the game's).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// The character (default: the one the log last saw playing).
        #[arg(long)]
        character: Option<String>,
    },
    /// Write the loot filter once: NeverSink's filter with price rules from
    /// poe.ninja on top, as the Loot filter window sets them
    /// (`loot_filter.json` beside the config), to the game's filter folder
    /// (Documents\My Games\Path of Exile 2). The game loads it when it is
    /// picked (or reloaded) in its Options.
    LootFilter {
        /// Write here instead of the game's folder.
        #[arg(long, value_name = "PATH")]
        out: Option<PathBuf>,
        /// Run our own slow scan of exceptional bases' prices now (one
        /// trade search and one fetch a minute, a couple of hours; carries
        /// on where a stopped one left off), then write the filter.
        #[arg(long)]
        scan_bases: bool,
    },
    /// Extract the currency icons, and the fonts and tooltip art the panel
    /// draws with, from the game's files into the cache folder. The overlay
    /// does this by itself; this shows what happens.
    Icons,
    /// Look around the game's files: list the paths holding every word
    /// given (any case), or with --extract write one file out (a .dds as
    /// PNG). Only reads the install.
    #[command(hide = true)]
    GameFiles {
        /// Words each listed path must hold.
        words: Vec<String>,
        /// The path of one file to write out instead.
        #[arg(long, requires = "out")]
        extract: Option<String>,
        /// Where --extract writes.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// A quick trade search, by hand (for agents): "what does a corrupted
    /// 3-socket <unique> go for?" without an item to copy. Named filters
    /// below, laid over an optional raw query for anything else the site
    /// takes. One search, then fetches of ten until --listings are in.
    /// Anonymous, through the same rate limiter as the overlay's checks.
    TradeSearch {
        /// A unique's name; its base is looked up in the trade site's item
        /// list (close names are suggested when it isn't found).
        #[arg(long)]
        name: Option<String>,
        /// A base type, e.g. "Mail Breaker" (any case, spaces optional; needed
        /// for a unique on several bases).
        #[arg(long = "type", value_name = "BASE")]
        base_type: Option<String>,
        /// A trade category: weapon.dagger, armour.chest, accessory.ring...
        #[arg(long)]
        category: Option<String>,
        /// unique, rare, magic, normal or nonunique.
        #[arg(long)]
        rarity: Option<String>,
        /// Only corrupted items (`--corrupted false`: only uncorrupted).
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        corrupted: Option<bool>,
        /// At least this many rune sockets.
        #[arg(long)]
        sockets: Option<u32>,
        /// At most this many rune sockets (with --sockets 3 --sockets-max 3: exactly 3).
        #[arg(long)]
        sockets_max: Option<u32>,
        /// Item level at least.
        #[arg(long)]
        ilvl: Option<u32>,
        /// Quality at least.
        #[arg(long)]
        quality: Option<u32>,
        /// A stat: its trade id or words of its text, with optional bounds:
        /// `"maximum Life=80"`, `"explicit.stat_123=5..9"`, `"attack speed=..20"`.
        /// Several are ANDed.
        #[arg(long = "stat", value_name = "STAT[=MIN[..MAX]]")]
        stats: Vec<String>,
        /// securable (instant buyout), available (default), online or any.
        #[arg(long, value_enum)]
        status: Option<StatusArg>,
        /// Only listings priced in this currency (exalted, divine, chaos...).
        #[arg(long)]
        price_in: Option<String>,
        /// At most this price (in --price-in's currency).
        #[arg(long)]
        price_max: Option<f64>,
        /// Keep every listing of a seller (the default keeps one a seller).
        #[arg(long)]
        all_per_seller: bool,
        /// The trade site's JSON for anything else (a file, or `-` for
        /// standard input): a whole request or its `query` object. The
        /// flags above are laid over it.
        #[arg(long, value_name = "FILE")]
        query: Option<PathBuf>,
        /// How many listings to fetch (at most 100).
        #[arg(long, default_value_t = 20)]
        listings: usize,
        /// Trade league (default: the config's, else the current challenge league).
        #[arg(long)]
        league: Option<String>,
        /// Print the request and stop: nothing is searched.
        #[arg(long)]
        dry_run: bool,
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Your own items for sale, as the trade site lists them (one search,
    /// then ten listings a fetch, spaced out).
    Shop {
        /// The seller (default: the account signed in to GGG).
        #[arg(long, value_name = "NAME#1234")]
        account: Option<String>,
        /// Trade league (default: the config's, else the current challenge league).
        #[arg(long)]
        league: Option<String>,
        /// Price each one too, and judge what it asks (JSON). A trade search
        /// an item, half a minute apart: they share your price checks'
        /// limits.
        #[arg(long)]
        price: bool,
        /// Print the listings as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show the config file's path and settings, writing the defaults on first run.
    Config,
}

/// `--status` for `trade-search`, as the site names them.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum StatusArg {
    Securable,
    Available,
    Online,
    Any,
}

impl From<StatusArg> for pricer_core::ListingStatus {
    fn from(s: StatusArg) -> Self {
        match s {
            StatusArg::Securable => Self::Securable,
            StatusArg::Available => Self::Available,
            StatusArg::Online => Self::Online,
            StatusArg::Any => Self::Any,
        }
    }
}

/// Sets the log level of messages on standard error (default `warn`).
const LOG_VAR: &str = "POE2_PRICER_LOG";

/// `trader --jewel`'s kinds, by the names the Trader window shows.
fn jewel_kind(name: &str) -> Result<pricer_core::trader::JewelKind, String> {
    use pricer_core::trader::JewelKind;
    JewelKind::named(name).ok_or_else(|| {
        let all: Vec<&str> = JewelKind::ALL.iter().map(|k| k.label()).collect();
        format!("one of: {}", all.join(", "))
    })
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<ExitCode> {
    let mut paths = paths::Paths::discover()?;
    // A preview or harness run (pictures, scripted clicks) mustn't change
    // the user's own config, recent checks or marks: on the default files
    // those stay in memory.
    let trial = matches!(
        cli.command,
        Some(Command::Preview { .. } | Command::Harness { .. })
    );
    paths.config_read_only = trial && cli.config.is_none();
    paths.user_data_read_only = trial && cli.cache_dir.is_none();
    if let Some(path) = cli.config {
        paths.config_file = path;
    }
    if let Some(path) = cli.cache_dir {
        // The overlay's log goes with it: a run on a scratch cache (a test)
        // doesn't write into the user's own log.
        paths.log_dir = path.join("logs");
        paths.cache_dir = path;
    }
    let config_path = paths.config_file.clone();
    let wait_for = cli.wait_for;
    let updated_from = cli.updated_from;
    logging::init(LOG_VAR, cli.command.is_none().then_some(&paths.log_dir));
    match cli.command {
        Some(Command::Parse { file }) => {
            let item = parse_file(&file)?;
            println!("{}", serde_json::to_string_pretty(&item)?);
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Query { file, plan }) => {
            let config = load_config(&config_path)?.config;
            let item = parse_file(&file)?;
            let options = pricer_core::query::QueryOptions::from_config(&config, None);
            let built = pricer_core::query::build(&item, &options);
            if plan {
                println!("{}", serde_json::to_string_pretty(&built)?);
            } else {
                println!("{}", serde_json::to_string_pretty(&built.to_request())?);
            }
            let mut described = String::new();
            check::describe_plan(&mut described, &built);
            eprint!("{described}");
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Check {
            file,
            league,
            json,
            bulk,
            min_stock,
        }) => {
            let config = load_config(&config_path)?.config;
            let items = file
                .iter()
                .map(|f| Ok((f.display().to_string(), parse_file(f)?)))
                .collect::<Result<Vec<_>>>()?;
            let bulk = bulk.then_some(min_stock);
            let all_ok = check::run(&config, &paths.cache_dir, &items, league, json, bulk)?;
            Ok(if all_ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        Some(Command::Backtest { action }) => {
            let config = load_config(&config_path)?.config;
            match action {
                BacktestAction::Collect {
                    out,
                    categories,
                    per_bracket,
                    league,
                } => {
                    let categories = if categories.is_empty() {
                        backtest::CATEGORIES
                            .iter()
                            .map(|c| (*c).to_owned())
                            .collect()
                    } else {
                        categories
                    };
                    backtest::collect(
                        &config,
                        &paths.cache_dir,
                        &out,
                        &categories,
                        per_bracket.min(10),
                        league,
                    )?;
                }
                BacktestAction::Run { sample, outcomes } => {
                    backtest::run(&config, &sample, outcomes.as_deref())?;
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Shop {
            account,
            league,
            price,
            json,
        }) => {
            let config = load_config(&config_path)?.config;
            shop::run(&config, &paths.cache_dir, account, league, price, json)?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::TradeSearch {
            name,
            base_type,
            category,
            rarity,
            corrupted,
            sockets,
            sockets_max,
            ilvl,
            quality,
            stats,
            status,
            price_in,
            price_max,
            all_per_seller,
            query,
            listings,
            league,
            dry_run,
            json,
        }) => {
            let config = load_config(&config_path)?.config;
            let base = query.as_deref().map(trade_search::read_query).transpose()?;
            let ask = pricer_core::free_search::Ask {
                base,
                name: None,
                base_type,
                category,
                rarity,
                corrupted,
                sockets_min: sockets,
                sockets_max,
                ilvl_min: ilvl,
                quality_min: quality,
                stats: Vec::new(),
                status: status.map(Into::into),
                collapse: !all_per_seller,
                price_in,
                price_max,
            };
            trade_search::run(trade_search::Request {
                config,
                cache_dir: paths.cache_dir.clone(),
                ask,
                name,
                stats,
                listings,
                league,
                dry_run,
                json,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Market {
            tab,
            league,
            json,
            top,
        }) => {
            let config = load_config(&config_path)?.config;
            let tab = pricer_core::market::tab(&tab).ok_or_else(|| {
                let names: Vec<&str> = pricer_core::market::TABS.iter().map(|t| t.label).collect();
                anyhow::anyhow!("no tab {tab:?}; try one of {}", names.join(", "))
            })?;
            check::market(&config, &paths.cache_dir, tab, league, json, top)?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Harness {
            script,
            out_dir,
            at,
            screen,
        }) => harness(
            &paths,
            &config_path,
            &script,
            &out_dir,
            (at[0], at[1]),
            screen,
        ),
        Some(Command::Preview {
            file,
            out,
            hover,
            at,
            screen,
            bulk,
            search,
            hover_filler,
            live,
            market,
        }) => {
            if live && !check::trade_is_a_stand_in() {
                anyhow::bail!(
                    "preview --live runs only against a stand-in trade site (POE2_PRICER_TRADE_URL)"
                );
            }
            let market = market
                .map(|name| {
                    let tabs = pricer_core::market::TABS;
                    if name.eq_ignore_ascii_case("recent") {
                        return Ok(tabs.len()); // the Recent checks tab
                    }
                    if name.eq_ignore_ascii_case("favourites") {
                        return Ok(tabs.len() + 1); // the Favourites tab
                    }
                    tabs.iter()
                        .position(|t| Some(t) == pricer_core::market::tab(&name))
                        .ok_or_else(|| anyhow::anyhow!("no market tab {name:?}"))
                })
                .transpose()?;
            preview(
                &paths,
                &config_path,
                PreviewArgs {
                    file,
                    out,
                    hover,
                    at: (at[0], at[1]),
                    screen,
                    bulk,
                    search,
                    hover_filler,
                    live,
                    market,
                },
            )
        }
        Some(Command::Pob {
            file,
            item,
            json,
            dps,
            skill,
        }) => {
            let config = load_config(&config_path)?.config;
            let calc = dps.then(|| pob::CalcPlace {
                calc_dir: paths.cache_dir.join("pob-calc"),
                skill: skill.unwrap_or_else(|| config.pob_skill.clone()),
            });
            pob::run(&pob::place(), file.as_deref(), item.as_deref(), json, calc)?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::PobEdit {
            file,
            skill,
            save,
            anyway,
            drop,
            changes,
        }) => {
            let config = load_config(&config_path)?.config;
            let place = pob::CalcPlace {
                calc_dir: paths.cache_dir.join("pob-calc"),
                skill: skill.unwrap_or_else(|| config.pob_skill.clone()),
            };
            pob::edit(
                &pob::place(),
                file.as_deref(),
                &place,
                &changes,
                save.then_some(anyway),
                drop,
            )?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Planner {
            file,
            name,
            out,
            remove,
            remove_all,
        }) => {
            let config = load_config(&config_path)?.config;
            if remove_all {
                let gone = planner::remove_all(out.as_deref())?;
                println!("removed {} build(s) from the in-game planner", gone.len());
                for path in gone {
                    println!("  {}", path.display());
                }
                return Ok(ExitCode::SUCCESS);
            }
            if remove {
                // No PoB needed: the file is named after the build's name,
                // which is its file's (PoB's own buildName).
                let name = match name {
                    Some(n) => n,
                    None => pob::build_name(&pob::place(), file.as_deref())?,
                };
                if planner::remove(&name, out.as_deref())? {
                    println!("removed {name} from the in-game planner");
                } else {
                    println!("{name} wasn't in the in-game planner");
                }
                return Ok(ExitCode::SUCCESS);
            }
            let place = pob::CalcPlace {
                calc_dir: paths.cache_dir.join("pob-calc"),
                skill: config.pob_skill.clone(),
            };
            pob::planner(
                &pob::place(),
                file.as_deref(),
                &place,
                name.as_deref(),
                out.as_deref(),
            )?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::PobImport {
            file,
            character,
            items_only,
            sign_in,
            sign_out,
        }) => {
            let config = load_config(&config_path)?.config;
            #[cfg(windows)]
            {
                let req = pob_import::Request {
                    contact_email: config.contact_email.clone(),
                    cache_dir: paths.cache_dir.clone(),
                    pob_build: pob::place(),
                    character: character.unwrap_or_default(),
                    // The character the game's log saw playing last, if
                    // the log can be read.
                    playing: campaign::playing(&config.game_dir, &paths.cache_dir, None)
                        .ok()
                        .flatten(),
                    file,
                    tree: !items_only,
                };
                pob_import::run(&req, sign_in, sign_out)?;
                Ok(ExitCode::SUCCESS)
            }
            #[cfg(not(windows))]
            {
                let _ = (config, file, character, items_only, sign_in, sign_out);
                anyhow::bail!("pob-import needs Windows (its GGG sign-in is kept there)")
            }
        }
        Some(Command::Trader {
            file,
            slot,
            search,
            listings,
            status,
            weights,
            weapon_set,
            rotation,
            jewel,
            kind,
            json,
        }) => {
            let config = load_config(&config_path)?.config;
            trader::run(trader::Request {
                config,
                cache_dir: paths.cache_dir.clone(),
                file,
                slot,
                search,
                listings,
                status,
                weights,
                weapon_set,
                rotation,
                jewel,
                kind,
                json,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Upgrades {
            file,
            budget,
            least,
            weights,
            rotation,
            looks,
            json,
        }) => {
            let mut config = load_config(&config_path)?.config;
            if let Some(b) = budget {
                config.upgrade_budget = b;
            }
            if let Some(l) = least {
                config.upgrade_least = l;
            }
            if let Some(w) = weights {
                config.trader_weights = w;
            }
            upgrade_watch::run(upgrade_watch::Request {
                config,
                cache_dir: paths.cache_dir.clone(),
                file,
                looks: usize::from(looks),
                rotation,
                json,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Flips {
            spend,
            profit,
            looks,
            currency,
            json,
        }) => {
            let mut config = load_config(&config_path)?.config;
            config.flip_spend = spend.unwrap_or(config.flip_spend);
            config.flip_profit = profit.unwrap_or(config.flip_profit);
            flips::run(&flips::Request {
                config: &config,
                cache_dir: &paths.cache_dir,
                looks: if currency { 0 } else { looks },
                json,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Checkup { file, all, json }) => {
            checkup::run(checkup::Request {
                config: load_config(&config_path)?.config,
                cache_dir: paths.cache_dir.clone(),
                file,
                all,
                json,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::BuildPart {
            file,
            part,
            words,
            changes,
        }) => {
            build_part::run(build_part::Request {
                config: load_config(&config_path)?.config,
                cache_dir: paths.cache_dir.clone(),
                file,
                part,
                words,
                changes,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Ask {
            question,
            file,
            cheaper,
        }) => {
            let config = load_config(&config_path)?.config;
            ask::run(ask::Request {
                contact: config.contact_email.clone(),
                tools: ask::Tools {
                    config: config_path.clone(),
                    cache_dir: paths.cache_dir.clone(),
                    build: file,
                },
                question,
                brain: if cheaper {
                    pricer_core::ask::cost::Brain::Cheaper
                } else {
                    pricer_core::ask::cost::Brain::Best
                },
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::BuildHistory {
            file,
            add,
            at,
            rotation,
            work,
            compare,
        }) => {
            let config = load_config(&config_path)?.config;
            let picked = Some(config.build_history_damage.clone()).filter(|d| !d.is_empty());
            build_history::run(build_history::Request {
                cache_dir: paths.cache_dir.clone(),
                file,
                add,
                at,
                rotation: rotation.or(picked),
                work,
                compare: compare.map(|c| (c[0], c[1])),
                config,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Passives {
            file,
            depth,
            by,
            small,
            rotation,
            skill,
            top,
            json,
        }) => {
            let mut config = load_config(&config_path)?.config;
            if let Some(skill) = skill {
                config.pob_skill = skill;
            }
            let by = pricer_core::passives::RankBy::parse(
                by.as_deref().unwrap_or(&config.passives_rank),
            );
            let rotation = rotation.unwrap_or_else(|| config.passives_rotation.clone());
            passives::run(passives::Request {
                rotation: Some(rotation).filter(|r| !r.trim().is_empty()),
                config,
                cache_dir: paths.cache_dir.clone(),
                file,
                depth,
                by,
                small,
                top,
                json,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Gems {
            file,
            skill,
            by,
            all,
            top,
            json,
        }) => {
            let mut config = load_config(&config_path)?.config;
            if let Some(skill) = skill {
                config.pob_skill = skill;
            }
            let by = pricer_core::passives::RankBy::parse(&by);
            gems::run(gems::Request {
                config,
                cache_dir: paths.cache_dir.clone(),
                file,
                by,
                all,
                top,
                json,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Optimize {
            file,
            goal,
            rotation,
            pack,
            layout,
            fight,
            skill,
            no_gems,
            no_items,
            no_anoints,
            no_jewels,
            no_socketables,
            no_flasks,
            no_rares,
            craft_rares,
            only,
            points,
            respec,
            no_deep_passives,
            keep,
            any_resists,
            any_speed,
            any_mana,
            any_stun,
            higher_level,
            seconds,
            budget,
            slot_budget,
            slot_kind,
            balance,
            recovery,
            skip_slot,
            prices,
            save_prices,
            always,
            find_passive,
            set2_skill,
            set2_goal,
            set1_weight,
            next_buys,
            json,
            long,
            workers,
            hours,
            fresh,
            no_pause,
            status,
            stop,
            ask_file,
            log,
        }) => {
            if let Some(log) = &log {
                long_start::print_to(log)?;
            }
            if long && status {
                long_search::status(&paths.cache_dir);
                return Ok(ExitCode::SUCCESS);
            }
            if long && stop {
                long_search::stop_all(&paths.cache_dir)?;
                return Ok(ExitCode::SUCCESS);
            }
            let mut config = load_config(&config_path)?.config;
            if let Some(skill) = skill {
                config.pob_skill = skill;
            }
            let weapon_sets = set2_skill.map(|skill| pricer_core::optimize::WeaponSets {
                skill,
                main: None,
                goal: set2_goal,
                weight: f64::from(set1_weight) / 100.0,
            });
            let kind = |k: &str| only.is_empty() || only.iter().any(|o| o == k);
            let weighed = !matches!(goal.as_str(), "defence" | "both");
            let ask = pricer_core::optimize::OptimizeRequest {
                goal,
                gems: !no_gems && kind("gems"),
                items: !no_items && kind("uniques"),
                rares: !no_rares && kind("rares"),
                rares_from: if craft_rares {
                    pricer_core::optimize::RareSource::Craft
                } else {
                    pricer_core::optimize::RareSource::Trade
                },
                anoints: !no_anoints && kind("anoints"),
                jewels: !no_jewels && kind("jewels"),
                socketables: !no_socketables && kind("socketables"),
                flasks: !no_flasks && kind("flasks"),
                passives: kind("passives"),
                // u32::MAX: PoB's count of points unspent.
                points: points.unwrap_or(u32::MAX),
                respec,
                deep_passives: !no_deep_passives,
                // As the window: with the balance weighing EHP in, no
                // floor unless asked for.
                keep: f64::from(keep.unwrap_or(if weighed { 0 } else { 90 })) / 100.0,
                keep_resists: !any_resists,
                keep_speed: !any_speed,
                keep_mana: !any_mana,
                keep_stuns: !any_stun,
                higher_level,
                seconds,
                budget: budget.unwrap_or(0.0),
                slot_budgets: slot_budget.into_iter().collect(),
                slot_kinds: slot_kind.into_iter().collect(),
                balance: weighed.then(|| f64::from(balance) / 100.0),
                // As the window: left out where it decides nothing.
                recovery: recovery.filter(|_| weighed && balance < 100).map(f64::from),
                skip_slots: skip_slot,
                weapon_sets,
                ..Default::default()
            };
            let request = optimize::Request {
                config,
                cache_dir: paths.cache_dir.clone(),
                file,
                ask,
                prices,
                save_prices,
                always,
                find_passive,
                rotation,
                pack,
                layout,
                fight,
                ask_file,
                next_buys,
                json,
            };
            if long {
                long_search::run(
                    request,
                    long_search::LongRun {
                        workers,
                        hours,
                        fresh,
                        pause: !no_pause,
                        config_file: Some(paths.config_file.clone()),
                        ..long_search::LongRun::default()
                    },
                )?;
            } else {
                optimize::run(request)?;
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::LongSearch {
            what,
            search,
            fresh,
            workers,
            wait,
            json,
        }) => {
            long_control::run(&long_control::Request {
                config_file: paths.config_file.clone(),
                cache_dir: paths.cache_dir.clone(),
                what,
                search,
                fresh,
                workers,
                wait: std::time::Duration::from_secs(wait),
                json,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Rotation {
            file,
            step,
            filler,
            filler_unpoisoned,
            wait,
            pack,
            layout,
            no_triggers,
            serpent_targets,
            kills,
            tough,
            enemy,
            fight,
            opener,
            name,
            copy,
            paste,
            save,
            json,
        }) => {
            let config = load_config(&config_path)?.config;
            rotation::run(rotation::Request {
                config,
                cache_dir: paths.cache_dir.clone(),
                file,
                steps: step,
                filler,
                filler_unpoisoned,
                wait,
                pack,
                layout,
                no_triggers,
                serpent_targets,
                kills,
                tough,
                enemy,
                fight,
                opener,
                name,
                copy,
                paste,
                save,
                json,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Waystone { file, build, json }) => {
            let config = load_config(&config_path)?.config;
            waystone::run(&config, &paths.cache_dir, &parse_file(&file)?, build, json)?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Compare {
            file,
            skill,
            variant,
            variants,
            stat,
            all_stats,
            step,
            name,
            filler,
            filler_unpoisoned,
            wait,
            pack,
            layout,
            no_triggers,
            serpent_targets,
            kills,
            tough,
            enemy,
            fight,
            opener,
            no_rotation,
            saved,
            json,
        }) => {
            let config = load_config(&config_path)?.config;
            compare::run(compare::Request {
                config,
                cache_dir: paths.cache_dir.clone(),
                file,
                skill,
                variants: variant,
                variants_file: variants,
                stats: stat,
                all_stats,
                steps: step,
                name,
                overrides: rotation::Overrides {
                    filler,
                    filler_unpoisoned,
                    wait,
                    pack,
                    layout,
                    no_triggers,
                    serpent_targets,
                    kills,
                    tough,
                    enemy,
                    fight,
                    opener,
                },
                no_rotation,
                saved,
                json,
            })
        }
        Some(Command::PobUpdate { now, back }) => {
            let config = load_config(&config_path)?.config;
            let contact = config.contact().unwrap_or("").to_owned();
            pob_copy::run(&contact, &paths.cache_dir, now, back)?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::PobCalc { pob_dir }) => {
            pob_calc::host(&pob_dir)?;
            Ok(ExitCode::SUCCESS)
        }
        #[cfg(windows)]
        Some(Command::LoginWindow {
            site,
            profile,
            out_of_the_way,
        }) => {
            gui::login::run(&site, &profile, out_of_the_way)?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Log {
            file,
            last,
            follow,
            json,
            chat,
        }) => {
            let game_dir = load_config(&config_path)?.config.game_dir;
            // Area names and acts; without them the log shows area ids.
            let game = game_data::load(&game_dir, &paths.cache_dir)
                .inspect_err(|e| tracing::warn!(error = format!("{e:#}"), "no game data"))
                .ok()
                .map(|l| l.data);
            game_log::run(game_log::Args {
                file,
                game_dir,
                game,
                last,
                follow,
                json,
                chat,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Campaign {
            file,
            character,
            json,
            ask,
        }) => {
            let config = load_config(&config_path)?.config;
            if ask {
                ask_passives(
                    &config,
                    &paths.cache_dir,
                    file.as_deref(),
                    character.as_deref(),
                )?;
            }
            campaign::run(&config.game_dir, &paths.cache_dir, file, character, json)?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Deaths {
            file,
            character,
            picture,
        }) => {
            if let Some(picture) = picture {
                deaths::read_picture(&picture)?;
                return Ok(ExitCode::SUCCESS);
            }
            let config = load_config(&config_path)?.config;
            deaths::run(
                &config.game_dir,
                &paths.cache_dir,
                file,
                character.as_deref(),
            )?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::BossTimes { character, picture }) => {
            match picture {
                Some(picture) => boss_times::read_picture(&picture)?,
                None => boss_times::run(&paths.cache_dir, character.as_deref())?,
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Maps { file, character }) => {
            let config = load_config(&config_path)?.config;
            maps::run(
                &config.game_dir,
                &paths.cache_dir,
                file,
                character.as_deref(),
            )?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Road { file, character }) => {
            let config = load_config(&config_path)?.config;
            road::run(
                &config.game_dir,
                &paths.cache_dir,
                file,
                character.as_deref(),
            )?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::LootFilter { out, scan_bases }) => {
            let config = load_config(&config_path)?.config;
            if scan_bases {
                loot_filter::scan_bases(&config, &config_path, &paths.cache_dir)?;
            }
            loot_filter::run(&config, &config_path, &paths.cache_dir, out)?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Icons) => {
            let config = load_config(&config_path)?.config;
            let pricer =
                pricer_net::pricer::Pricer::new(&config, &paths.cache_dir, &check::endpoints())
                    .context("can't read the trade site's currency list")?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            let list = runtime.block_on(pricer.currency_list())?;
            let outcome = icons::update(&config.game_dir, &list, &paths.cache_dir)?;
            println!("game files: {}", outcome.game_dir.display());
            if outcome.written == 0 && outcome.failed.is_empty() {
                println!("all {} icons are up to date", list.entries.len());
            } else {
                println!("{} icons written", outcome.written);
            }
            println!("in {}", icons::dir(&paths.cache_dir).display());
            if !outcome.failed.is_empty() {
                eprintln!("no icon for: {}", outcome.failed.join(", "));
            }
            let ui = game_ui::update(&config.game_dir, &paths.cache_dir)?;
            println!(
                "fonts and tooltip art: {} written, in {}",
                ui.written,
                game_ui::dir(&paths.cache_dir).display()
            );
            if !ui.failed.is_empty() {
                eprintln!("not in the game's files: {}", ui.failed.join(", "));
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::GameFiles {
            words,
            extract,
            out,
        }) => {
            let config = load_config(&config_path)?.config;
            let game_dir = icons::install(&config.game_dir)?;
            if let (Some(path), Some(out)) = (extract, out) {
                let files = pricer_bundle::GameFiles::open_for(&game_dir, &[&path])?;
                let mut bytes = files.read(&path)?;
                if path.to_lowercase().ends_with(".dds") {
                    let image = pricer_bundle::dds::decode(&bytes)?;
                    println!("{}x{} image", image.width, image.height);
                    bytes = pricer_bundle::dds::to_png(&image)?;
                }
                std::fs::write(&out, bytes)
                    .with_context(|| format!("writing {}", out.display()))?;
                println!("wrote {}", out.display());
                return Ok(ExitCode::SUCCESS);
            }
            let words: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
            let mut found: Vec<String> = pricer_bundle::GameFiles::all_paths(&game_dir)?
                .into_iter()
                .filter(|p| {
                    let lower = p.to_lowercase();
                    words.iter().all(|w| lower.contains(w.as_str()))
                })
                .collect();
            found.sort_unstable();
            for path in &found {
                println!("{path}");
            }
            eprintln!("{} paths", found.len());
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Config) => {
            let loaded = load_config(&config_path)?;
            println!("# config: {}", config_path.display());
            println!("# cache:  {}", paths.cache_dir.display());
            println!("# logs:   {}", paths.log_dir.display());
            print!("{}", loaded.config.to_toml());
            Ok(ExitCode::SUCCESS)
        }
        None => no_command(&paths, wait_for, updated_from),
    }
}

/// `--slot-budget`'s `SLOT=AMOUNT` (`"Ring 1=20"`): split at the last `=`,
/// since PoB's slot names have none, and the amount must be a positive
/// number (0 would read as "any price" to the search, which is not what
/// a budget of nothing says).
fn slot_budget(s: &str) -> Result<(String, f64), String> {
    let (slot, amount) = s
        .rsplit_once('=')
        .ok_or_else(|| format!("expected SLOT=AMOUNT, got {s:?}"))?;
    let slot = slot.trim();
    if slot.is_empty() {
        return Err(format!("no slot named in {s:?}"));
    }
    let amount: f64 = amount
        .trim()
        .parse()
        .map_err(|_| format!("{:?} isn't an amount", amount.trim()))?;
    if !(amount.is_finite() && amount > 0.0) {
        return Err(format!("a slot's budget must be above 0, got {amount}"));
    }
    Ok((slot.to_owned(), amount))
}

/// `--slot-kind SLOT=KIND,KIND`: a weapon slot locked to kinds of item
/// (PoB's base types, checked against the list it knows, so a typo is
/// told at once rather than leaving the slot empty).
fn slot_kind(s: &str) -> Result<(String, Vec<String>), String> {
    use pricer_core::optimize::{ANY_KIND, WEAPON_KINDS};
    let (slot, kinds) = s
        .split_once('=')
        .ok_or_else(|| format!("expected SLOT=KINDS, got {s:?}"))?;
    let slot = slot.trim();
    if !matches!(slot, "Weapon 1" | "Weapon 2") {
        return Err(format!(
            "only \"Weapon 1\" and \"Weapon 2\" take kinds, got {slot:?}"
        ));
    }
    let mut out = Vec::new();
    for k in kinds.split(',').map(str::trim).filter(|k| !k.is_empty()) {
        if k.eq_ignore_ascii_case(ANY_KIND) {
            return Ok((slot.to_owned(), vec![ANY_KIND.to_owned()]));
        }
        let known = WEAPON_KINDS
            .iter()
            .find(|w| w.eq_ignore_ascii_case(k))
            .ok_or_else(|| {
                format!(
                    "{k:?} isn't a kind PoB knows; kinds: any, {}",
                    WEAPON_KINDS.join(", ")
                )
            })?;
        out.push((*known).to_owned());
    }
    if out.is_empty() {
        return Err(format!("no kinds named in {s:?}"));
    }
    Ok((slot.to_owned(), out))
}

/// Loads the config, telling the user what they need to know about it.
fn load_config(path: &std::path::Path) -> Result<config_file::Loaded> {
    let loaded = config_file::load_or_create(path)?;
    pob_calc::set_patches_off(&loaded.config.pob_patches_off);
    if loaded.created {
        eprintln!("wrote the default config to {}", path.display());
    }
    for key in &loaded.unknown_keys {
        eprintln!(
            "warning: {}: unknown setting {key:?} ignored",
            path.display()
        );
    }
    if loaded.config.contact().is_none() {
        eprintln!(
            "note: set contact_email in {} before searching the trade site",
            path.display()
        );
    }
    Ok(loaded)
}

/// What `preview` was asked to show (only the Windows overlay reads it).
#[cfg_attr(not(windows), allow(dead_code))]
struct PreviewArgs {
    file: Option<PathBuf>,
    out: PathBuf,
    hover: Option<usize>,
    at: (i32, i32),
    screen: screen::Screen,
    bulk: bool,
    search: bool,
    hover_filler: bool,
    live: bool,
    /// A "Market at a glance" tab (an index into `market::TABS`).
    market: Option<usize>,
}

#[cfg(windows)]
fn preview(
    paths: &paths::Paths,
    config_path: &std::path::Path,
    args: PreviewArgs,
) -> Result<ExitCode> {
    let config = load_config(config_path)?.config;
    game_data::load_and_apply(&config.game_dir, &paths.cache_dir);
    let text = match &args.file {
        None => String::new(),
        Some(file) if file.as_os_str() == "-" => {
            std::io::read_to_string(std::io::stdin()).context("reading standard input")?
        }
        Some(file) => {
            std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?
        }
    };
    let job = gui::Preview {
        text,
        out: args.out,
        hover_row: args.hover,
        at: args.at,
        screen: args.screen,
        bulk: args.bulk,
        search: args.search,
        hover_filler: args.hover_filler,
        live: args.live,
        market: args.market,
    };
    gui::preview(config, paths.clone(), job)?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(windows)]
fn harness(
    paths: &paths::Paths,
    config_path: &std::path::Path,
    script: &std::path::Path,
    out_dir: &std::path::Path,
    at: (i32, i32),
    screen: screen::Screen,
) -> Result<ExitCode> {
    let config = load_config(config_path)?.config;
    game_data::load_and_apply(&config.game_dir, &paths.cache_dir);
    let (harness, outcome) = gui::Harness::new(script, out_dir, at, screen)?;
    gui::harness(config, paths.clone(), harness, outcome)?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(not(windows))]
fn harness(
    _paths: &paths::Paths,
    _config_path: &std::path::Path,
    _script: &std::path::Path,
    _out_dir: &std::path::Path,
    _at: (i32, i32),
    _screen: screen::Screen,
) -> Result<ExitCode> {
    anyhow::bail!("harness needs the Windows overlay")
}

#[cfg(not(windows))]
fn preview(
    _paths: &paths::Paths,
    _config_path: &std::path::Path,
    _args: PreviewArgs,
) -> Result<ExitCode> {
    anyhow::bail!("preview needs the Windows overlay")
}

#[cfg(windows)]
fn no_command(
    paths: &paths::Paths,
    wait_for: Option<u32>,
    updated_from: Option<String>,
) -> Result<ExitCode> {
    // Restarted after an update: the old process lets go of the hotkey and
    // the tray as it ends.
    if let Some(pid) = wait_for {
        gui::wait_for_exit(pid, std::time::Duration::from_secs(20));
    }
    if let Ok(exe) = std::env::current_exe()
        && self_update::clean_up(&exe)
    {
        tracing::info!(version = pricer_net::VERSION, from = ?updated_from, "updated");
        self_update::JUST_UPDATED.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(from) = updated_from {
            let _ = self_update::FROM_VERSION.set(from);
        }
    }
    let loaded = load_config(&paths.config_file)?;
    gui::run(loaded.config, paths.clone())?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(not(windows))]
fn no_command(
    _paths: &paths::Paths,
    _wait_for: Option<u32>,
    _updated_from: Option<String>,
) -> Result<ExitCode> {
    eprintln!("The overlay runs on Windows only; here, use a subcommand.\n");
    <Cli as clap::CommandFactory>::command().print_help()?;
    Ok(ExitCode::from(2))
}

/// Reads and parses an item text file (`-` reads standard input).
fn parse_file(path: &std::path::Path) -> Result<pricer_core::ParsedItem> {
    let text = if path.as_os_str() == "-" {
        std::io::read_to_string(std::io::stdin()).context("reading standard input")?
    } else {
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?
    };
    pricer_core::parse(&text).with_context(|| format!("parsing {}", path.display()))
}

/// `campaign --ask`: GGG's answer for the character (named, else the one
/// the log last saw playing), its passives kept for the tracker.
#[cfg(windows)]
fn ask_passives(
    config: &pricer_core::config::Config,
    cache_dir: &std::path::Path,
    file: Option<&std::path::Path>,
    character: Option<&str>,
) -> Result<()> {
    let contact = config
        .contact()
        .context("set contact_email first: every request names the app")?;
    let name = match character {
        Some(c) => c.to_owned(),
        None => campaign::playing(&config.game_dir, cache_dir, file)?
            .context("the log names no character yet: give --character")?,
    };
    let answer = pob_import::fetch_character(contact, cache_dir, &name)?;
    campaign::save_character(cache_dir, &answer)?;
    let passives = campaign::passives_of(&answer).map_or(0, |(_, h)| h.len());
    eprintln!("{name}: {passives} passives from GGG");
    Ok(())
}

#[cfg(not(windows))]
fn ask_passives(
    _config: &pricer_core::config::Config,
    _cache_dir: &std::path::Path,
    _file: Option<&std::path::Path>,
    _character: Option<&str>,
) -> Result<()> {
    anyhow::bail!("--ask needs Windows (the PoB import's sign-in)")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `--slot-kind`: kinds by PoB's names whatever the case, `any`, and
    /// only the weapon slots.
    #[test]
    fn a_slot_kind_reads_as_slot_and_kinds() {
        assert_eq!(
            slot_kind("Weapon 1=dagger"),
            Ok(("Weapon 1".to_owned(), vec!["Dagger".to_owned()]))
        );
        assert_eq!(
            slot_kind("Weapon 2 = Shield, Focus"),
            Ok((
                "Weapon 2".to_owned(),
                vec!["Shield".to_owned(), "Focus".to_owned()]
            ))
        );
        assert_eq!(
            slot_kind("Weapon 2=Any"),
            Ok(("Weapon 2".to_owned(), vec!["any".to_owned()]))
        );
        assert!(slot_kind("Weapon 2=Shiled").is_err());
        assert!(slot_kind("Helmet=Shield").is_err());
        assert!(slot_kind("Weapon 1=").is_err());
    }

    /// `--slot-budget "Ring 1=20"`: PoB's slot name (with its space) and a
    /// positive amount; 0 isn't a budget (the search reads it as any price).
    #[test]
    fn a_slot_budget_reads_as_slot_and_amount() {
        assert_eq!(slot_budget("Ring 1=20"), Ok(("Ring 1".to_owned(), 20.0)));
        assert_eq!(
            slot_budget(" Body Armour = 2.5 "),
            Ok(("Body Armour".to_owned(), 2.5))
        );
        assert!(slot_budget("Gloves").is_err());
        assert!(slot_budget("=5").is_err());
        assert!(slot_budget("Gloves=0").is_err());
        assert!(slot_budget("Gloves=lots").is_err());
    }

    /// The command line is read within the main thread's stack on Windows
    /// (1 MB), in a debug build too. Before, clap's code for the commands
    /// needed more than that unoptimised, and a debug exe died of a stack
    /// overflow before doing anything, `--help` included. Seventh audit,
    /// finding 5.
    #[test]
    fn the_command_line_is_read_within_a_windows_main_threads_stack() {
        const WINDOWS_MAIN_STACK: usize = 1024 * 1024;
        let read = std::thread::Builder::new()
            .stack_size(WINDOWS_MAIN_STACK)
            .spawn(|| {
                use clap::CommandFactory;
                Cli::command().debug_assert();
                Cli::try_parse_from(["poe2-pricer", "parse", "--file", "item.txt"]).is_ok()
            })
            .unwrap()
            .join()
            .unwrap();
        assert!(read);
    }
}
