//! Fetching the app's own copy of Path of Building from PoB's GitHub
//! repository, as PoB's own updater does: its `manifest.xml` names every
//! file and its SHA-1, and each file is fetched from
//! raw.githubusercontent.com at the release's tag (or the released branch,
//! for a release PoB didn't tag) and checked against it.
//!
//! An update check is one request (the released branch's manifest). Files
//! are fetched only for a new version, only those that changed, a few at a
//! time ([`AT_ONCE`]); the first copy is about 1,400 files (90 MB).

use std::path::Path;
use std::time::Duration;

use futures_util::stream::{self, StreamExt};
use pricer_core::pob_copy::{self, Manifest, Wanted};
use sha1::{Digest, Sha1};

use crate::NetError;
use crate::http::network;

const SERVICE: &str = "Path of Building's GitHub";
/// How many files are fetched at once.
pub const AT_ONCE: usize = 8;
/// One file (the largest are a few MB).
const TIMEOUT: Duration = Duration::from_secs(120);
/// No file of PoB's is near this.
const MAX_FILE: usize = 64 * 1024 * 1024;

/// The manifest of the newest release (the released branch's).
pub async fn newest(contact_email: &str, raw_base: &str) -> Result<Manifest, NetError> {
    manifest(contact_email, raw_base, pob_copy::RELEASED_BRANCH).await
}

/// The manifest at `tag` (or a branch).
pub async fn manifest(
    contact_email: &str,
    raw_base: &str,
    tag: &str,
) -> Result<Manifest, NetError> {
    let client = crate::http::client_with_timeout(contact_email, TIMEOUT)?;
    let url = pob_copy::raw_url(raw_base, tag, "manifest.xml");
    let bytes = get(&client, &url).await?;
    let text = String::from_utf8(bytes).map_err(|e| unexpected(e.to_string()))?;
    pob_copy::parse(&text).map_err(|e| unexpected(e.to_string()))
}

/// Fetches `files` at `tag` into `dest` (each to its `local` path), each
/// checked against its SHA-1; `done` is told each file's count as it
/// lands. The first failure stops it (files already written stay, for the
/// caller to throw away).
pub async fn fetch(
    contact_email: &str,
    raw_base: &str,
    tag: &str,
    files: &[Wanted],
    dest: &Path,
    done: &(dyn Fn(usize) + Sync),
) -> Result<(), NetError> {
    let client = crate::http::client_with_timeout(contact_email, TIMEOUT)?;
    let mut landed = 0;
    let mut results = stream::iter(files)
        .map(|w| {
            let client = &client;
            async move {
                let url = pob_copy::raw_url(raw_base, tag, &w.repo_path);
                let bytes = get(client, &url).await?;
                let got = hex(&Sha1::digest(&bytes));
                if got != w.sha1 && crlf_sha1(&bytes) != w.sha1 {
                    return Err(unexpected(format!(
                        "{} isn't what PoB's manifest says (sha1 {got}, not {})",
                        w.repo_path, w.sha1
                    )));
                }
                let path = dest.join(&w.local);
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| io(&path, e))?;
                }
                std::fs::write(&path, &bytes).map_err(|e| io(&path, e))
            }
        })
        .buffer_unordered(AT_ONCE);
    while let Some(r) = results.next().await {
        r?;
        landed += 1;
        done(landed);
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
        if bytes.len() > MAX_FILE {
            return Err(unexpected(format!("{url} is too big")));
        }
    }
    Ok(bytes)
}

fn unexpected(message: String) -> NetError {
    NetError::Unexpected {
        service: SERVICE,
        message,
    }
}

fn io(path: &Path, e: std::io::Error) -> NetError {
    unexpected(format!("writing {}: {e}", path.display()))
}

/// The sha1 PoB's manifest gives a text file: taken with every "\n" made
/// "\r\n", as PoB's own updater (UpdateCheck.lua) also accepts. GitHub
/// serves "\n"; the file is kept as served.
fn crlf_sha1(bytes: &[u8]) -> String {
    let mut h = Sha1::new();
    for part in bytes.split_inclusive(|b| *b == b'\n') {
        match part.strip_suffix(b"\n") {
            Some(line) => {
                h.update(line);
                h.update(b"\r\n");
            }
            None => h.update(part),
        }
    }
    hex(&h.finalize())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header_regex, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const CONTACT: &str = "test@example.com";

    fn sha1_of(b: &[u8]) -> String {
        hex(&Sha1::digest(b))
    }

    fn at(p: &str) -> String {
        format!("/{}/{p}", pob_copy::REPO)
    }

    #[tokio::test]
    async fn the_newest_manifest_is_the_released_branchs() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(at("master/manifest.xml")))
            .and(header_regex("user-agent", "^poe2-pricer/"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"<PoBVersion><Version number="0.27.0"/><File name="Launch.lua" part="program" sha1="ab"/></PoBVersion>"#,
            ))
            .expect(1)
            .mount(&server)
            .await;
        let m = newest(CONTACT, &server.uri()).await.unwrap();
        assert_eq!(m.version, "0.27.0");
    }

    #[tokio::test]
    async fn nothing_goes_out_without_a_contact() {
        assert_eq!(
            newest("", "http://127.0.0.1:9").await,
            Err(NetError::NoContact)
        );
    }

    #[tokio::test]
    async fn files_land_where_the_copy_keeps_them_checked_by_sha1() {
        let server = MockServer::start().await;
        let launch = b"-- Launch".to_vec();
        let json = b"-- dkjson".to_vec();
        Mock::given(method("GET"))
            .and(path(at("v0.27.0/src/Launch.lua")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(launch.clone()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(at("v0.27.0/runtime/lua/dkjson.lua")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(json.clone()))
            .mount(&server)
            .await;
        let files = [
            Wanted {
                repo_path: "src/Launch.lua".into(),
                local: "Launch.lua".into(),
                sha1: sha1_of(&launch),
            },
            Wanted {
                repo_path: "runtime/lua/dkjson.lua".into(),
                local: "lua/dkjson.lua".into(),
                sha1: sha1_of(&json),
            },
        ];
        let dir = tempfile::tempdir().unwrap();
        let count = std::sync::atomic::AtomicUsize::new(0);
        fetch(
            CONTACT,
            &server.uri(),
            "v0.27.0",
            &files,
            dir.path(),
            &|n| {
                count.store(n, std::sync::atomic::Ordering::SeqCst);
            },
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("Launch.lua")).unwrap(),
            launch
        );
        assert_eq!(
            std::fs::read(dir.path().join("lua/dkjson.lua")).unwrap(),
            json
        );
        assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_file_that_doesnt_match_its_sha1_is_refused() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(at("v0.27.0/src/Launch.lua")))
            .respond_with(ResponseTemplate::new(200).set_body_string("tampered"))
            .mount(&server)
            .await;
        let files = [Wanted {
            repo_path: "src/Launch.lua".into(),
            local: "Launch.lua".into(),
            sha1: sha1_of(b"original"),
        }];
        let dir = tempfile::tempdir().unwrap();
        let err = fetch(
            CONTACT,
            &server.uri(),
            "v0.27.0",
            &files,
            dir.path(),
            &|_| {},
        )
        .await
        .unwrap_err();
        assert!(
            err.to_string().contains("isn't what PoB's manifest says"),
            "{err}"
        );
        assert!(!dir.path().join("Launch.lua").exists());
    }

    #[tokio::test]
    async fn a_text_file_hashed_with_windows_line_endings_is_taken() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(at("v0.27.0/LICENSE.md")))
            .respond_with(ResponseTemplate::new(200).set_body_string("one\ntwo\n"))
            .mount(&server)
            .await;
        let files = [Wanted {
            repo_path: "LICENSE.md".into(),
            local: "LICENSE.md".into(),
            sha1: sha1_of(b"one\r\ntwo\r\n"),
        }];
        let dir = tempfile::tempdir().unwrap();
        fetch(
            CONTACT,
            &server.uri(),
            "v0.27.0",
            &files,
            dir.path(),
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("LICENSE.md")).unwrap(),
            b"one\ntwo\n"
        );
    }

    #[tokio::test]
    async fn a_missing_file_stops_the_fetch() {
        let server = MockServer::start().await;
        let files = [Wanted {
            repo_path: "src/Gone.lua".into(),
            local: "Gone.lua".into(),
            sha1: "00".into(),
        }];
        let dir = tempfile::tempdir().unwrap();
        let err = fetch(
            CONTACT,
            &server.uri(),
            "v0.27.0",
            &files,
            dir.path(),
            &|_| {},
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, NetError::Status { status: 404, .. }),
            "{err:?}"
        );
    }
}
