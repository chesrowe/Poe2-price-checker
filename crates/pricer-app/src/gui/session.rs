//! The user's POESESSID for live search alerts and Travel to Hideout, kept
//! encrypted with Windows' DPAPI (`CryptProtectData`, tied to the Windows
//! account) in its own file, never in the config, never logged. The user
//! decided on 2026-12-12 to allow it for live alerts, and on 2026-12-19 for
//! Travel to Hideout (CLAUDE.md rule 7). It is pasted in the Settings, or
//! brought by the login window (`super::login`).

use std::path::{Path, PathBuf};

use pricer_net::live::Session;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

/// Where the encrypted session lives: beside the cache folder.
pub fn file(cache_dir: &Path) -> PathBuf {
    cache_dir.parent().unwrap_or(cache_dir).join("session.dat")
}

/// Encrypts and saves the session.
pub fn save(path: &Path, session: &Session) -> anyhow::Result<()> {
    let sealed = protect(session.expose().as_bytes())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, sealed)?;
    Ok(())
}

/// The saved session, if there is one this Windows account can open. One
/// that can't be (saved on another PC or Windows account: DPAPI ties it to
/// the account) is logged, and counts as none.
pub fn load(path: &Path) -> Option<Session> {
    let session = open(path);
    if session.is_none() && path.is_file() {
        tracing::warn!(
            file = %path.display(),
            "the saved POESESSID can't be opened on this Windows account; paste it again"
        );
    }
    session
}

/// Whether a session file is there that this Windows account can't open.
pub fn unreadable(path: &Path) -> bool {
    path.is_file() && open(path).is_none()
}

fn open(path: &Path) -> Option<Session> {
    let sealed = std::fs::read(path).ok()?;
    let plain = unprotect(&sealed).ok()?;
    Session::new(std::str::from_utf8(&plain).ok()?)
}

/// Deletes the saved session.
pub fn forget(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

pub(crate) fn protect(plain: &[u8]) -> anyhow::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plain.len())?,
        pbData: plain.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` points at `plain`, alive for the call; DPAPI only
    // reads it. `output` is filled by the call and freed below.
    unsafe {
        CryptProtectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )?;
    }
    Ok(take(output))
}

pub(crate) fn unprotect(sealed: &[u8]) -> anyhow::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(sealed.len())?,
        pbData: sealed.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `protect`.
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )?;
    }
    Ok(take(output))
}

/// Copies DPAPI's output out and frees it.
fn take(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if blob.pbData.is_null() {
        return Vec::new();
    }
    // SAFETY: DPAPI gave `cbData` bytes at `pbData`, allocated with
    // LocalAlloc; they are copied, then freed once.
    unsafe {
        let bytes = std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(blob.pbData.cast())));
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_round_trips_encrypted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.dat");
        let session = Session::new("0123456789abcdef").unwrap();
        save(&path, &session).unwrap();
        let raw = std::fs::read(&path).unwrap();
        assert!(
            !raw.windows(16).any(|w| w == b"0123456789abcdef"),
            "the file mustn't hold the session in the clear"
        );
        assert_eq!(load(&path), Some(session));
        forget(&path).unwrap();
        assert_eq!(load(&path), None);
        assert!(!unreadable(&path), "no file: nothing to say");
        forget(&path).unwrap();
    }

    #[test]
    fn a_damaged_file_is_no_session_and_saving_makes_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.dat");
        std::fs::write(&path, b"not a DPAPI blob").unwrap();
        assert_eq!(load(&path), None, "unreadable: as if none were saved");
        assert!(unreadable(&path), "but said to be there");

        let deeper = dir.path().join("new").join("session.dat");
        let session = Session::new("abc123").unwrap();
        save(&deeper, &session).unwrap();
        assert_eq!(load(&deeper), Some(session));
    }

    #[test]
    fn the_session_file_sits_beside_the_cache_folder() {
        let cache = Path::new("C:/Users/u/AppData/Local/poe2-pricer/cache");
        assert_eq!(
            file(cache),
            Path::new("C:/Users/u/AppData/Local/poe2-pricer/session.dat"),
            "kept apart from the cached answers"
        );
    }
}

/// A live alert on the real trade site with the session saved in Settings,
/// run by hand on the user's PC (CLAUDE.md rule 7: the session goes only to
/// the socket and its token fetches, through `Pricer::live`):
///
/// ```text
/// POE2_PRICER_CONTACT=you@example.com POE2_PRICER_LEAGUE="..." \
///   cargo test -p pricer-app a_live_alert_on_the_real_site -- --ignored --nocapture
/// ```
///
/// It searches rare rings (listed every few seconds in a busy league),
/// opens the live socket and waits up to three minutes for a new listing to
/// be announced and fetched: the token fetch with the session that the site
/// refused before ("Token is invalid"). The session is never printed.
#[cfg(test)]
mod live_tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use pricer_core::Config;
    use pricer_net::live::Event;
    use pricer_net::{Endpoints, Pricer};

    #[test]
    #[ignore = "talks to the trade site with the user's saved POESESSID"]
    fn a_live_alert_on_the_real_site_finds_and_fetches_a_listing() {
        let paths = crate::paths::Paths::discover().unwrap();
        let session = super::load(&super::file(&paths.cache_dir))
            .expect("no POESESSID saved in Settings on this Windows account");
        // Its shape only, never the session itself: GGG's are 32 hex digits.
        let id = session.expose();
        println!(
            "session: {} characters, all hex digits: {}",
            id.len(),
            id.chars().all(|c| c.is_ascii_hexdigit())
        );
        // Info and above only: the socket's trace lines carry the cookie.
        let _ = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::INFO)
            .with_test_writer()
            .try_init();
        let config = Config {
            contact_email: std::env::var("POE2_PRICER_CONTACT")
                .expect("set POE2_PRICER_CONTACT to the email to send in the User-Agent"),
            league: std::env::var("POE2_PRICER_LEAGUE").unwrap_or_default(),
            ..Config::default()
        };
        let cache = tempfile::tempdir().unwrap();
        let pricer = Pricer::new(&config, cache.path(), &Endpoints::default()).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let events: Arc<Mutex<Vec<String>>> = Arc::default();
        let found = Arc::new(Mutex::new(0usize));
        runtime.block_on(async {
            let item = pricer_core::parse(
                "Item Class: Rings\nRarity: Rare\nX\nGold Ring\n--------\nItem Level: 80\n",
            )
            .unwrap();
            let mut plan = pricer.plan(&item).await;
            plan.base_type = None;
            for s in &mut plan.stats {
                s.enabled = false;
            }
            let quote = pricer.search(plan).await.unwrap();
            println!(
                "search {} ({}): {}",
                quote.search_id, quote.league, quote.url
            );
            let seen = Arc::clone(&events);
            let count = Arc::clone(&found);
            let live = pricer.live(&quote.search_id, &session, move |e| {
                let line = match &e {
                    Event::Live => "live".to_owned(),
                    Event::Found(listings) => {
                        *count.lock().unwrap() += listings.len();
                        let titles: Vec<String> = listings
                            .iter()
                            .map(|r| {
                                format!(
                                    "{} at {:?}",
                                    r.item.details().title,
                                    r.listing.price.as_ref().map(|p| (p.amount, &p.currency))
                                )
                            })
                            .collect();
                        format!("found {titles:?}")
                    }
                    Event::FetchFailed { listings, error } => {
                        format!("{listings} couldn't be fetched: {error}")
                    }
                    Event::Ended(why) => format!("ended: {why:?}"),
                };
                println!("  {line}");
                seen.lock().unwrap().push(line);
            });
            // Long enough for a few listings; then the socket is let go.
            let _ = tokio::time::timeout(Duration::from_secs(180), async {
                tokio::pin!(live);
                loop {
                    tokio::select! {
                        () = &mut live => break,
                        () = tokio::time::sleep(Duration::from_secs(1)) => {
                            if *found.lock().unwrap() >= 2 {
                                break;
                            }
                        }
                    }
                }
            })
            .await;
        });
        let events = events.lock().unwrap();
        assert!(
            events.iter().any(|e| e == "live"),
            "the site never accepted the socket: {events:?}"
        );
        assert!(
            !events.iter().any(|e| e.contains("couldn't be fetched")),
            "announced listings weren't fetched: {events:?}"
        );
        assert!(
            *found.lock().unwrap() > 0,
            "no new listing in three minutes: {events:?}"
        );
    }

    /// Which User-Agent the live socket takes the saved session with: the
    /// app's own, the browser's (POE2_PRICER_BROWSER_UA, pasted by the user)
    /// and the browser's with the app's after it. Prints each answer only.
    #[test]
    #[ignore = "talks to the trade site with the user's saved POESESSID"]
    fn which_handshake_the_live_socket_takes() {
        let paths = crate::paths::Paths::discover().unwrap();
        let session = super::load(&super::file(&paths.cache_dir))
            .expect("no POESESSID saved in Settings on this Windows account");
        let contact = std::env::var("POE2_PRICER_CONTACT")
            .expect("set POE2_PRICER_CONTACT to the email to send in the User-Agent");
        // Info and above only: the socket's trace lines carry the cookie.
        let _ = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::INFO)
            .with_test_writer()
            .try_init();
        let browser = std::env::var("POE2_PRICER_BROWSER_UA")
            .expect("set POE2_PRICER_BROWSER_UA to the browser's User-Agent");
        let config = Config {
            contact_email: contact.clone(),
            league: std::env::var("POE2_PRICER_LEAGUE").unwrap_or_default(),
            ..Config::default()
        };
        let cache = tempfile::tempdir().unwrap();
        let pricer = Pricer::new(&config, cache.path(), &Endpoints::default()).unwrap();
        let app = pricer_net::user_agent(&contact).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let item = pricer_core::parse(
                "Item Class: Rings\nRarity: Rare\nX\nGold Ring\n--------\nItem Level: 80\n",
            )
            .unwrap();
            let mut plan = pricer.plan(&item).await;
            plan.base_type = None;
            for s in &mut plan.stats {
                s.enabled = false;
            }
            let quote = pricer.search(plan).await.unwrap();
            let base = Endpoints::default().trade;
            use pricer_net::live::{Family, Probe};
            // The site's POETOKEN, from a file the user saved (never printed).
            let token: Option<&'static str> = std::env::var("POE2_PRICER_POETOKEN_FILE")
                .ok()
                .and_then(|f| std::fs::read_to_string(f).ok())
                .map(|t| &*Box::leak(t.trim().to_owned().into_boxed_str()));
            let mut tries = vec![
                ("the app's UA", app.clone(), Probe::Session, Family::Any),
                (
                    "the browser's UA",
                    browser.clone(),
                    Probe::Session,
                    Family::Any,
                ),
                (
                    "both UAs",
                    format!("{browser} {app}"),
                    Probe::Session,
                    Family::Any,
                ),
                ("IPv4 only", app.clone(), Probe::Session, Family::V4),
                ("IPv6 only", app.clone(), Probe::Session, Family::V6),
                ("no cookie", app.clone(), Probe::NoCookie, Family::Any),
                ("a made-up session", app.clone(), Probe::MadeUp, Family::Any),
            ];
            // Cloudflare's cf_clearance, from a file the user saved (never printed).
            let clearance: Option<&'static str> = std::env::var("POE2_PRICER_CF_FILE")
                .ok()
                .and_then(|f| std::fs::read_to_string(f).ok())
                .map(|t| &*Box::leak(t.trim().to_owned().into_boxed_str()));
            if let Some(clearance) = clearance {
                tries.push((
                    "session + cf_clearance, the browser's UA",
                    browser.clone(),
                    Probe::SessionAndClearance(clearance),
                    Family::V4,
                ));
                tries.push((
                    "session + cf_clearance, the app's UA",
                    app.clone(),
                    Probe::SessionAndClearance(clearance),
                    Family::V4,
                ));
            }
            if let Some(token) = token {
                tries.push((
                    "session + POETOKEN",
                    app.clone(),
                    Probe::SessionAndToken(token),
                    Family::Any,
                ));
                tries.push((
                    "POETOKEN only",
                    app.clone(),
                    Probe::TokenOnly(token),
                    Family::Any,
                ));
            }
            for (name, agent, probe, family) in tries {
                let answer = pricer_net::live::try_handshake(
                    &base,
                    &agent,
                    &session,
                    &quote.league,
                    &quote.search_id,
                    probe,
                    family,
                )
                .await;
                println!(
                    "{name}: {}",
                    match answer {
                        Ok(()) => "accepted".to_owned(),
                        Err(e) => e.to_string(),
                    }
                );
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        });
    }
}
