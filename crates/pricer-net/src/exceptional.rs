//! MrW Overlay's published exceptional-base prices: the files its scan
//! servers attach to one GitHub release, downloaded and kept on disk
//! (`pricer_core::loot_filter::exceptional` reads and merges them). Ported
//! from MrW's `internal/shared/shared.go` (MIT).
//!
//! The release is listed at most hourly ([`CHECK_EVERY`]; the servers upload
//! every six hours), and only files whose `updated_at` changed are
//! downloaded again. A failure keeps what was downloaded before: stale
//! prices beat none. None of this touches the trade site, so it costs the
//! player's trade quota nothing (why Ches chose it first, 2026-12-19).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use pricer_core::loot_filter::exceptional::{self as ex, ShareFile};
use serde::Deserialize;

use crate::NetError;
use crate::http::network;

const SERVICE: &str = "MrW's published scan (GitHub)";

/// GitHub's API, where the release is listed.
pub const API_BASE: &str = "https://api.github.com";
/// MrW's data repository and the release its servers upload to.
pub const REPO: &str = "kadircelebi/poe2-filtre-data";
pub const TAG: &str = "data";

/// How often the release is listed.
pub const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);
const TIMEOUT: Duration = Duration::from_secs(60);
/// The largest file taken (MrW's limit).
const MAX_FILE: u64 = 32 << 20;
/// Marks the time of the last good listing of the release, in the folder.
const CHECKED: &str = "checked";

/// The kept files, read.
#[derive(Debug, Default)]
pub struct Shared {
    pub files: Vec<ShareFile>,
    /// When the release was last listed successfully.
    pub checked_at: Option<SystemTime>,
    /// Why the release wasn't listed or a file not downloaded, when the
    /// kept files are used.
    pub stale: Option<NetError>,
}

#[derive(Deserialize)]
struct Release {
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    browser_download_url: String,
}

/// The scan files MrW's servers publish: `exceptional-<shard>.json.gz`.
fn wanted(name: &str) -> bool {
    name.strip_prefix("exceptional-")
        .and_then(|rest| rest.strip_suffix(".json.gz"))
        .is_some_and(|shard| {
            (1..=32).contains(&shard.len())
                && shard
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        })
}

/// The published files, kept in `dir`: listed from `api_base` (normally
/// [`API_BASE`]) when the last listing is older than [`CHECK_EVERY`], the
/// changed ones downloaded. Every request names the app (rule 5).
pub async fn ensure(contact_email: &str, api_base: &str, dir: &Path) -> Shared {
    let checked = std::fs::metadata(dir.join(CHECKED))
        .and_then(|m| m.modified())
        .ok();
    let mut stale = None;
    if !checked.is_some_and(|at| crate::cache::is_fresh(at, CHECK_EVERY)) {
        match download(contact_email, api_base, dir).await {
            Ok(()) => {
                let _ = std::fs::write(dir.join(CHECKED), b"");
            }
            Err(e) => {
                tracing::info!(error = %e, "MrW's published scan wasn't refreshed");
                stale = Some(e);
            }
        }
    }
    Shared {
        files: read_kept(dir),
        checked_at: std::fs::metadata(dir.join(CHECKED))
            .and_then(|m| m.modified())
            .ok(),
        stale,
    }
}

async fn download(contact_email: &str, api_base: &str, dir: &Path) -> Result<(), NetError> {
    let client = crate::http::client_with_timeout(contact_email, TIMEOUT)?;
    let url = format!(
        "{}/repos/{REPO}/releases/tags/{TAG}",
        api_base.trim_end_matches('/')
    );
    let listing = get(&client, &url).await?;
    let release: Release = serde_json::from_slice(&listing)
        .map_err(|e| unexpected(format!("the release list: {e}")))?;
    std::fs::create_dir_all(dir).map_err(|e| io(dir, &e))?;
    let mut keep = Vec::new();
    for a in &release.assets {
        if !wanted(&a.name) || a.size > MAX_FILE {
            continue;
        }
        // Only from GitHub's own https download address (or the stand-in
        // the tests point `api_base` at).
        if !(a.browser_download_url.starts_with("https://")
            || a.browser_download_url.starts_with(api_base))
        {
            continue;
        }
        keep.push(a.name.clone());
        let path = dir.join(&a.name);
        let stamp = stamp_path(&path);
        if path.exists() && std::fs::read_to_string(&stamp).ok().as_deref() == Some(&a.updated_at) {
            continue;
        }
        let bytes = get(&client, &a.browser_download_url).await?;
        // Checked before it's kept: a file that doesn't read must not
        // replace one that did.
        ex::read_share(&gunzip(&bytes)?).map_err(|e| unexpected(format!("{}: {e}", a.name)))?;
        write_atomic(&path, &bytes)?;
        let _ = std::fs::write(&stamp, &a.updated_at);
    }
    // A server that stopped publishing leaves nothing stale behind.
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let file = name.strip_suffix(".stamp").unwrap_or(&name);
            if wanted(file) && !keep.iter().any(|k| k == file) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(())
}

async fn get(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, NetError> {
    let mut response = client.get(url).send().await.map_err(network(SERVICE))?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(NetError::Status {
            service: SERVICE,
            status,
        });
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network(SERVICE))? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() as u64 > MAX_FILE {
            return Err(unexpected("a file far bigger than a scan".into()));
        }
    }
    Ok(bytes)
}

/// The kept files that read (one that doesn't is skipped, not fatal).
fn read_kept(dir: &Path) -> Vec<ShareFile> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| wanted(n))
        .collect();
    names.sort();
    names
        .iter()
        .filter_map(|n| {
            let bytes = std::fs::read(dir.join(n)).ok()?;
            ex::read_share(&gunzip(&bytes).ok()?).ok()
        })
        .collect()
}

/// Un-gzips, up to 8x the largest file (MrW's bound on what it inflates).
fn gunzip(bytes: &[u8]) -> Result<Vec<u8>, NetError> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take(8 * MAX_FILE)
        .read_to_end(&mut out)
        .map_err(|e| unexpected(format!("not gzip: {e}")))?;
    Ok(out)
}

fn stamp_path(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".stamp");
    PathBuf::from(p)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), NetError> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes).map_err(|e| io(&tmp, &e))?;
    std::fs::rename(&tmp, path).map_err(|e| io(path, &e))
}

fn unexpected(message: String) -> NetError {
    NetError::Unexpected {
        service: SERVICE,
        message,
    }
}

fn io(path: &Path, e: &std::io::Error) -> NetError {
    unexpected(format!("writing {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use wiremock::matchers::{header_regex, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const CONTACT: &str = "test@example.com";
    const LISTING: &str = "/repos/kadircelebi/poe2-filtre-data/releases/tags/data";

    fn gz(text: &str) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(text.as_bytes()).unwrap();
        e.finish().unwrap()
    }

    fn scan(value: f64) -> String {
        format!(
            r#"{{"version":1,"league":"Conquerors of Wraeclast","keys":{{"Vile Robe|q21":
            {{"base":"Vile Robe","kind":"quality","min":21,"value_ex":{value},"listings":12,"samples":5,
            "scanned_at":"2026-12-19T10:00:00Z"}}}}}}"#
        )
    }

    fn release(server: &str, updated: &str) -> String {
        format!(
            r#"{{"assets":[
              {{"name":"exceptional-a.json.gz","size":100,"updated_at":"{updated}","browser_download_url":"{server}/dl/a"}},
              {{"name":"prices.json.gz","size":100,"updated_at":"x","browser_download_url":"{server}/dl/p"}},
              {{"name":"evil.exe","size":100,"updated_at":"x","browser_download_url":"{server}/dl/e"}}]}}"#
        )
    }

    #[test]
    fn only_scan_files_are_wanted() {
        assert!(wanted("exceptional-a.json.gz"));
        assert!(wanted("exceptional-eu_2.json.gz"));
        assert!(!wanted("exceptional-../x.json.gz"));
        assert!(!wanted("exceptional-.json.gz"));
        assert!(!wanted("prices.json.gz"));
    }

    #[tokio::test]
    async fn the_release_is_listed_its_scans_kept_and_reused_within_the_hour() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(LISTING))
            .and(header_regex("user-agent", "^poe2-pricer/"))
            .respond_with(ResponseTemplate::new(200).set_body_string(release(&server.uri(), "t1")))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/dl/a"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(gz(&scan(42.0))))
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let got = ensure(CONTACT, &server.uri(), dir.path()).await;
        assert!(got.stale.is_none(), "{:?}", got.stale);
        assert_eq!(got.files.len(), 1);
        assert_eq!(got.files[0].keys["Vile Robe|q21"].value_ex, 42.0);
        // Within the hour: read from disk, nothing asked (expect(1) above).
        let again = ensure(CONTACT, &server.uri(), dir.path()).await;
        assert_eq!(again.files.len(), 1);
    }

    #[tokio::test]
    async fn an_unchanged_file_isnt_downloaded_again_and_a_gone_one_is_removed() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/dl/a"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(gz(&scan(1.0))))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(LISTING))
            .respond_with(ResponseTemplate::new(200).set_body_string(release(&server.uri(), "t1")))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        ensure(CONTACT, &server.uri(), dir.path()).await;
        // The hour is up: listed again, same stamp, no download.
        std::fs::remove_file(dir.path().join(CHECKED)).unwrap();
        assert_eq!(
            ensure(CONTACT, &server.uri(), dir.path()).await.files.len(),
            1
        );
        // The server stopped publishing it: removed.
        server.reset().await;
        Mock::given(method("GET"))
            .and(path(LISTING))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"assets":[]}"#))
            .mount(&server)
            .await;
        std::fs::remove_file(dir.path().join(CHECKED)).unwrap();
        assert!(
            ensure(CONTACT, &server.uri(), dir.path())
                .await
                .files
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_failure_keeps_the_old_files_and_a_bad_one_never_replaces_them() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(LISTING))
            .respond_with(ResponseTemplate::new(200).set_body_string(release(&server.uri(), "t1")))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/dl/a"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(gz(&scan(7.0))))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        ensure(CONTACT, &server.uri(), dir.path()).await;
        // Next hour: a new version that isn't a scan.
        Mock::given(method("GET"))
            .and(path(LISTING))
            .respond_with(ResponseTemplate::new(200).set_body_string(release(&server.uri(), "t2")))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/dl/a"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(gz("<html>")))
            .mount(&server)
            .await;
        std::fs::remove_file(dir.path().join(CHECKED)).unwrap();
        let got = ensure(CONTACT, &server.uri(), dir.path()).await;
        assert!(got.stale.is_some());
        assert_eq!(got.files[0].keys["Vile Robe|q21"].value_ex, 7.0);
        // GitHub down: the same.
        server.reset().await;
        std::fs::remove_file(dir.path().join(CHECKED)).ok();
        let got = ensure(CONTACT, &server.uri(), dir.path()).await;
        assert!(matches!(
            got.stale,
            Some(NetError::Status { status: 404, .. })
        ));
        assert_eq!(got.files.len(), 1);
    }
}
