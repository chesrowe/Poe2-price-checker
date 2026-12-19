//! `poe2-pricer backtest`: how well the pricer prices real rares.
//!
//! `collect` takes a sample of rare listings from the trade site, once,
//! and keeps it in a folder (`sample.json`, `stats.json`); `run` replays a
//! check for every item of it against the rest, offline, and prints how
//! close the estimates came to the asks ([`pricer_core::backtest`] says how
//! and why it works so).
//!
//! The collector is gentle with GGG's limits (rules 4 and 5): every
//! request goes through the pricer's own client (its contact in the
//! User-Agent, its header-driven limiter, the limits' state shared with the
//! overlay through the cache), and it paces itself further, a search every
//! [`SEARCH_PAUSE`] and a fetch every [`FETCH_PAUSE`]. When its own limiter
//! says to wait, it waits before sending (nothing was sent, so this isn't a
//! retry); when the server itself blocks (a 429 or a penalty) or answers
//! with an error, it stops, keeping what it has. It saves after each
//! search's listings, and a run started again carries on where it stopped.

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use pricer_core::Config;
use pricer_core::backtest::{self, Entry, Mode, OBSERVED_FILE, Outcome, SAMPLE_FILE, Sample};
use pricer_core::trade::{
    Choice, Filters, Group, Num, PriceFilter, Query, Sort, StatGroup, StatGroupKind, TradeFilters,
    TradeRequest, TradeStatList, TypeFilters,
};
use pricer_net::{NetError, Pricer, TradeClient};

use crate::check::endpoints;

/// The categories sampled by default: every gear slot a rare sells in, and
/// the weapons the league plays most (bows, daggers, quarterstaves; see
/// project notes on the meta). Each costs a search per price bracket.
pub const CATEGORIES: &[&str] = &[
    "armour.chest",
    "armour.helmet",
    "armour.gloves",
    "armour.boots",
    "armour.focus",
    "accessory.ring",
    "accessory.amulet",
    "accessory.belt",
    "weapon.bow",
    "weapon.dagger",
    "weapon.warstaff",
];

/// Price brackets, in exalted orbs (the site's default price unit), each
/// half again the last: a search sorted by price returns its cheapest
/// listings, and most sit at a round floor price, so wide brackets gave a
/// sample priced at 1, 2, 8, 30 and 120 ex and nothing between (the first
/// run, 2026-12-19). Narrow brackets, ten listings each, spread the sample
/// evenly over every price level instead.
const BRACKETS: &[(Option<f64>, Option<f64>)] = &[
    (None, Some(1.5)),
    (Some(1.5), Some(2.0)),
    (Some(2.0), Some(3.0)),
    (Some(3.0), Some(4.0)),
    (Some(4.0), Some(6.0)),
    (Some(6.0), Some(8.0)),
    (Some(8.0), Some(12.0)),
    (Some(12.0), Some(16.0)),
    (Some(16.0), Some(24.0)),
    (Some(24.0), Some(32.0)),
    (Some(32.0), Some(48.0)),
    (Some(48.0), Some(64.0)),
    (Some(64.0), Some(96.0)),
    (Some(96.0), Some(128.0)),
    (Some(128.0), Some(200.0)),
    (Some(200.0), Some(300.0)),
    (Some(300.0), Some(500.0)),
    (Some(500.0), None),
];

/// Pauses after each request, on top of the limiter's. GGG publishes, for
/// fetches, 12 per 4 s, 16 per 12 s, 50 per 300 s and 1000 per 6 h; for
/// searches 5 per 10 s, 15 per 60 s, 30 per 300 s and 600 per 6 h
/// (2026-12-19). Yet two runs, fetching every 2 s and then every 6 s, were
/// each blocked for 10 minutes (a 429 without limit headers, a penalty
/// none of those rules has) after 20 to 25 fetches in a few minutes, with
/// every published rule at half or less. Something unpublished counts
/// fetches over a few minutes. So the collector now sends one search and
/// one fetch a minute, a quarter of what tripped it, and stops at the
/// first block. The user's overlay shares the same limits.
const SEARCH_PAUSE: Duration = Duration::from_secs(30);
const FETCH_PAUSE: Duration = Duration::from_secs(30);
/// The longest the collector waits for its limiter before giving up.
const LONGEST_WAIT: Duration = Duration::from_secs(600);

const STATS_FILE: &str = "stats.json";

/// Takes a sample into `out`: per category and price bracket, the cheapest
/// `per_bracket` rare listings (instant buyout and in person).
pub fn collect(
    config: &Config,
    cache_dir: &Path,
    out: &Path,
    categories: &[String],
    per_bracket: usize,
    league: Option<String>,
) -> Result<()> {
    std::fs::create_dir_all(out).with_context(|| format!("can't make {}", out.display()))?;
    let mut pricer = Pricer::new(config, cache_dir, &endpoints()).context("can't search")?;
    if let Some(league) = league {
        pricer = pricer.with_league(league);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let league = pricer.league().await?;
        let path = out.join(SAMPLE_FILE);
        let mut sample = match std::fs::read_to_string(&path) {
            Ok(text) => {
                let sample: Sample = serde_json::from_str(&text)
                    .with_context(|| format!("can't read {}", path.display()))?;
                if sample.league != league {
                    bail!(
                        "{} was taken in {}, not {league}: use another folder",
                        path.display(),
                        sample.league
                    );
                }
                eprintln!(
                    "carrying on: {} listings, {} searches done",
                    sample.entries.len(),
                    sample.done.len()
                );
                sample
            }
            Err(_) => Sample {
                league: league.clone(),
                ..Default::default()
            },
        };
        // The rates and the time are the latest searches': a resumed
        // sample is taken within the hour, and its ages count to its end.
        sample.rates = Some(
            pricer
                .current_rates()
                .await
                .context("no currency rates from poe.ninja")?,
        );
        let stats = pricer.trade_client().stat_list_json().await?;
        std::fs::write(out.join(STATS_FILE), stats)?;

        let trade = pricer.trade_client();
        let mut seen: HashSet<String> =
            sample.entries.iter().map(|e| e.result.id.clone()).collect();
        for category in categories {
            for &(min, max) in BRACKETS {
                let key = format!("{category} {min:?}-{max:?}");
                if sample.done.contains(&key) {
                    continue;
                }
                let request = request(category, min, max);
                let found = paced(|| trade.search(&league, &request)).await?;
                tokio::time::sleep(SEARCH_PAUSE).await;
                let ids = &found.result[..found.result.len().min(per_bracket)];
                let mut got = 0;
                for batch in ids.chunks(10) {
                    let results = paced(|| trade.fetch(&found.id, batch)).await?;
                    tokio::time::sleep(FETCH_PAUSE).await;
                    for result in results {
                        if seen.insert(result.id.clone()) {
                            got += 1;
                            sample.entries.push(Entry {
                                category: category.clone(),
                                result,
                            });
                        }
                    }
                }
                eprintln!("{key}: {got} listings ({} matched)", found.total);
                sample.done.push(key);
                sample.taken_at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
                save(&path, &sample)?;
            }
        }
        eprintln!(
            "{} listings in {} ({} requests sent)",
            sample.entries.len(),
            path.display(),
            trade.requests_sent()
        );
        Ok(())
    })
}

/// Rare items of `category` priced between `min` and `max` exalted,
/// instant buyout or in person, cheapest first.
fn request(category: &str, min: Option<f64>, max: Option<f64>) -> TradeRequest {
    TradeRequest {
        query: Query {
            status: Choice::new("available"),
            name: None,
            type_: None,
            stats: vec![StatGroup {
                kind: StatGroupKind::And,
                value: None,
                filters: Vec::new(),
            }],
            filters: Filters {
                type_filters: Some(Group {
                    filters: TypeFilters {
                        rarity: Some(Choice::new("rare")),
                        category: Some(Choice::new(category)),
                        ..Default::default()
                    },
                }),
                trade_filters: Some(Group {
                    filters: TradeFilters {
                        price: Some(PriceFilter {
                            option: None,
                            min: min.map(Num),
                            max: max.map(Num),
                        }),
                        ..Default::default()
                    },
                }),
                ..Default::default()
            },
        },
        sort: Sort::default(),
    }
}

/// Sends a request once the limiter allows it. Only the limiter's own
/// "wait" (nothing sent) is waited out; any answer from the server, a
/// block included, is returned as it is.
async fn paced<T, F, Fut>(mut send: F) -> Result<T, NetError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, NetError>>,
{
    let mut waited = Duration::ZERO;
    loop {
        match send().await {
            Err(NetError::RateLimited { retry_in }) if waited < LONGEST_WAIT => {
                let wait = retry_in + Duration::from_secs(1);
                eprintln!("pacing: waiting {}s for the trade limits", wait.as_secs());
                tokio::time::sleep(wait).await;
                waited += wait;
            }
            other => return other,
        }
    }
}

/// Writes the sample whole, through a temporary file, so a stop mid-write
/// never leaves half a sample.
fn save(path: &Path, sample: &Sample) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(sample)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Replays every item of the sample in `dir` with top mods and all mods,
/// and prints how each did beside the category-median baseline.
/// `outcomes` (optional) gets every replayed check as JSON lines.
pub fn run(config: &Config, dir: &Path, outcomes: Option<&Path>) -> Result<()> {
    let path = dir.join(SAMPLE_FILE);
    let mut sample: Sample = serde_json::from_str(
        &std::fs::read_to_string(&path)
            .with_context(|| format!("can't read {}", path.display()))?,
    )
    .with_context(|| format!("can't read {}", path.display()))?;
    // Listings the overlay kept from its own checks, when this is that
    // folder (or a collected sample they were copied beside).
    if let Ok(text) = std::fs::read_to_string(dir.join(OBSERVED_FILE)) {
        sample.add_lines(&text);
    }
    let stats = std::fs::read_to_string(dir.join(STATS_FILE))
        .ok()
        .and_then(|t| TradeStatList::from_json(&t).ok());
    if stats.is_none() {
        eprintln!("no {STATS_FILE}: a stat with local and global ids matches either");
    }
    let top = backtest::replay(&sample, stats.as_ref(), config, Mode::Top);
    let all = backtest::replay(&sample, stats.as_ref(), config, Mode::All);
    let base = backtest::baseline(&top);
    println!(
        "{} listings, {} in {}; errors in doublings (1.00 = off by 2x)\n",
        sample.entries.len(),
        sample.league,
        dir.display()
    );
    print!(
        "{}",
        backtest::report(&[
            ("category median", &base),
            (Mode::Top.name(), &top),
            (Mode::All.name(), &all),
        ])
    );
    println!(
        "\nWhat each mod does to asks (lift: median ask with it / without it; T1-2 vs: \
         its tier 1-2 items / lower tiers; median in {}):",
        sample
            .rates
            .as_ref()
            .map_or("the listed currency", |r| r.primary())
    );
    print!(
        "{}",
        backtest::evidence_report(
            &backtest::signals(&sample),
            &backtest::mod_evidence(&sample)
        )
    );
    if let Some(file) = outcomes {
        let mut text = String::new();
        for (mode, list) in [(Mode::Top, &top), (Mode::All, &all)] {
            for o in list.iter() {
                text.push_str(&serde_json::to_string(&Line { mode, outcome: o })?);
                text.push('\n');
            }
        }
        std::fs::write(file, text)?;
    }
    Ok(())
}

#[derive(serde::Serialize)]
struct Line<'a> {
    mode: Mode,
    #[serde(flatten)]
    outcome: &'a Outcome,
}
