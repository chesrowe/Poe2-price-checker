//! The poe.ninja client: leagues, exchange and unique overviews.
//!
//! Every answer is kept on disk with its ETag (and in memory, for when the
//! disk can't take it). An entry younger than
//! [`MAX_AGE`] is used without asking; an older one is asked for with
//! `If-None-Match`. No more than [`HOURLY_BUDGET`] requests go out an hour,
//! counted by every program on the cache folder: past that, or when
//! poe.ninja fails, an old answer is used if there is one. Lookups of one
//! answer at once send one request.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pricer_core::currency_flips::Details;
use pricer_core::ninja::{ExchangeOverview, ItemOverview, NinjaLeague};
use reqwest::{StatusCode, Url};
use serde::de::DeserializeOwned;
use tokio::time::Instant;

use crate::cache::{DiskCache, DiskEntry};
use crate::error::NetError;
use crate::http::{self, network};
use crate::rate_limit::{Limiter, Rule, Snapshot};

const SERVICE: &str = "poe.ninja";

pub const BASE_URL: &str = "https://poe.ninja";

/// How long an answer is used before poe.ninja is asked again.
pub const MAX_AGE: Duration = Duration::from_secs(60 * 60);
/// The most requests sent to poe.ninja in an hour.
pub const HOURLY_BUDGET: u32 = 30;
/// After a failed answer, how long before the same one is asked for again.
pub const FAILED_WAIT: Duration = Duration::from_secs(10 * 60);
/// The hourly budget's use, kept for the next run (in the cache folder).
const BUDGET_FILE: &str = "budget.json";
/// When each answer last failed (unix seconds), kept for the next run.
const FAILURES_FILE: &str = "failures.json";

/// An answer and how old it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Aged<T> {
    pub value: T,
    pub fetched_at: SystemTime,
}

impl<T> Aged<T> {
    pub fn age(&self) -> Duration {
        crate::cache::age(self.fetched_at)
    }
}

pub struct NinjaClient {
    http: reqwest::Client,
    base: Url,
    disk: DiskCache,
    budget: Mutex<Limiter>,
    sent: AtomicU64,
    /// Every answer this client got or read, by key: what the disk holds,
    /// and what it couldn't take.
    memory: Mutex<HashMap<String, DiskEntry>>,
    /// One lookup of a key at a time: a second waits for the first's
    /// answer rather than ask poe.ninja again.
    lookups: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl NinjaClient {
    /// A client for `base_url` (normally [`BASE_URL`]) keeping its answers in
    /// `disk`. Refused without a contact email, as poe.ninja asks clients to
    /// identify themselves.
    pub fn new(contact_email: &str, base_url: &str, disk: DiskCache) -> Result<Self, NetError> {
        let base = Url::parse(base_url).map_err(|e| NetError::Unexpected {
            service: SERVICE,
            message: format!("bad base URL: {e}"),
        })?;
        let hour = Rule {
            max_hits: HOURLY_BUDGET,
            period: Duration::from_secs(60 * 60),
            penalty: Duration::ZERO,
        };
        // What the runs before this one used of the hour (a `check` is a run
        // of its own): the budget is the program's, not one run's.
        let budget = disk
            .read_file(BUDGET_FILE)
            .and_then(|text| serde_json::from_str::<Snapshot>(&text).ok())
            .map(|saved| Limiter::restore(&saved, Instant::now(), SystemTime::now()).into_exact())
            .filter(|l| l.rules() == [hour])
            .unwrap_or_else(|| Limiter::exact(vec![hour]));
        Ok(Self {
            http: http::client(contact_email)?,
            base,
            disk,
            budget: Mutex::new(budget),
            sent: AtomicU64::new(0),
            memory: Mutex::default(),
            lookups: Mutex::default(),
        })
    }

    /// Takes in the budget's use as kept on disk: another program on this
    /// cache folder (a `check` or `preview` beside the overlay) spends the
    /// same hour (rule 6).
    fn merge_budget(&self) {
        let Some(saved) = self
            .disk
            .read_file(BUDGET_FILE)
            .and_then(|text| serde_json::from_str::<Snapshot>(&text).ok())
        else {
            return;
        };
        self.budget
            .lock()
            .unwrap()
            .merge(&saved, Instant::now(), SystemTime::now());
    }

    /// Keeps the budget's use for the next run, with the other programs'
    /// kept meanwhile (written outside the lock).
    fn keep_budget(&self) -> std::io::Result<()> {
        self.merge_budget();
        let snapshot = self
            .budget
            .lock()
            .unwrap()
            .snapshot_kept(Instant::now(), SystemTime::now());
        let json = serde_json::to_vec(&snapshot).expect("a snapshot always serializes");
        let kept = self.disk.write_file(BUDGET_FILE, &json);
        if let Err(e) = &kept {
            tracing::warn!(error = %e, "could not keep poe.ninja's budget");
        }
        kept
    }

    /// The answer kept under `key`: this run's, else the disk's.
    fn kept(&self, key: &str) -> Option<DiskEntry> {
        if let Some(entry) = self.memory.lock().unwrap().get(key) {
            return Some(entry.clone());
        }
        let entry = self.disk.get(key)?;
        self.memory
            .lock()
            .unwrap()
            .insert(key.to_owned(), entry.clone());
        Some(entry)
    }

    /// How long until `key` may be asked for again, if it failed lately.
    fn failed_wait(&self, key: &str) -> Option<Duration> {
        let failed_at = *self.failures().get(key)?;
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .saturating_sub(Duration::from_secs(failed_at));
        FAILED_WAIT.checked_sub(since).filter(|d| !d.is_zero())
    }

    fn failures(&self) -> BTreeMap<String, u64> {
        self.disk
            .read_file(FAILURES_FILE)
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Notes that `key` failed now (`failed`), or that it answered.
    fn note_failure(&self, key: &str, failed: bool) {
        let mut failures = self.failures();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        // Old notes go; a key that answered goes.
        failures.retain(|_, at| now.saturating_sub(*at) < FAILED_WAIT.as_secs());
        if failed {
            failures.insert(key.to_owned(), now);
        } else if failures.remove(key).is_none() {
            return;
        }
        let json = serde_json::to_vec(&failures).expect("a map always serializes");
        if let Err(e) = self.disk.write_file(FAILURES_FILE, &json) {
            tracing::warn!(error = %e, "could not keep poe.ninja's failures");
        }
    }

    /// How many requests this client has sent.
    pub fn requests_sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }

    pub async fn leagues(&self) -> Result<Aged<Vec<NinjaLeague>>, NetError> {
        self.get("leagues", &["leagues"], &[]).await
    }

    /// The league whose name is `trade_league`, if poe.ninja tracks it.
    pub async fn league_for(&self, trade_league: &str) -> Result<Option<NinjaLeague>, NetError> {
        let leagues = self.leagues().await?;
        Ok(leagues
            .value
            .into_iter()
            .find(|l| l.name == trade_league || l.id == trade_league))
    }

    /// One exchange category (`Currency`, `Runes`, ...) of a league.
    pub async fn exchange(
        &self,
        league: &str,
        kind: &str,
    ) -> Result<Aged<ExchangeOverview>, NetError> {
        let key = format!("exchange-{league}-{kind}");
        self.get(
            &key,
            &["exchange", "current", "overview"],
            &[("league", league), ("type", kind)],
        )
        .await
    }

    /// One unique category (`UniqueWeapons`, ...) of a league.
    pub async fn uniques(&self, league: &str, kind: &str) -> Result<Aged<ItemOverview>, NetError> {
        let key = format!("uniques-{league}-{kind}");
        self.get(
            &key,
            &["stash", "current", "item", "overview"],
            &[("league", league), ("type", kind)],
        )
        .await
    }

    /// One exchange item's page: its price in each currency's market.
    pub async fn exchange_item(
        &self,
        league: &str,
        kind: &str,
        details_id: &str,
    ) -> Result<Aged<Details>, NetError> {
        let key = format!("exchange-item-{league}-{kind}-{details_id}");
        self.get(
            &key,
            &["exchange", "current", "details"],
            &[("league", league), ("type", kind), ("id", details_id)],
        )
        .await
    }

    async fn get<T: Answer>(
        &self,
        key: &str,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<Aged<T>, NetError> {
        // A lookup of this key already under way answers this one too: wait
        // for it, then read what it kept.
        let lookup = Arc::clone(
            self.lookups
                .lock()
                .unwrap()
                .entry(key.to_owned())
                .or_default(),
        );
        let _turn = lookup.lock().await;
        // Only a kept answer that reads counts: one that doesn't (an older
        // version's) is asked for afresh, without its ETag.
        let cached = self
            .kept(key)
            .and_then(|entry| Some((read::<T>(&entry).ok()?, entry)));
        let cached = match cached {
            Some((value, entry)) if entry.is_fresh(MAX_AGE) => return Ok(value),
            other => other,
        };
        // Failed a moment ago: not asked again yet (it would fail again, and
        // use up the hour's budget the other answers need).
        let refreshed = match self.failed_wait(key) {
            Some(retry_in) => Err(NetError::FailedRecently {
                service: SERVICE,
                retry_in,
            }),
            None => {
                let refreshed = self
                    .refresh::<T>(key, path, query, cached.as_ref().map(|(_, e)| e))
                    .await;
                // Not for a request poe.ninja never got (the budget refused
                // it, or no connection opened): with the network back, "Try
                // again" asks at once.
                let asked = !matches!(
                    &refreshed,
                    Err(NetError::RateLimited { .. }
                        | NetError::Unreachable { .. }
                        | NetError::CacheUnwritable { .. })
                );
                if asked {
                    self.note_failure(key, refreshed.is_err());
                }
                refreshed
            }
        };
        match (refreshed, cached) {
            (Ok(fresh), _) => Ok(fresh),
            // An old answer beats none.
            (Err(e @ NetError::CacheUnwritable { .. }), _) | (Err(e), None) => Err(e),
            (Err(e), Some((old, _))) => {
                tracing::info!(key, error = %e, "using an old poe.ninja answer");
                Ok(old)
            }
        }
    }

    /// Asks poe.ninja for `key` (with `cached`'s ETag, a kept answer that
    /// reads) and keeps the answer if it reads as `T`: one that doesn't is
    /// a failure, never kept in place of a good one.
    async fn refresh<T: Answer>(
        &self,
        key: &str,
        path: &[&str],
        query: &[(&str, &str)],
        cached: Option<&DiskEntry>,
    ) -> Result<Aged<T>, NetError> {
        // What another program spent of the hour counts first.
        self.merge_budget();
        let reserved_at = {
            let mut budget = self.budget.lock().unwrap();
            let now = Instant::now();
            let wait = budget
                .reserve(now, Duration::ZERO)
                .map_err(|l| crate::trade::limited(l, SERVICE))?;
            now + wait
        };
        // The next run must know this request went (rule 6): without the
        // budget on disk, each run would start the hour afresh.
        if let Err(e) = self.keep_budget() {
            self.budget.lock().unwrap().cancel(reserved_at);
            return Err(NetError::CacheUnwritable {
                service: SERVICE,
                message: format!("{}: {e}", self.disk.dir().display()),
            });
        }

        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("an http URL")
            .pop_if_empty()
            .extend(["poe2", "api", "economy"])
            .extend(path);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let mut request = self
            .http
            .get(url)
            .header(reqwest::header::ACCEPT, "application/json");
        if let Some(etag) = cached.and_then(|c| c.etag.as_deref()) {
            request = request.header(reqwest::header::IF_NONE_MATCH, etag);
        }
        self.sent.fetch_add(1, Ordering::Relaxed);
        // The request, its answer and keeping it run as a task of their
        // own: a check stopped by the next hotkey press drops this future,
        // and with it (before the 2026-12-18 audit) a request already sent
        // and counted against the hour, its answer never kept, so it was
        // asked for again (rule 6). The task finishes and keeps the answer
        // on disk whether or not anyone still waits for it.
        let disk = self.disk.clone();
        let owned_key = key.to_owned();
        let cached_entry = cached.cloned();
        let task = tokio::spawn(async move {
            fetch_and_keep::<T>(request, &owned_key, cached_entry.as_ref(), &disk).await
        });
        let fetched = match task.await {
            Ok(fetched) => fetched,
            Err(e) => {
                return Err(NetError::Unexpected {
                    service: SERVICE,
                    message: format!("the request's task failed: {e}"),
                });
            }
        };
        let entry = match fetched {
            Ok(entry) => entry,
            // No connection opened (the network is down): nothing reached
            // poe.ninja, so it doesn't count against the hour.
            Err(Fetch::Unreachable(message)) => {
                self.budget.lock().unwrap().cancel(reserved_at);
                let _ = self.keep_budget();
                return Err(NetError::Unreachable {
                    service: SERVICE,
                    message,
                });
            }
            Err(Fetch::Failed(e)) => return Err(e),
        };
        // Kept on disk by the task; this run's memory too.
        self.memory
            .lock()
            .unwrap()
            .insert(key.to_owned(), entry.clone());
        read(&entry)
    }
}

/// Why a request to poe.ninja got no answer to keep.
enum Fetch {
    /// No connection opened: nothing reached poe.ninja.
    Unreachable(String),
    Failed(NetError),
}

/// Sends `request` and keeps its answer on `disk` under `key`, if it reads
/// as `T` (a 304 keeps `cached` again, as fetched now). Run as a task of
/// its own by [`NinjaClient::refresh`], so it finishes even if the check
/// that asked was stopped.
async fn fetch_and_keep<T: Answer>(
    request: reqwest::RequestBuilder,
    key: &str,
    cached: Option<&DiskEntry>,
    disk: &DiskCache,
) -> Result<DiskEntry, Fetch> {
    let response = match request.send().await {
        Ok(response) => response,
        Err(e) if e.is_connect() => {
            return Err(Fetch::Unreachable(e.without_url().to_string()));
        }
        Err(e) => return Err(Fetch::Failed(network(SERVICE)(e))),
    };
    let keep = |entry: &DiskEntry| {
        if let Err(e) = disk.put(key, entry) {
            tracing::warn!(key, error = %e, "could not cache a poe.ninja answer");
        }
    };
    if response.status() == StatusCode::NOT_MODIFIED
        && let Some(cached) = cached
    {
        let fresh = DiskEntry {
            fetched_at: SystemTime::now(),
            ..cached.clone()
        };
        read::<T>(&fresh).map_err(Fetch::Failed)?;
        keep(&fresh);
        return Ok(fresh);
    }
    let etag = response
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let (status, body) = http::read_body(SERVICE, response)
        .await
        .map_err(Fetch::Failed)?;
    if !status.is_success() {
        return Err(Fetch::Failed(NetError::Status {
            service: SERVICE,
            status: status.as_u16(),
        }));
    }
    let entry = DiskEntry {
        body,
        etag,
        fetched_at: SystemTime::now(),
    };
    // Keep only what reads as the answer asked for, so a broken one (or
    // JSON of another shape) never replaces a good one.
    read::<T>(&entry).map_err(Fetch::Failed)?;
    keep(&entry);
    Ok(entry)
}

/// What poe.ninja answers: its types read leniently (every field has a
/// default), so a body must also look like the answer, or a maintenance
/// note (`{"message": ...}`) would read as an empty overview.
trait Answer: DeserializeOwned {
    fn looks_right(json: &serde_json::Value) -> bool;
}

impl Answer for Vec<NinjaLeague> {
    fn looks_right(json: &serde_json::Value) -> bool {
        json.is_array()
    }
}

/// An overview has its lines, if none (a league with no market yet).
fn has_lines(json: &serde_json::Value) -> bool {
    json.get("lines").is_some_and(serde_json::Value::is_array)
}

impl Answer for ExchangeOverview {
    fn looks_right(json: &serde_json::Value) -> bool {
        has_lines(json)
    }
}

impl Answer for ItemOverview {
    fn looks_right(json: &serde_json::Value) -> bool {
        has_lines(json)
    }
}

impl Answer for Details {
    fn looks_right(json: &serde_json::Value) -> bool {
        json.get("pairs").is_some_and(serde_json::Value::is_array)
    }
}

fn read<T: Answer>(entry: &DiskEntry) -> Result<Aged<T>, NetError> {
    let unexpected = |message: String| NetError::Unexpected {
        service: SERVICE,
        message,
    };
    let json: serde_json::Value =
        serde_json::from_str(&entry.body).map_err(|e| unexpected(e.to_string()))?;
    if !T::looks_right(&json) {
        let start: String = entry.body.chars().take(80).collect();
        return Err(unexpected(format!("not the answer asked for: {start}")));
    }
    let value = T::deserialize(json).map_err(|e| unexpected(e.to_string()))?;
    Ok(Aged {
        value,
        fetched_at: entry.fetched_at,
    })
}
