//! Caches: a short-lived one in memory for trade results, and one on disk,
//! with ETags, for poe.ninja and the trade site's data lists.

use std::collections::HashMap;
use std::fs;
use std::hash::Hash;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::time::Instant;

/// Values kept for a fixed time after they were stored.
#[derive(Debug)]
pub struct TtlCache<K, V> {
    ttl: Duration,
    entries: HashMap<K, (Instant, V)>,
}

impl<K: Eq + Hash, V: Clone> TtlCache<K, V> {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            entries: HashMap::new(),
        }
    }

    pub fn get(&self, key: &K) -> Option<V> {
        let (stored, value) = self.entries.get(key)?;
        (stored.elapsed() < self.ttl).then(|| value.clone())
    }

    pub fn insert(&mut self, key: K, value: V) {
        let ttl = self.ttl;
        self.entries.retain(|_, (stored, _)| stored.elapsed() < ttl);
        self.entries.insert(key, (Instant::now(), value));
    }
}

/// A response body kept on disk, with when it was fetched and its ETag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskEntry {
    pub body: String,
    pub etag: Option<String>,
    pub fetched_at: SystemTime,
}

impl DiskEntry {
    pub fn age(&self) -> Duration {
        age(self.fetched_at)
    }

    /// Whether it is younger than `max_age` ([`is_fresh`]).
    pub fn is_fresh(&self, max_age: Duration) -> bool {
        is_fresh(self.fetched_at, max_age)
    }
}

/// How far ahead of the clock a kept time may be and still count as now:
/// the clock may have been set back a little since it was kept.
pub const FUTURE_TOLERANCE: Duration = Duration::from_secs(60);

/// How long ago `fetched_at` was (zero if it is ahead of the clock).
pub fn age(fetched_at: SystemTime) -> Duration {
    SystemTime::now()
        .duration_since(fetched_at)
        .unwrap_or_default()
}

/// Whether an answer fetched at `fetched_at` is younger than `max_age`. One
/// kept further ahead of the clock than [`FUTURE_TOLERANCE`] (the clock was
/// set back since: a dual boot, a correction) is not: it would otherwise
/// count as new until the clock caught up, hours maybe.
pub fn is_fresh(fetched_at: SystemTime, max_age: Duration) -> bool {
    match SystemTime::now().duration_since(fetched_at) {
        Ok(age) => age < max_age,
        Err(ahead) => ahead.duration() <= FUTURE_TOLERANCE,
    }
}

#[derive(Serialize, Deserialize)]
struct Meta {
    etag: Option<String>,
    fetched_at_unix: u64,
}

/// Response bodies in a folder: `<key>.json` and `<key>.meta.json`.
#[derive(Debug, Clone)]
pub struct DiskCache {
    dir: PathBuf,
}

impl DiskCache {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The entry stored under `key`, if both its files read.
    pub fn get(&self, key: &str) -> Option<DiskEntry> {
        let (body_path, meta_path) = self.paths(key);
        let body = fs::read_to_string(body_path).ok()?;
        let meta: Meta = serde_json::from_str(&fs::read_to_string(meta_path).ok()?).ok()?;
        // A garbled time (too far out for the clock) reads as no entry.
        let fetched_at = UNIX_EPOCH.checked_add(Duration::from_secs(meta.fetched_at_unix))?;
        Some(DiskEntry {
            body,
            etag: meta.etag,
            fetched_at,
        })
    }

    /// Stores an entry, each file written whole or not at all.
    pub fn put(&self, key: &str, entry: &DiskEntry) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let (body_path, meta_path) = self.paths(key);
        let meta = Meta {
            etag: entry.etag.clone(),
            fetched_at_unix: entry
                .fetched_at
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        };
        write_atomically(&body_path, entry.body.as_bytes())?;
        write_atomically(&meta_path, serde_json::to_string(&meta)?.as_bytes())
    }

    /// A file of the program's own kept beside the entries (not an answer).
    pub fn read_file(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.dir.join(name)).ok()
    }

    /// Writes one of the program's own files, whole or not at all.
    pub fn write_file(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        write_atomically(&self.dir.join(name), bytes)
    }
    /// Marks an entry fetched now, keeping its body (a 304 Not Modified).
    pub fn touch(&self, key: &str, entry: &DiskEntry) -> io::Result<DiskEntry> {
        let fresh = DiskEntry {
            fetched_at: SystemTime::now(),
            ..entry.clone()
        };
        self.put(key, &fresh)?;
        Ok(fresh)
    }

    /// File names from the key: readable, made safe, and made unique by a hash.
    fn paths(&self, key: &str) -> (PathBuf, PathBuf) {
        let readable: String = key
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .take(80)
            .collect();
        let stem = format!("{readable}-{:016x}", fnv1a(key.as_bytes()));
        (
            self.dir.join(format!("{stem}.json")),
            self.dir.join(format!("{stem}.meta.json")),
        )
    }
}

/// A hash that stays the same across Rust releases, so cache files keep their names.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // A temp name of its own (this process, this write): two requests
    // saving one file at once never share it.
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}-{n}.tmp", std::process::id()));
    let tmp = std::path::PathBuf::from(tmp);
    let mut file = fs::File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn ttl_entries_expire() {
        let mut cache = TtlCache::new(Duration::from_secs(300));
        cache.insert("a", 1);
        tokio::time::advance(Duration::from_secs(299)).await;
        assert_eq!(cache.get(&"a"), Some(1));
        tokio::time::advance(Duration::from_secs(1)).await;
        assert_eq!(cache.get(&"a"), None);
    }

    #[test]
    fn disk_entries_round_trip_and_touch_keeps_the_body() {
        let dir = tempfile::tempdir().unwrap();
        let cache = DiskCache::new(dir.path().join("ninja"));
        assert_eq!(cache.get("k"), None);
        let old = DiskEntry {
            body: "{}".into(),
            etag: Some("W/abc".into()),
            fetched_at: UNIX_EPOCH + Duration::from_secs(1000),
        };
        cache.put("exchange/Early Access/Currency", &old).unwrap();
        let read = cache.get("exchange/Early Access/Currency").unwrap();
        assert_eq!(read, old);
        assert!(read.age() > Duration::from_secs(3600));
        let touched = cache
            .touch("exchange/Early Access/Currency", &read)
            .unwrap();
        assert_eq!(touched.body, "{}");
        assert!(
            cache.get("exchange/Early Access/Currency").unwrap().age() < Duration::from_secs(5)
        );
        assert!(
            cache.get("exchange/Early Access/Fragments").is_none(),
            "other keys are other files"
        );
    }

    /// A garbled meta file (a huge time) reads as no entry: no panic.
    /// Sixth audit, finding 7.
    #[test]
    fn a_garbled_meta_file_does_not_panic() {
        let dir = tempfile::tempdir().unwrap();
        let cache = DiskCache::new(dir.path());
        let entry = DiskEntry {
            body: "{}".into(),
            etag: None,
            fetched_at: SystemTime::now(),
        };
        cache.put("k", &entry).unwrap();
        let (_, meta) = cache.paths("k");
        fs::write(
            &meta,
            r#"{"etag":null,"fetched_at_unix":18446744073709551615}"#,
        )
        .unwrap();
        assert_eq!(cache.get("k"), None);
    }
}
