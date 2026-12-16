//! Craft of Exile's PoE2 data for the crafting simulator: which mods each
//! base rolls, and their (community-estimated) weights.
//!
//! Gentle by design: the site's page names the current data file, so a
//! refresh is two requests (the page, then the file only when the page
//! names a new one), at most once a day ([`MAX_AGE`]). What was read is
//! kept on disk (`coe/data.json`, the parts the simulator uses), and an
//! old copy is used when the site can't be reached. A failure isn't
//! retried for [`FAILED_WAIT`].

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pricer_core::craft::coe::{self, CoeData};
use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::cache::{DiskCache, is_fresh};
use crate::error::NetError;
use crate::http::{self, network, read_body};

const SERVICE: &str = "Craft of Exile";

/// How long the data is used before the site is asked again.
pub const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// After a failure, how long before the site is asked again.
pub const FAILED_WAIT: Duration = Duration::from_secs(60 * 60);
/// A download of a few MB may take longer than a search.
const TIMEOUT: Duration = Duration::from_secs(60);
const FILE: &str = "data.json";

/// What `coe/data.json` holds.
#[derive(Serialize, Deserialize)]
struct Kept {
    /// The data file's path, as the page named it (`json/poe2/…?v=…`).
    path: String,
    checked_unix: u64,
    /// When a refresh last failed (unix seconds), if it did since.
    #[serde(default)]
    failed_unix: Option<u64>,
    data: CoeData,
}

/// The data and when the site was last asked.
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched {
    pub data: CoeData,
    pub checked_at: SystemTime,
    /// The refresh failed and this is the copy kept from before.
    pub stale: bool,
}

pub struct CoeClient {
    http: reqwest::Client,
    base: Url,
    disk: DiskCache,
}

fn unix(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn from_unix(s: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(s)
}

impl CoeClient {
    /// A client for `base_url` (normally [`coe::SITE`]) keeping the data in
    /// `disk` (the cache's `coe` folder).
    pub fn new(contact_email: &str, base_url: &str, disk: DiskCache) -> Result<Self, NetError> {
        let base = Url::parse(base_url).map_err(|e| NetError::Unexpected {
            service: SERVICE,
            message: format!("bad base URL: {e}"),
        })?;
        Ok(Self {
            http: http::client_with_timeout(contact_email, TIMEOUT)?,
            base,
            disk,
        })
    }

    /// The kept copy, unless it is from before mod tags, essences or mod
    /// kinds were kept (then the data is fetched again).
    fn kept(&self) -> Option<Kept> {
        let kept: Kept = serde_json::from_str(&self.disk.read_file(FILE)?).ok()?;
        let d = &kept.data;
        (!d.mod_tags.is_empty() && !d.essences.is_empty() && !d.mod_kinds.is_empty())
            .then_some(kept)
    }

    fn keep(&self, kept: &Kept) {
        let json = serde_json::to_vec(kept).expect("the data always serializes");
        if let Err(e) = self.disk.write_file(FILE, &json) {
            tracing::warn!(error = %e, "could not keep Craft of Exile's data");
        }
    }

    /// The kept data, without asking the site.
    pub fn cached(&self) -> Option<Fetched> {
        self.kept().map(|k| Fetched {
            stale: k.failed_unix.is_some(),
            checked_at: from_unix(k.checked_unix),
            data: k.data,
        })
    }

    /// The data: the kept copy while it is under a day old (or a refresh
    /// failed within the hour), else asked of the site.
    pub async fn data(&self) -> Result<Fetched, NetError> {
        let kept = self.kept();
        if let Some(k) = &kept {
            let checked = from_unix(k.checked_unix);
            let failed_lately = k
                .failed_unix
                .is_some_and(|f| is_fresh(from_unix(f), FAILED_WAIT));
            if is_fresh(checked, MAX_AGE) || failed_lately {
                return Ok(self.cached().expect("just read"));
            }
        }
        match self.refresh(kept.as_ref()).await {
            Ok(fresh) => {
                self.keep(&fresh);
                Ok(Fetched {
                    data: fresh.data,
                    checked_at: from_unix(fresh.checked_unix),
                    stale: false,
                })
            }
            Err(e) => match kept {
                Some(mut k) => {
                    tracing::warn!(error = %e, "Craft of Exile's data couldn't be refreshed; using the kept copy");
                    k.failed_unix = Some(unix(SystemTime::now()));
                    self.keep(&k);
                    Ok(self.cached().expect("just kept"))
                }
                None => Err(e),
            },
        }
    }

    async fn get(&self, path: &str) -> Result<String, NetError> {
        let url = self.base.join(path).map_err(|e| NetError::Unexpected {
            service: SERVICE,
            message: format!("bad URL: {e}"),
        })?;
        let response = self.http.get(url).send().await.map_err(network(SERVICE))?;
        let (status, body) = read_body(SERVICE, response).await?;
        if !status.is_success() {
            return Err(NetError::Status {
                service: SERVICE,
                status: status.as_u16(),
            });
        }
        Ok(body)
    }

    /// Asks the page which data file is current, and fetches it if it isn't
    /// the one kept.
    async fn refresh(&self, kept: Option<&Kept>) -> Result<Kept, NetError> {
        let page = self.get("?game=poe2").await?;
        let (path, patch) = coe::data_path(&page).ok_or_else(|| NetError::Unexpected {
            service: SERVICE,
            message: "its page names no PoE2 data file".into(),
        })?;
        let now = unix(SystemTime::now());
        if let Some(k) = kept.filter(|k| k.path == path) {
            return Ok(Kept {
                path,
                checked_unix: now,
                failed_unix: None,
                data: k.data.clone(),
            });
        }
        let text = self.get(&path).await?;
        let data = coe::parse(&text, &patch).map_err(|message| NetError::Unexpected {
            service: SERVICE,
            message,
        })?;
        Ok(Kept {
            path,
            checked_unix: now,
            failed_unix: None,
            data,
        })
    }
}
