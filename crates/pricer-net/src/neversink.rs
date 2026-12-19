//! NeverSink's filter for PoE2, fetched from its GitHub repository and kept
//! on disk: the base the loot filter's rules go on top of
//! (`pricer_core::loot_filter`). Ported from MrW Overlay's
//! `neversink.Ensure` (MIT; see `pricer_core::loot_filter`).
//!
//! A kept copy younger than [`MAX_AGE`] is used without asking. An older
//! one is asked for with its ETag, so an unchanged file costs one small
//! answer (304). When GitHub fails, the kept copy is used: a slightly old
//! NeverSink still makes a good filter, and no filter at all would not.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::NetError;
use crate::http::network;

const SERVICE: &str = "NeverSink's GitHub";

/// NeverSink's repository on raw.githubusercontent.com (the `main` branch's
/// files; its release tags lag behind it).
pub const RAW_BASE: &str =
    "https://raw.githubusercontent.com/NeverSinkDev/NeverSink-Filter-for-PoE2/main/";

/// How long a kept copy is used before GitHub is asked again. NeverSink
/// updates a few times a week; a patch that renames an item needs his
/// correction within hours (an unknown name makes the game refuse the
/// file, though our self-check guards our own rules from that).
pub const MAX_AGE: Duration = Duration::from_secs(6 * 60 * 60);
/// A download can be slow; the file is about 300 KB.
const TIMEOUT: Duration = Duration::from_secs(60);
/// The largest file taken (NeverSink's are under 1 MB).
const MAX_FILE: usize = 32 * 1024 * 1024;

/// A copy of NeverSink's file.
#[derive(Debug)]
pub struct Copy {
    pub text: String,
    /// When it was fetched (or last confirmed unchanged).
    pub checked_at: SystemTime,
    /// Why GitHub wasn't asked or didn't answer, when an old copy is used.
    pub stale: Option<NetError>,
}

/// NeverSink's `file` (e.g. "NeverSink's filter 2 - 3-STRICT.filter") from
/// `dir`, fetched from `base_url` (normally [`RAW_BASE`]) when missing or
/// older than [`MAX_AGE`].
pub async fn ensure(
    contact_email: &str,
    base_url: &str,
    file: &str,
    dir: &Path,
) -> Result<Copy, NetError> {
    let path = dir.join(file);
    let kept = read_kept(&path);
    if let Some((text, at)) = &kept
        && crate::cache::is_fresh(*at, MAX_AGE)
    {
        return Ok(Copy {
            text: text.clone(),
            checked_at: *at,
            stale: None,
        });
    }
    let etag = kept
        .as_ref()
        .and_then(|_| std::fs::read_to_string(etag_path(&path)).ok())
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty());
    match download(contact_email, base_url, file, etag.as_deref()).await {
        Ok(Answer::Unchanged) => {
            let (text, _) = kept.expect("an ETag is sent only with a kept copy");
            // Its age starts again: it was confirmed current just now.
            let now = SystemTime::now();
            if let Ok(f) = std::fs::File::options().append(true).open(&path) {
                let _ = f.set_modified(now);
            }
            Ok(Copy {
                text,
                checked_at: now,
                stale: None,
            })
        }
        Ok(Answer::New { text, etag }) => {
            std::fs::create_dir_all(dir).map_err(|e| io(&path, &e))?;
            // The old tag goes first: a tag must never speak for another
            // file (a crash between the two writes then costs one full
            // download, never a wrong 304).
            let _ = std::fs::remove_file(etag_path(&path));
            write_atomic(&path, text.as_bytes())?;
            if let Some(tag) = etag {
                let _ = write_atomic(&etag_path(&path), tag.as_bytes());
            }
            Ok(Copy {
                text,
                checked_at: SystemTime::now(),
                stale: None,
            })
        }
        // A kept copy, however old, beats no filter.
        Err(e) => match kept {
            Some((text, at)) => Ok(Copy {
                text,
                checked_at: at,
                stale: Some(e),
            }),
            None => Err(e),
        },
    }
}

/// The URL of NeverSink's `file` under `base_url`.
pub fn url(base_url: &str, file: &str) -> String {
    // The names hold spaces and an apostrophe: escaped as a URL path.
    let escaped: String = file
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect();
    format!("{}/{escaped}", base_url.trim_end_matches('/'))
}

enum Answer {
    Unchanged,
    New { text: String, etag: Option<String> },
}

async fn download(
    contact_email: &str,
    base_url: &str,
    file: &str,
    etag: Option<&str>,
) -> Result<Answer, NetError> {
    let client = crate::http::client_with_timeout(contact_email, TIMEOUT)?;
    let mut request = client.get(url(base_url, file));
    if let Some(tag) = etag {
        request = request.header("If-None-Match", tag);
    }
    let mut response = request.send().await.map_err(network(SERVICE))?;
    let status = response.status().as_u16();
    if status == 304 && etag.is_some() {
        return Ok(Answer::Unchanged);
    }
    if status != 200 {
        return Err(NetError::Status {
            service: SERVICE,
            status,
        });
    }
    let new_etag = response
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network(SERVICE))? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_FILE {
            return Err(unexpected("the file is far bigger than NeverSink's".into()));
        }
    }
    let text = String::from_utf8(bytes).map_err(|_| unexpected("the file isn't text".into()))?;
    // A captive portal's page or an error page served as 200 mustn't become
    // the base of the player's filter.
    if text.len() < 10_000 || !text.contains("NeverSink") {
        return Err(unexpected("the answer isn't NeverSink's filter".into()));
    }
    Ok(Answer::New {
        text,
        etag: new_etag,
    })
}

/// The kept copy and when it was fetched (its file's modified time).
fn read_kept(path: &Path) -> Option<(String, SystemTime)> {
    let at = std::fs::metadata(path).ok()?.modified().ok()?;
    let text = std::fs::read_to_string(path).ok()?;
    Some((text, at))
}

fn etag_path(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".etag");
    PathBuf::from(p)
}

/// Writes through a temporary file and a rename, so a reader (or a crash)
/// never sees half a file.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), NetError> {
    let tmp = {
        let mut p = path.as_os_str().to_owned();
        p.push(".tmp");
        PathBuf::from(p)
    };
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
    use wiremock::matchers::{header, header_regex, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const CONTACT: &str = "test@example.com";
    const FILE: &str = "NeverSink's filter 2 - 3-STRICT.filter";
    const AT: &str = "/NeverSink%27s%20filter%202%20-%203-STRICT.filter";

    fn body() -> String {
        format!("# NeverSink's filter\n{}", "Show\n".repeat(3000))
    }

    #[test]
    fn the_name_is_escaped_in_the_url() {
        assert_eq!(url("http://x/main/", FILE), format!("http://x/main{AT}"));
    }

    #[tokio::test]
    async fn a_missing_copy_is_fetched_and_kept_with_its_etag() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(AT))
            .and(header_regex("user-agent", "^poe2-pricer/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(body())
                    .insert_header("etag", "\"v1\""),
            )
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let copy = ensure(CONTACT, &server.uri(), FILE, dir.path())
            .await
            .unwrap();
        assert_eq!(copy.text, body());
        assert!(copy.stale.is_none());
        assert_eq!(
            std::fs::read_to_string(dir.path().join(format!("{FILE}.etag"))).unwrap(),
            "\"v1\""
        );
        // Fresh now: used without asking (the mock expects one request).
        let again = ensure(CONTACT, &server.uri(), FILE, dir.path())
            .await
            .unwrap();
        assert_eq!(again.text, body());
    }

    #[tokio::test]
    async fn an_old_copy_is_asked_for_with_its_etag_and_a_304_keeps_it() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(AT))
            .and(header("if-none-match", "\"v1\""))
            .respond_with(ResponseTemplate::new(304))
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let kept = dir.path().join(FILE);
        std::fs::write(&kept, body()).unwrap();
        std::fs::write(dir.path().join(format!("{FILE}.etag")), "\"v1\"").unwrap();
        let old = SystemTime::now() - MAX_AGE - Duration::from_secs(60);
        std::fs::File::options()
            .append(true)
            .open(&kept)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let copy = ensure(CONTACT, &server.uri(), FILE, dir.path())
            .await
            .unwrap();
        assert_eq!(copy.text, body());
        assert!(copy.stale.is_none());
        // Its age started again.
        assert!(crate::cache::is_fresh(
            std::fs::metadata(&kept).unwrap().modified().unwrap(),
            MAX_AGE
        ));
    }

    #[tokio::test]
    async fn a_failure_or_a_strange_answer_falls_back_to_the_kept_copy() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string("<html>sign in to the wifi</html>"),
            )
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        // Nothing kept: the error.
        let err = ensure(CONTACT, &server.uri(), FILE, dir.path())
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("isn't NeverSink's filter"),
            "{err}"
        );
        // An old copy: used, with why it's old.
        let kept = dir.path().join(FILE);
        std::fs::write(&kept, body()).unwrap();
        let old = SystemTime::now() - MAX_AGE - Duration::from_secs(60);
        std::fs::File::options()
            .append(true)
            .open(&kept)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let copy = ensure(CONTACT, &server.uri(), FILE, dir.path())
            .await
            .unwrap();
        assert_eq!(copy.text, body());
        assert!(copy.stale.is_some());
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), body());
    }

    #[tokio::test]
    async fn nothing_goes_out_without_a_contact() {
        let dir = tempfile::tempdir().unwrap();
        let err = ensure("", "http://127.0.0.1:9", FILE, dir.path())
            .await
            .unwrap_err();
        assert_eq!(err, NetError::NoContact);
    }
}
