//! `poe2-pricer`: the price-check overlay on Windows, and a CLI that runs the
//! same pipeline from a saved item text on any OS.

mod config_file;
#[cfg(windows)]
mod overlay;
mod paths;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "poe2-pricer",
    version,
    about = "Price-check Path of Exile 2 items"
)]
struct Cli {
    /// Use this config file instead of the standard one.
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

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
    /// Price an item: the whole pipeline, network included.
    Check {
        /// A file holding the item text the game copied.
        #[arg(long)]
        file: PathBuf,
        /// Trade league to search (default: the config's, else the current challenge league).
        #[arg(long)]
        league: Option<String>,
    },
    /// Show the config file's path and settings, writing the defaults on first run.
    Config,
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
    if let Some(path) = cli.config {
        paths.config_file = path;
    }
    let config_path = paths.config_file.clone();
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
            describe_plan(&built);
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Check { file: _, league: _ }) => not_yet("check", "M4"),
        Some(Command::Config) => {
            let loaded = load_config(&config_path)?;
            println!("# config: {}", config_path.display());
            println!("# cache:  {}", paths.cache_dir.display());
            println!("# logs:   {}", paths.log_dir.display());
            print!("{}", loaded.config.to_toml());
            Ok(ExitCode::SUCCESS)
        }
        None => no_command(&config_path),
    }
}

/// Loads the config, telling the user what they need to know about it.
fn load_config(path: &std::path::Path) -> Result<config_file::Loaded> {
    let loaded = config_file::load_or_create(path)?;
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

#[cfg(windows)]
fn no_command(config_path: &std::path::Path) -> Result<ExitCode> {
    let loaded = load_config(config_path)?;
    overlay::run(loaded.config)?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(not(windows))]
fn no_command(_config_path: &std::path::Path) -> Result<ExitCode> {
    eprintln!("The overlay runs on Windows only; here, use a subcommand.\n");
    <Cli as clap::CommandFactory>::command().print_help()?;
    Ok(ExitCode::from(2))
}

/// Tells, on standard error, which stats the search uses and which lines no
/// stat matched.
fn describe_plan(plan: &pricer_core::query::QueryPlan) {
    for s in &plan.stats {
        let state = match (s.enabled, s.searchable()) {
            (true, _) => "on ",
            (false, true) => "off",
            (false, false) => "n/a",
        };
        let bound = match (s.min, s.max, s.option) {
            (_, _, Some(option)) => format!("option {option}"),
            (Some(min), None, _) => format!(">= {min}"),
            (None, Some(max), _) => format!("<= {max}"),
            (Some(min), Some(max), _) => format!("{min}..{max}"),
            (None, None, _) => String::new(),
        };
        eprintln!("[{state}] {:<60} {bound}", s.text.replace('\n', " / "));
    }
    for line in &plan.unmatched {
        eprintln!("[ ? ] {line}  (no matching stat)");
    }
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

fn not_yet(command: &str, milestone: &str) -> Result<ExitCode> {
    bail!("`{command}` is not built yet (milestone {milestone})")
}
