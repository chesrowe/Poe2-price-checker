//! `poe2-pricer trade-search`: a quick trade search by hand, for agents.
//!
//! Ches asked (2026-12-19) for a way for agents to ask the trade site
//! freely ("what does a corrupted 3-socket <unique> go for?") without an
//! item text to copy. The command line is for agents only (Ches uses the
//! GUI), so it favours what an agent needs: named filters for the usual
//! asks, a raw query for the rest, `--dry-run` to see the request, and
//! `--json` to read the answer.
//!
//! It goes through [`Pricer`], so it shares the overlay's rate limiter
//! (kept on disk between runs), contact header and league lookup: an agent
//! looping on it can't get the user's IP penalised any faster than the
//! overlay's own checks would, and a wait over 10 s is refused, not queued
//! (rule 4).

use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use pricer_core::Config;
use pricer_core::free_search::{self, Ask, StatAsk};
use pricer_net::pricer::{FreeQuote, Pricer};

/// What `trade-search` was asked.
pub struct Request {
    pub config: Config,
    pub cache_dir: PathBuf,
    /// The named filters (stats and the unique's name are filled in here).
    pub ask: Ask,
    /// A unique's name as typed: looked up for its exact spelling and base.
    pub name: Option<String>,
    /// `--stat` as typed: ids or words, with bounds.
    pub stats: Vec<String>,
    pub listings: usize,
    pub league: Option<String>,
    pub dry_run: bool,
    pub json: bool,
}

/// Reads `--query`: a file, or standard input for `-`.
pub fn read_query(path: &Path) -> Result<serde_json::Value> {
    let text = if path == Path::new("-") {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text)?;
        text
    } else {
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?
    };
    serde_json::from_str(&text).context("the query isn't JSON")
}

pub fn run(req: Request) -> Result<()> {
    let Request {
        config,
        cache_dir,
        mut ask,
        name,
        stats,
        listings,
        league,
        dry_run,
        json,
    } = req;
    // Read before anything is sent: a typo in a bound fails here, free.
    let stats: Vec<StatAsk> = stats
        .iter()
        .map(|s| StatAsk::parse(s).map_err(anyhow::Error::msg))
        .collect::<Result<_>>()?;

    let mut pricer = Pricer::new(&config, &cache_dir, &crate::check::endpoints())
        .context("can't search the trade site")?;
    if let Some(league) = league {
        pricer = pricer.with_league(league);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    if name.is_some() || ask.base_type.is_some() {
        // The site matches a unique on its name and base together, and
        // answers a base it doesn't know with an error, so both are looked
        // up in its item list (kept on disk a day) for their exact spelling.
        // A base given by hand wins over a unique's: a unique on several
        // bases needs one.
        match runtime.block_on(pricer.trade_item_list()) {
            Ok(list) => {
                if let Some(base) = &ask.base_type {
                    ask.base_type = Some(list.base(base).map_err(anyhow::Error::msg)?);
                }
                if let Some(name) = name {
                    match list.unique(&name) {
                        Ok((exact, base)) => {
                            ask.name = Some(exact);
                            if ask.base_type.is_none() {
                                ask.base_type = Some(base);
                            }
                        }
                        // Several bases and one given: the name as typed, with it.
                        Err(_) if ask.base_type.is_some() => ask.name = Some(name),
                        Err(e) => bail!(e),
                    }
                }
            }
            // No list (no contact yet, offline, a stand-in without it):
            // the names go as typed and the site judges them.
            Err(e) => {
                eprintln!(
                    "(the trade site's item list isn't at hand: {e}; searching the names as typed)"
                );
                ask.name = name;
            }
        }
    }
    if !stats.is_empty() {
        // Words need the stat list; ids alone don't, so a failure to get it
        // only matters when a stat needs looking up.
        let list = runtime.block_on(pricer.trade_stats()).ok();
        for s in stats {
            let id =
                free_search::resolve_stat(&s.stat, list.as_ref()).map_err(anyhow::Error::msg)?;
            ask.stats.push((id, s.min, s.max));
        }
    }

    let request = free_search::request(&ask).map_err(anyhow::Error::msg)?;
    if dry_run {
        println!("{}", serde_json::to_string_pretty(&request)?);
        return Ok(());
    }
    let quote = runtime.block_on(pricer.free_search(request, listings))?;
    if json {
        println!("{}", serde_json::to_string_pretty(&quote)?);
    } else {
        print!("{}", describe(&quote));
    }
    let sent = pricer.requests_sent();
    eprintln!(
        "({sent} {} sent)",
        if sent == 1 { "request" } else { "requests" }
    );
    Ok(())
}

/// The answer as text: what was found, the estimate, then each seller's
/// cheapest listing with its mods (a corrupted unique's worth is often in
/// its implicit or its rolls, so they're shown).
fn describe(q: &FreeQuote) -> String {
    let mut out = String::new();
    let s = &q.summary;
    let query = &q.request["query"];
    let what = [query["name"].as_str(), query["type"].as_str()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
    let total = if s.inexact {
        format!("{}+", s.total)
    } else {
        s.total.to_string()
    };
    let _ = writeln!(
        out,
        "{}: {total} matching in {} ({} fetched)",
        if what.is_empty() { "Search" } else { &what },
        q.league,
        q.fetched
    );
    let _ = writeln!(out, "  {}", q.url);
    if let Some(e) = &s.estimate {
        let _ = writeln!(
            out,
            "  worth {}, sells fast at {} ({} confidence; {})",
            e.fair,
            e.fast,
            e.confidence.text(),
            e.basis()
        );
    }
    if let Some(lowest) = &s.lowest {
        let _ = writeln!(out, "  lowest {lowest}");
    }
    for l in &s.listings {
        let shown = match (&l.shown, l.converted_from()) {
            (Some(shown), Some(_)) => format!("{} (= {shown})", l.price),
            _ => l.price.to_string(),
        };
        let age = l.age.map(pricer_core::price::age_text).unwrap_or_default();
        let mut flags = Vec::new();
        if l.instant {
            flags.push("instant".to_owned());
        }
        if let Some(ilvl) = l.item_level {
            flags.push(format!("ilvl {ilvl}"));
        }
        if l.corrupted {
            flags.push("corrupted".to_owned());
        }
        if l.listed_times > 1 {
            flags.push(format!("x{}", l.listed_times));
        }
        let _ = writeln!(
            out,
            "  {shown:>24}  {} {} {age}  [{}]",
            l.account,
            crate::check::seller_text(l.seller),
            flags.join(", ")
        );
        for m in &l.details.mods {
            let _ = writeln!(
                out,
                "      {:<9} {}",
                format!("{:?}", m.kind).to_lowercase(),
                m.text
            );
        }
    }
    out
}
