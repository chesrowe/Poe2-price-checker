//! The loot filter's exceptional-base prices: MrW Overlay's published scan
//! first, our own slow scan as the backup (Ches's choice, 2026-12-19: "We
//! could do both"). See `pricer_core::loot_filter::exceptional` for what an
//! exceptional base is and where the search and the arithmetic come from.
//!
//! Our scan runs only while MrW's prices are missing or older than
//! [`SHARED_FRESH`]: then, at most once a week ([`SWEEP_EVERY`]), it prices
//! each base NeverSink ranks as exceptional, one search and one fetch a
//! minute ([`PAUSE`] after each). That pace is the one the backtest settled
//! on after GGG's unpublished limits blocked faster collectors (two 600 s
//! penalties at 20-25 fetches in a few minutes, 2026-12-19), and it leaves
//! nearly all of the quota to price checks. A sweep of ~150 searches takes
//! two to three hours in the background; it is kept after each base, so a
//! stopped one carries on where it was. Like every trade request, it goes
//! through the limiter (rule 4): a refusal pauses the sweep until the
//! server's wait is over, never a retry in a loop.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use pricer_core::Config;
use pricer_core::loot_filter::exceptional::{self as ex, Price, Target};
use pricer_net::NetError;
use serde::{Deserialize, Serialize};

/// MrW's prices count as current while their newest scan is this young
/// (their servers publish every 6 hours; a few days' gap means they
/// stopped, or don't cover the league yet).
pub const SHARED_FRESH: Duration = Duration::from_secs(3 * 24 * 3600);
/// How often our own sweep runs while it is needed.
pub const SWEEP_EVERY: Duration = Duration::from_secs(7 * 24 * 3600);
/// The pause after each request of our sweep: one search and one fetch a
/// minute.
pub const PAUSE: Duration = Duration::from_secs(30);
/// Listings fetched per base: one fetch's worth, the cheapest.
const LISTINGS: usize = 10;
/// Network failures in a row that end a sweep (it carries on next time).
const MAX_FAILURES: u32 = 3;

/// Where MrW's files and our scan are kept.
pub fn dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join("loot_filter").join("exceptional")
}

fn own_file(cache_dir: &Path) -> PathBuf {
    dir(cache_dir).join("own_scan.json")
}

fn shared_dir(cache_dir: &Path) -> PathBuf {
    dir(cache_dir).join("mrw")
}

/// Which prices the filter used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// MrW's published scan.
    Shared,
    /// Our own slow scan.
    Own,
    /// None yet: exceptional bases are shown, never hidden.
    None,
}

/// Our own scan, kept between runs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OwnScan {
    pub league: String,
    /// By key (`Price::key`).
    pub prices: BTreeMap<String, Price>,
    /// When the sweep under way (or the last one) started, Unix seconds.
    pub sweep_started: Option<u64>,
    /// When the last sweep finished.
    pub sweep_done: Option<u64>,
}

impl OwnScan {
    pub fn load(cache_dir: &Path) -> Self {
        std::fs::read(own_file(cache_dir))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save(&self, cache_dir: &Path) -> Result<()> {
        let path = own_file(cache_dir);
        std::fs::create_dir_all(dir(cache_dir))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// Its prices for `league` (none if it was taken in another).
    pub fn prices_for(&self, league: &str) -> Vec<Price> {
        if self.league.eq_ignore_ascii_case(league) {
            self.prices.values().cloned().collect()
        } else {
            Vec::new()
        }
    }

    /// Whether a sweep is half done (started after the last one finished).
    pub fn in_progress(&self) -> bool {
        match (self.sweep_started, self.sweep_done) {
            (Some(s), Some(d)) => s > d,
            (Some(_), None) => true,
            _ => false,
        }
    }
}

/// The prices the filter uses: MrW's while current; else ours for the
/// league; else MrW's however old (stale prices still mark the valuable;
/// they just don't hide, `exceptional::Price::may_hide`); else none.
pub fn choose(
    shared: Vec<Price>,
    own: &OwnScan,
    league: &str,
    now: SystemTime,
) -> (Vec<Price>, Source) {
    if shared_is_fresh(&shared, now) {
        return (shared, Source::Shared);
    }
    let mine = own.prices_for(league);
    if !mine.is_empty() {
        return (mine, Source::Own);
    }
    if !shared.is_empty() {
        return (shared, Source::Shared);
    }
    (Vec::new(), Source::None)
}

fn shared_is_fresh(shared: &[Price], now: SystemTime) -> bool {
    ex::newest(shared)
        .and_then(|at| now.duration_since(at).ok())
        .is_some_and(|age| age <= SHARED_FRESH)
}

/// Whether our own sweep should run: MrW's prices aren't current, and our
/// last sweep is a week old, of another league, or was left half done.
pub fn sweep_due(shared: &[Price], own: &OwnScan, league: &str, now: SystemTime) -> bool {
    if shared_is_fresh(shared, now) {
        return false;
    }
    if !own.league.eq_ignore_ascii_case(league) || own.in_progress() {
        return true;
    }
    let now_s = secs(now);
    own.sweep_done
        .is_none_or(|done| now_s.saturating_sub(done) >= SWEEP_EVERY.as_secs())
}

fn secs(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// MrW's published prices for `league`: listed at most hourly, kept on
/// disk (`pricer_net::exceptional`). `api_base`: GitHub's API, or the
/// stand-in `POE2_PRICER_GITHUB_URL` names.
pub async fn shared_prices(
    contact: &str,
    cache_dir: &Path,
    league: &str,
) -> (Vec<Price>, Option<String>) {
    let api = std::env::var("POE2_PRICER_GITHUB_URL")
        .ok()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| pricer_net::exceptional::API_BASE.to_owned());
    let got = pricer_net::exceptional::ensure(contact, &api, &shared_dir(cache_dir)).await;
    (
        ex::merge(&got.files, league),
        got.stale.map(|e| e.to_string()),
    )
}

/// How a sweep went.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    /// The last error, when one stopped or paused it.
    pub error: Option<String>,
    pub finished: bool,
}

/// One sweep of our own scan (blocking: its own runtime), resumed where
/// the last stopped. `neversink` is NeverSink's filter text (the bases to
/// price). `stop` ends it between requests; `progress` is told after each
/// base.
pub fn sweep(
    config: &Config,
    cache_dir: &Path,
    neversink: &str,
    stop: &AtomicBool,
    mut progress: impl FnMut(&Progress),
) -> Result<Progress> {
    let items = pricer_core::items::index();
    let targets = ex::candidates(neversink, |b| items.category_of_base(b).map(str::to_owned));
    let pricer = pricer_net::Pricer::new(config, cache_dir, &crate::check::endpoints())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the network runtime")?;
    runtime.block_on(async {
        let prices = pricer
            .loot_filter_prices()
            .await
            .context("getting poe.ninja's rates")?;
        let league = prices.league.clone();
        let rates = prices.rates;
        let ex_each = rates
            .to_primary(1.0, "exalted")
            .filter(|v| *v > 0.0)
            .context("no exalted rate on poe.ninja")?;
        let to_ex =
            |amount: f64, currency: &str| rates.to_primary(amount, currency).map(|v| v / ex_each);

        let mut own = OwnScan::load(cache_dir);
        if !own.league.eq_ignore_ascii_case(&league) {
            own = OwnScan {
                league: league.clone(),
                ..OwnScan::default()
            };
        }
        if !own.in_progress() {
            own.sweep_started = Some(secs(SystemTime::now()));
        }
        let started = own.sweep_started.unwrap_or(0);
        let fresh = |own: &OwnScan, t: &Target| {
            own.prices
                .get(&t.key())
                .and_then(Price::scanned)
                .is_some_and(|at| secs(at) >= started)
        };
        let mut p = Progress {
            total: targets.len(),
            done: targets.iter().filter(|t| fresh(&own, t)).count(),
            ..Progress::default()
        };
        progress(&p);
        let trade = pricer.trade_client();
        let mut failures = 0;
        for target in &targets {
            if stop.load(Ordering::Relaxed) {
                own.save(cache_dir)?;
                return Ok(p);
            }
            if fresh(&own, target) {
                continue;
            }
            match price_one(trade, &league, target, &to_ex, stop).await {
                Ok(price) => {
                    failures = 0;
                    own.prices.insert(target.key(), price);
                    p.done += 1;
                    p.error = None;
                }
                Err(e) => {
                    tracing::info!(error = %e, base = %target.base, "exceptional scan");
                    p.error = Some(e.to_string());
                    // The server's own wait, sat out before the next base
                    // (rule 4: nothing is sent meanwhile).
                    if let NetError::RateLimited { retry_in }
                    | NetError::Penalized { retry_in, .. } = e
                    {
                        pause(retry_in, stop).await;
                    } else {
                        failures += 1;
                        if failures >= MAX_FAILURES {
                            own.save(cache_dir)?;
                            progress(&p);
                            return Ok(p);
                        }
                    }
                }
            }
            own.save(cache_dir)?;
            progress(&p);
        }
        own.sweep_done = Some(secs(SystemTime::now()));
        own.save(cache_dir)?;
        p.finished = true;
        progress(&p);
        Ok(p)
    })
}

/// One base: its search, then a fetch of the cheapest listings, each
/// followed by [`PAUSE`].
async fn price_one(
    trade: &pricer_net::trade::HttpTradeClient,
    league: &str,
    target: &Target,
    to_ex: &impl Fn(f64, &str) -> Option<f64>,
    stop: &AtomicBool,
) -> Result<Price, NetError> {
    let found = trade
        .search_value(league, &ex::search_request(target), None)
        .await;
    pause(PAUSE, stop).await;
    let found = found?;
    let mut price = Price {
        base: target.base.clone(),
        class: String::new(),
        kind: target.kind,
        min: target.min,
        min_ilvl: 0,
        max_ilvl: 0,
        value_ex: 0.0,
        listings: found.total.try_into().unwrap_or(u32::MAX),
        samples: 0,
        scanned_at: pricer_core::loot_filter::rfc3339(SystemTime::now()),
    };
    if found.result.is_empty() {
        return Ok(price);
    }
    let ids = &found.result[..found.result.len().min(LISTINGS)];
    let listings = trade.fetch_signed_in(&found.id, ids, None).await;
    pause(PAUSE, stop).await;
    let (value, samples) = ex::price_listings(target, &listings?, to_ex);
    price.value_ex = value;
    price.samples = samples;
    Ok(price)
}

/// Waits, waking every second to see whether the sweep was stopped.
async fn pause(wait: Duration, stop: &AtomicBool) {
    let mut left = wait;
    while !left.is_zero() && !stop.load(Ordering::Relaxed) {
        let step = left.min(Duration::from_secs(1));
        tokio::time::sleep(step).await;
        left -= step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pricer_core::loot_filter::exceptional::Kind;

    fn price(base: &str, at: &str) -> Price {
        Price {
            base: base.into(),
            class: String::new(),
            kind: Kind::Quality,
            min: 21,
            min_ilvl: 0,
            max_ilvl: 0,
            value_ex: 5.0,
            listings: 12,
            samples: 5,
            scanned_at: at.into(),
        }
    }

    fn at(text: &str) -> SystemTime {
        pricer_core::price::parse_time(text).unwrap()
    }

    #[test]
    fn rfc3339_reads_back() {
        let t = at("2026-12-19T10:11:12Z");
        assert_eq!(pricer_core::loot_filter::rfc3339(t), "2026-12-19T10:11:12Z");
    }

    #[test]
    fn mrws_current_prices_win_and_ours_stand_in_when_theirs_go_stale() {
        let now = at("2026-12-19T12:00:00Z");
        let shared = vec![price("Vile Robe", "2026-12-19T06:00:00Z")];
        let mut own = OwnScan {
            league: "L".into(),
            ..OwnScan::default()
        };
        own.prices
            .insert("x".into(), price("Sekhema Sandals", "2026-12-15T00:00:00Z"));
        let (got, src) = choose(shared.clone(), &own, "L", now);
        assert_eq!((got[0].base.as_str(), src), ("Vile Robe", Source::Shared));
        assert!(!sweep_due(&shared, &own, "L", now));

        let later = at("2026-12-24T12:00:00Z");
        let (got, src) = choose(shared.clone(), &own, "L", later);
        assert_eq!(
            (got[0].base.as_str(), src),
            ("Sekhema Sandals", Source::Own)
        );
        // Never swept: due.
        assert!(sweep_due(&shared, &own, "L", later));
        own.sweep_started = Some(secs(at("2026-12-20T00:00:00Z")));
        own.sweep_done = Some(secs(at("2026-12-20T03:00:00Z")));
        assert!(!sweep_due(&shared, &own, "L", later), "swept 4 days ago");
        assert!(sweep_due(&shared, &own, "L", at("2026-12-28T00:00:00Z")));
        // Another league's scan is no use.
        let (got, src) = choose(Vec::new(), &own, "Other", later);
        assert!(got.is_empty() && src == Source::None);
        // A stale MrW scan beats nothing.
        let (_, src) = choose(shared, &OwnScan::default(), "L", later);
        assert_eq!(src, Source::Shared);
    }

    #[test]
    fn a_half_done_sweep_is_due_at_once() {
        let own = OwnScan {
            league: "L".into(),
            sweep_started: Some(100),
            sweep_done: Some(50),
            ..OwnScan::default()
        };
        assert!(own.in_progress());
        assert!(sweep_due(
            &[],
            &own,
            "L",
            UNIX_EPOCH + Duration::from_secs(200)
        ));
    }
}
