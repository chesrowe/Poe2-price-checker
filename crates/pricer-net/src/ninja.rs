//! The poe.ninja client: leagues, exchange and unique overviews.
//!
//! Every answer is kept on disk with its ETag. An entry younger than
//! [`MAX_AGE`] is used without asking; an older one is asked for with
//! `If-None-Match`. No more than [`HOURLY_BUDGET`] requests go out an hour:
//! past that, or when poe.ninja fails, an old answer is used if there is one.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use pricer_core::ninja::{ExchangeOverview, ItemOverview, NinjaLeague};
use reqwest::{StatusCode, Url};
use serde::de::DeserializeOwned;
use tokio::time::Instant;

use crate::cache::{DiskCache, DiskEntry};
use crate::error::NetError;
use crate::http::{self, network};
use crate::rate_limit::{Limiter, Rule};

const SERVICE: &str = "poe.ninja";

pub const BASE_URL: &str = "https://poe.ninja";

/// How long an answer is used before poe.ninja is asked again.
pub const MAX_AGE: Duration = Duration::from_secs(60 * 60);
/// The most requests sent to poe.ninja in an hour.
pub const HOURLY_BUDGET: u32 = 30;

/// An answer and how old it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Aged<T> {
    pub value: T,
    pub fetched_at: SystemTime,
}

impl<T> Aged<T> {
    pub fn age(&self) -> Duration {
        SystemTime::now()
            .duration_since(self.fetched_at)
            .unwrap_or_default()
    }
}

pub struct NinjaClient {
    http: reqwest::Client,
    base: Url,
    disk: DiskCache,
    budget: Mutex<Limiter>,
    sent: AtomicU64,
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
        Ok(Self {
            http: http::client(contact_email)?,
            base,
            disk,
            budget: Mutex::new(Limiter::new(vec![hour])),
            sent: AtomicU64::new(0),
        })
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

    async fn get<T: DeserializeOwned>(
        &self,
        key: &str,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<Aged<T>, NetError> {
        let cached = self.disk.get(key);
        if let Some(entry) = &cached
            && entry.age() < MAX_AGE
            && let Ok(value) = read(entry)
        {
            return Ok(value);
        }
        match self.refresh(key, path, query, cached.as_ref()).await {
            Ok(entry) => read(&entry),
            Err(e) => match cached.as_ref().map(read) {
                // An old answer beats none.
                Some(Ok(old)) => {
                    tracing::info!(key, error = %e, "using an old poe.ninja answer");
                    Ok(old)
                }
                _ => Err(e),
            },
        }
    }

    async fn refresh(
        &self,
        key: &str,
        path: &[&str],
        query: &[(&str, &str)],
        cached: Option<&DiskEntry>,
    ) -> Result<DiskEntry, NetError> {
        self.budget
            .lock()
            .unwrap()
            .reserve(Instant::now(), Duration::ZERO)
            .map_err(|l| NetError::RateLimited {
                retry_in: l.retry_in,
            })?;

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
        let response = request.send().await.map_err(network(SERVICE))?;

        if response.status() == StatusCode::NOT_MODIFIED
            && let Some(cached) = cached
        {
            return self
                .disk
                .touch(key, cached)
                .map_err(|e| NetError::Unexpected {
                    service: SERVICE,
                    message: e.to_string(),
                });
        }
        let etag = response
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let (status, body) = http::read_body(SERVICE, response).await?;
        if !status.is_success() {
            return Err(NetError::Status {
                service: SERVICE,
                status: status.as_u16(),
            });
        }
        // Keep only what reads, so a broken answer never replaces a good one.
        serde_json::from_str::<serde_json::Value>(&body).map_err(|e| NetError::Unexpected {
            service: SERVICE,
            message: e.to_string(),
        })?;
        let entry = DiskEntry {
            body,
            etag,
            fetched_at: SystemTime::now(),
        };
        if let Err(e) = self.disk.put(key, &entry) {
            tracing::warn!(key, error = %e, "could not cache a poe.ninja answer");
        }
        Ok(entry)
    }
}

fn read<T: DeserializeOwned>(entry: &DiskEntry) -> Result<Aged<T>, NetError> {
    let value = serde_json::from_str(&entry.body).map_err(|e| NetError::Unexpected {
        service: SERVICE,
        message: e.to_string(),
    })?;
    Ok(Aged {
        value,
        fetched_at: entry.fetched_at,
    })
}
