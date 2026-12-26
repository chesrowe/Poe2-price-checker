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

use std::collections::{BTreeMap, BTreeSet};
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
    /// Our own slow scan (and MrW's last for what it hasn't priced).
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

    /// Whether `target` was priced at or after `since` (Unix seconds).
    fn has_since(&self, target: &Target, since: u64) -> bool {
        self.prices
            .get(&target.key())
            .and_then(Price::scanned)
            .is_some_and(|at| secs(at) >= since)
    }

    /// Starts a sweep at `now` (Unix seconds), or goes on with the one half
    /// done. Returns when it started: prices from before then are due.
    ///
    /// One begun [`SWEEP_EVERY`] ago or longer (the app was closed, or MrW's
    /// prices were current meanwhile) starts over: gone on with, its first
    /// half's old prices would count as this week's until the next sweep.
    fn begin(&mut self, now: u64) -> u64 {
        let left_too_long = self
            .sweep_started
            .is_some_and(|s| now.saturating_sub(s) >= SWEEP_EVERY.as_secs());
        if !self.in_progress() || left_too_long {
            self.sweep_started = Some(now);
        }
        self.sweep_started.unwrap_or(now)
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
/// league, with MrW's for the bases ours hasn't priced; else MrW's however
/// old (stale prices still mark the valuable; they just don't hide,
/// `exceptional::Price::may_hide`); else none.
///
/// Both together because our first sweep takes hours, and is in use from
/// its first base on: alone, that one price would take the place of MrW's
/// whole list, and every other valuable base lose its mark meanwhile.
pub fn choose(
    shared: Vec<Price>,
    own: &OwnScan,
    league: &str,
    now: SystemTime,
) -> (Vec<Price>, Source) {
    if shared_is_fresh(&shared, now) {
        return (shared, Source::Shared);
    }
    let mut prices = own.prices_for(league);
    if !prices.is_empty() {
        // By base and kind, not by key: MrW's keys split a base by item
        // level, ours doesn't.
        let priced: BTreeSet<(String, ex::Kind)> =
            prices.iter().map(|p| (p.base.clone(), p.kind)).collect();
        prices.extend(
            shared
                .into_iter()
                .filter(|p| !priced.contains(&(p.base.clone(), p.kind)))
                .map(|p| Price {
                    // The filter allows our weekly scan's prices to hide for
                    // longer than MrW's six-hourly ones. These are past
                    // MrW's limit, so with no listings to go by they mark
                    // the valuable and never hide.
                    listings: 0,
                    ..p
                }),
        );
        return (prices, Source::Own);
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
        let started = own.begin(secs(SystemTime::now()));
        let mut p = Progress {
            total: targets.len(),
            done: targets.iter().filter(|t| own.has_since(t, started)).count(),
            ..Progress::default()
        };
        progress(&p);
        let trade = pricer.trade_client();
        let ended = price_all(
            &targets,
            started,
            &mut own,
            &mut p,
            stop,
            async |target| price_one(trade, &league, target, &to_ex, stop).await,
            |own, p| {
                own.save(cache_dir)?;
                progress(p);
                Ok(())
            },
        )
        .await?;
        if !ended {
            return Ok(p);
        }
        own.sweep_done = Some(secs(SystemTime::now()));
        own.save(cache_dir)?;
        p.finished = true;
        progress(&p);
        Ok(p)
    })
}

/// Prices each target not priced since `started`, `kept` told after each.
/// `false`: it was stopped, or the network failed [`MAX_FAILURES`] times
/// in a row, and the sweep carries on another time.
///
/// Gone through twice: the site refuses the base it was asked about when a
/// limit is met, and that one was passed over once the wait was sat out.
/// The sweep then counted as done, so the base had no price for a week
/// ([`SWEEP_EVERY`]; found in the audit of 2026-12-24). Only once more,
/// at the same pace: a base refused both times waits for the next sweep,
/// rather than asking about it without end (rule 4).
async fn price_all(
    targets: &[Target],
    started: u64,
    own: &mut OwnScan,
    p: &mut Progress,
    stop: &AtomicBool,
    price: impl AsyncFn(&Target) -> Result<Price, NetError>,
    mut kept: impl FnMut(&OwnScan, &Progress) -> Result<()>,
) -> Result<bool> {
    let mut failures = 0;
    for target in targets.iter().chain(targets) {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        if own.has_since(target, started) {
            continue;
        }
        match price(target).await {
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
                if let NetError::RateLimited { retry_in } | NetError::Penalized { retry_in, .. } = e
                {
                    pause(retry_in, stop).await;
                } else {
                    failures += 1;
                    if failures >= MAX_FAILURES {
                        kept(own, p)?;
                        return Ok(false);
                    }
                }
            }
        }
        kept(own, p)?;
    }
    Ok(true)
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

    /// The first base of our own first sweep used to throw away MrW's whole
    /// list, stale by then but still marking the valuable, for a list of
    /// one (audit of 2026-12-26).
    #[test]
    fn a_sweep_just_begun_keeps_mrws_marks_for_the_bases_it_hasnt_priced() {
        let now = at("2026-12-24T12:00:00Z");
        let shared = vec![
            price("Vile Robe", "2026-12-19T06:00:00Z"),
            price("Sekhema Sandals", "2026-12-19T06:00:00Z"),
        ];
        let mut own = OwnScan {
            league: "L".into(),
            ..OwnScan::default()
        };
        let mut ours = price("Sekhema Sandals", "2026-12-24T11:59:00Z");
        ours.value_ex = 9.0;
        own.prices.insert(ours.key(), ours.clone());
        let (got, src) = choose(shared, &own, "L", now);
        assert_eq!(src, Source::Own);
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(got[0], ours, "our newer price replaces theirs");
        assert_eq!((got[1].base.as_str(), got[1].value_ex), ("Vile Robe", 5.0));
        // Hiding goes by our scan's longer limit now, which theirs mustn't
        // get: at five days old it only marks.
        let max_age = ex::MAX_AGE_TO_HIDE_OWN;
        assert!(got[0].may_hide(now, max_age));
        assert!(!got[1].may_hide(now, max_age));
    }

    /// Left half done while MrW's prices were current, and gone on with
    /// weeks later: its first half's prices counted as this sweep's, so
    /// they stayed another week (audit of 2026-12-26).
    #[test]
    fn a_sweep_left_for_weeks_starts_again() {
        let mut own = OwnScan {
            league: "L".into(),
            sweep_started: Some(1_000),
            ..OwnScan::default()
        };
        assert_eq!(own.begin(2_000), 1_000, "stopped a moment: goes on");
        let weeks_later = 1_000 + 3 * SWEEP_EVERY.as_secs();
        assert_eq!(own.begin(weeks_later), weeks_later);
        assert_eq!(own.sweep_started, Some(weeks_later));
        // One that finished is always followed by a new one.
        own.sweep_done = Some(weeks_later + 10);
        assert_eq!(own.begin(weeks_later + 20), weeks_later + 20);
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

    /// The base a limit was met on is asked about once more at the end of
    /// the sweep, and only once.
    #[tokio::test]
    async fn a_base_the_site_refused_is_priced_before_the_sweep_ends() {
        let target = |base: &str| Target {
            base: base.into(),
            kind: Kind::Quality,
            min: 21,
        };
        let targets = [target("Vile Robe"), target("Sekhema Sandals")];
        let sweep = async |refusals: usize| {
            let asked = std::cell::RefCell::new(Vec::new());
            let (mut own, mut p) = (OwnScan::default(), Progress::default());
            let ended = price_all(
                &targets,
                0,
                &mut own,
                &mut p,
                &AtomicBool::new(false),
                async |t| {
                    let mut asked = asked.borrow_mut();
                    asked.push(t.base.clone());
                    let times = asked.iter().filter(|b| **b == t.base).count();
                    if t.base == "Vile Robe" && times <= refusals {
                        let retry_in = Duration::ZERO;
                        return Err(NetError::RateLimited { retry_in });
                    }
                    Ok(price(&t.base, "2026-12-19T10:00:00Z"))
                },
                |_, _| Ok(()),
            )
            .await
            .unwrap();
            assert!(ended);
            (asked.into_inner(), own.prices.len())
        };
        let robe_again = ["Vile Robe", "Sekhema Sandals", "Vile Robe"].map(String::from);
        assert_eq!(sweep(0).await, (robe_again[..2].to_vec(), 2));
        assert_eq!(sweep(1).await, (robe_again.to_vec(), 2));
        assert_eq!(sweep(9).await, (robe_again.to_vec(), 1));
    }
}
