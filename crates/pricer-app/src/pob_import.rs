//! Importing the character into the Path of Building build, as PoB's own
//! Import tab does ("Import items and skills", "Import passive tree and
//! jewels"), without opening PoB: the character comes from GGG's account
//! API, signed in as Path of Building signs in (PoB's public client; GGG
//! registers no new clients, and the user chose this on 2026-12-15), and
//! PoB's own import code, run in the `pob-calc` helper, writes it into the
//! build. The build file is then saved (the old one kept in the cache), so
//! the panel's "vs your" gear and PoB's DPS numbers follow the character.
//!
//! The sign-in is kept encrypted with DPAPI in `account.dat` beside the
//! cache, never in the config or a log. Requests go only when asked: a
//! sign-in, an import (by hand, or at most every `pob_import_minutes`).

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use pricer_core::account::{self, Token};
use pricer_net::account::{AccountClient, SignIn, character_hash};
use pricer_net::trade::Bearer;

use crate::pob;
use crate::pob_calc::{Calc, find};

/// Where the sign-in lives: beside the cache folder (like `session.dat`).
pub fn token_file(cache_dir: &Path) -> PathBuf {
    cache_dir.parent().unwrap_or(cache_dir).join("account.dat")
}

/// The saved sign-in, if this Windows account can open it.
pub fn load_token(path: &Path) -> Option<Token> {
    let sealed = std::fs::read(path).ok()?;
    let plain = crate::gui::session::unprotect(&sealed).ok()?;
    serde_json::from_slice(&plain).ok()
}

fn save_token(path: &Path, token: &Token) -> Result<()> {
    let plain = serde_json::to_vec(token)?;
    let sealed = crate::gui::session::protect(&plain)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, sealed).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

/// Forgets the sign-in.
pub fn sign_out(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// GGG's website and API, or stand-ins (`POE2_PRICER_POE_WWW_URL`,
/// `POE2_PRICER_POE_API_URL`, for tests).
pub fn client(contact_email: &str) -> Result<AccountClient> {
    let var = |name: &str, default: &str| {
        std::env::var(name)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| default.to_owned())
    };
    Ok(AccountClient::new(
        contact_email,
        &var("POE2_PRICER_POE_WWW_URL", account::WWW_URL),
        &var("POE2_PRICER_POE_API_URL", account::API_URL),
    )?)
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// 48 random bytes from Windows.
fn random() -> Result<[u8; 48]> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    let mut bytes = [0u8; 48];
    // SAFETY: the buffer is ours and its length is passed with it.
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .context("no random numbers from Windows")?;
    Ok(bytes)
}

/// How long the browser has to come back from the sign-in page.
const SIGN_IN_WAIT: Duration = Duration::from_secs(300);

/// Signs in: opens GGG's sign-in page in the browser (`open`), waits for
/// it to come back to `localhost`, trades its code for a token and saves
/// it. The account's name when GGG gives it.
pub fn sign_in(
    contact_email: &str,
    cache_dir: &Path,
    open: &dyn Fn(&str) -> Result<()>,
) -> Result<Option<String>> {
    let client = client(contact_email)?;
    let listener = account::REDIRECT_PORTS
        .iter()
        .find_map(|&port| TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).ok())
        .context("ports 49082 to 49084 are all in use (is Path of Building signing in?)")?;
    let port = listener.local_addr()?.port();
    let pkce = SignIn::new(&random()?);
    let url = client.authorize_url(&pkce, port);
    open(&url).context("opening the sign-in page in the browser")?;
    let code = wait_for_code(&listener, &pkce.state, SIGN_IN_WAIT)?;
    let token = runtime()?.block_on(client.exchange(&code, &pkce, port))?;
    save_token(&token_file(cache_dir), &token)?;
    Ok(token.account)
}

/// The sign-in's code, from the first request that carries one (or an
/// error); anything else (a favicon) is answered 404.
fn wait_for_code(listener: &TcpListener, state: &str, wait: Duration) -> Result<String> {
    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + wait;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(result) = answer(stream, state) {
                    return result.map_err(Into::into);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() > deadline {
                    bail!("the sign-in wasn't finished in the browser within 5 minutes");
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Answers one request to the redirect: the code or GGG's error, or `None`
/// for a request that isn't the sign-in's.
fn answer(mut stream: TcpStream, state: &str) -> Option<Result<String, account::AccountError>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buf = [0u8; 4096];
    let n = stream.read(&mut buf).ok()?;
    let request = String::from_utf8_lossy(&buf[..n]);
    let line = request.lines().next().unwrap_or_default().to_owned();
    if !line.starts_with("GET /?") {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    }
    let result = account::read_redirect(&line, state);
    let text = match &result {
        Ok(_) => "Signed in. poe2-pricer can now import your character into Path of Building and search the trade site for the Trader; you can close this tab.".to_owned(),
        Err(e) => format!("The sign-in didn't work: {e}"),
    };
    let body = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>poe2-pricer</title></head>\
         <body style=\"font-family:sans-serif;background:#121212;color:#eee;padding:3em\"><p>{}</p></body></html>",
        text.replace('&', "&amp;").replace('<', "&lt;")
    );
    let _ = stream.write_all(
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    );
    Some(result)
}

/// A usable token: the saved one, refreshed (and saved again) when it has
/// ended.
async fn token(client: &AccountClient, file: &Path) -> Result<Token> {
    let saved = load_token(file).context(
        "not signed in to GGG: sign in under Settings > Path of Building (or `poe2-pricer pob-import --sign-in`)",
    )?;
    if saved.fresh(now_unix()) {
        return Ok(saved);
    }
    let token = client
        .refresh(&saved)
        .await
        .context("renewing the sign-in")?;
    save_token(file, &token)?;
    Ok(token)
}

/// The character's whole answer from GGG (for the campaign tracker's
/// bonuses), when signed in.
pub fn fetch_character(
    contact_email: &str,
    cache_dir: &Path,
    name: &str,
) -> Result<serde_json::Value> {
    let client = client(contact_email)?;
    let file = token_file(cache_dir);
    runtime()?.block_on(async {
        let token = token(&client, &file).await?;
        anyhow::Ok(client.character(&token, name).await?)
    })
}

/// The account's characters from GGG (which was played last, for the
/// campaign tracker), kept for the tracker too, when signed in.
pub fn fetch_characters(
    contact_email: &str,
    cache_dir: &Path,
) -> Result<Vec<account::CharacterSummary>> {
    let client = client(contact_email)?;
    let file = token_file(cache_dir);
    let list = runtime()?.block_on(async {
        let token = token(&client, &file).await?;
        anyhow::Ok(client.characters(&token).await?)
    })?;
    if let Err(e) = crate::campaign::save_account(cache_dir, &list) {
        tracing::warn!(error = format!("{e:#}"), "keeping the account's characters");
    }
    Ok(list)
}

/// The sign-in for the Trader's searches on the real trade site: the
/// saved one (renewed when it has ended), only if GGG granted it trade.
/// Sent with the Trader's searches and fetches and nowhere else (rule 7).
pub async fn trade_bearer(contact_email: &str, cache_dir: &Path) -> Result<Bearer> {
    let client = client(contact_email)?;
    let token = token(&client, &token_file(cache_dir)).await.context(
        "the trade site only takes the Trader's searches signed in, and there is no sign-in",
    )?;
    if !token.can_trade() {
        bail!("{}", pricer_net::pricer::TRADER_SIGN_IN);
    }
    Ok(Bearer::new(&token.access_token))
}

/// Whether a sign-in is kept.
pub fn signed_in(cache_dir: &Path) -> bool {
    token_file(cache_dir).exists()
}

/// What an import is asked to do.
pub struct Request {
    pub contact_email: String,
    pub cache_dir: PathBuf,
    /// The config's `pob_dir`, `pob_build` and `pob_character`.
    pub pob_dir: String,
    pub pob_build: String,
    pub character: String,
    /// A build file named instead of `pob_build`'s.
    pub file: Option<PathBuf>,
    /// Import the passive tree and jewels too.
    pub tree: bool,
}

/// What an import did.
#[derive(Debug)]
pub struct Outcome {
    pub build: PathBuf,
    pub character: String,
    pub level: u32,
    /// PoB's status line, and any message it would have shown.
    pub status: String,
    pub messages: Vec<String>,
    /// The build as it was, kept.
    pub backup: PathBuf,
    /// PoB's numbers for the build as imported.
    pub numbers: pricer_core::pob::CalcBuild,
}

/// The build backups kept.
const BACKUPS: usize = 10;

/// Imports the character into the build and saves it.
pub fn import(req: &Request) -> Result<Outcome> {
    // The build first: nothing is asked of GGG without one to write.
    let path = match &req.file {
        Some(f) => f.clone(),
        None => {
            let mut watched = pob::Watched::default();
            watched.current(&req.pob_build);
            match watched.path() {
                Some(p) => p.to_owned(),
                None => bail!(
                    "{}: make one in Path of Building first (the import fills it)",
                    watched
                        .problem
                        .unwrap_or_else(|| "no Path of Building build".into())
                ),
            }
        }
    };
    let before =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let build = pricer_core::pob::read(&before).with_context(|| path.display().to_string())?;
    let pob_dir = find(&req.pob_dir)?;

    let client = client(&req.contact_email)?;
    let file = token_file(&req.cache_dir);
    let (summary, character) = runtime()?.block_on(async {
        let token = token(&client, &file).await?;
        let list = client.characters(&token).await?;
        // Who the player is, for the campaign tracker.
        if let Err(e) = crate::campaign::save_account(&req.cache_dir, &list) {
            tracing::warn!(error = format!("{e:#}"), "keeping the account's characters");
        }
        let chosen = account::choose(
            &list,
            &req.character,
            build.character_hash.as_deref(),
            character_hash,
        )?
        .clone();
        let character = client.character(&token, &chosen.name).await?;
        // The campaign bonuses it has used, for the campaign tracker.
        if let Err(e) = crate::campaign::save_passives(&req.cache_dir, &character) {
            tracing::warn!(error = format!("{e:#}"), "keeping the character's passives");
        }
        anyhow::Ok((chosen, character))
    })?;

    let calc_dir = req.cache_dir.join("pob-import");
    let mut calc = Calc::start(&pob_dir, &calc_dir)?;
    let imported = calc
        .import(&path, &character, req.tree)
        .context("Path of Building's import")?;
    drop(calc);

    // Saved in PoB while we worked: its save wins.
    if std::fs::metadata(&path).and_then(|m| m.modified()).ok() != modified {
        bail!("{} was saved meanwhile; import again", path.display());
    }
    let backup = keep_backup(&calc_dir.join("backups"), &path, &before)?;
    write_replacing(&path, &imported.xml)?;
    Ok(Outcome {
        build: path,
        character: summary.name,
        level: summary.level,
        status: imported.status,
        messages: imported.messages,
        backup,
        numbers: imported.build,
    })
}

/// Keeps the build's old text, the newest [`BACKUPS`] only.
pub(crate) fn keep_backup(dir: &Path, build: &Path, text: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let stem = build
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "build".into());
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let path = dir.join(format!("{stem}-{ms}.xml"));
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
    let mut kept: Vec<_> = std::fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    kept.sort_by_key(|k| std::cmp::Reverse(k.0));
    for (_, old) in kept.into_iter().skip(BACKUPS) {
        let _ = std::fs::remove_file(old);
    }
    Ok(path)
}

/// Writes `text` to `path` whole or not at all: a file beside it, then
/// renamed over it.
pub(crate) fn write_replacing(path: &Path, text: &str) -> Result<()> {
    let dir = path.parent().context("no folder")?;
    let tmp = dir.join(format!(
        ".{}.poe2-pricer.tmp",
        path.file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default()
    ));
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

/// `poe2-pricer pob-import`.
pub fn run(req: &Request, sign_in_first: bool, sign_out_only: bool) -> Result<()> {
    let file = token_file(&req.cache_dir);
    if sign_out_only {
        sign_out(&file)?;
        println!("Signed out.");
        return Ok(());
    }
    if sign_in_first || load_token(&file).is_none() {
        println!("Opening GGG's sign-in page in the browser...");
        let account = sign_in(&req.contact_email, &req.cache_dir, &|url| {
            open::that(url).map_err(Into::into)
        })?;
        println!(
            "Signed in{}.",
            account.map(|a| format!(" as {a}")).unwrap_or_default()
        );
    }
    let out = import(req)?;
    println!(
        "Imported {} (level {}) into {}.",
        out.character,
        out.level,
        out.build.display()
    );
    if !out.status.is_empty() {
        println!("{}", out.status);
    }
    for m in &out.messages {
        println!("{m}");
    }
    if let (Some(stat), Some(dps)) = (&out.numbers.dps_stat, out.numbers.dps) {
        println!(
            "{}: {stat} {}",
            out.numbers.skill.as_deref().unwrap_or("Main skill"),
            pricer_core::pob::dps_number(dps)
        );
    }
    println!("The build as it was: {}", out.backup.display());
    Ok(())
}

/// What the overlay's importer finished.
enum Done {
    SignedIn(Result<Option<String>, String>),
    Imported(Box<Result<Outcome, String>>),
}

/// The overlay's side: a sign-in or an import at a time, each on a thread
/// of its own, and the line the Settings show about it.
pub struct Importer {
    running: Option<std::sync::mpsc::Receiver<Done>>,
    /// When an import was last started (by hand or by itself).
    last_import: Option<Instant>,
    /// The sign-in's account, when signed in (`Some("")`: name unknown).
    pub account: Option<String>,
    /// The sign-in may search the trade site (the Trader); a sign-in kept
    /// from before the app asked for trade may not.
    pub can_trade: bool,
    /// What happened last, for the Settings.
    pub status: String,
}

impl Importer {
    /// Signed in when the cache's sign-in opens (none given: signed out).
    pub fn new(cache_dir: Option<&Path>) -> Importer {
        let token = cache_dir.and_then(|d| load_token(&token_file(d)));
        let can_trade = token.as_ref().is_some_and(Token::can_trade);
        let account = token.map(|t| t.account.unwrap_or_default());
        Importer {
            running: None,
            last_import: None,
            account,
            can_trade,
            status: String::new(),
        }
    }

    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    /// Whether an import by itself is due: signed in, idle, and none for
    /// `minutes` (0: never by itself).
    pub fn due(&self, minutes: u32) -> bool {
        minutes > 0
            && self.account.is_some()
            && !self.busy()
            && self
                .last_import
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(u64::from(minutes) * 60))
    }

    fn spawn(
        &mut self,
        wake: impl Fn() + Send + 'static,
        work: impl FnOnce() -> Done + Send + 'static,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.running = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(work());
            wake();
        });
    }

    /// Signs in (the browser opens GGG's page).
    pub fn sign_in(
        &mut self,
        contact_email: String,
        cache_dir: PathBuf,
        wake: impl Fn() + Send + 'static,
    ) {
        if self.busy() {
            return;
        }
        self.status = "Waiting for the sign-in in the browser...".into();
        self.spawn(wake, move || {
            Done::SignedIn(
                sign_in(&contact_email, &cache_dir, &|url| {
                    open::that(url).map_err(Into::into)
                })
                .map_err(|e| format!("{e:#}")),
            )
        });
    }

    pub fn sign_out(&mut self, cache_dir: &Path) {
        self.status = match sign_out(&token_file(cache_dir)) {
            Ok(()) => {
                self.account = None;
                "Signed out.".into()
            }
            Err(e) => format!("Couldn't sign out: {e:#}"),
        };
    }

    /// Imports the character (by hand, or because it is [`Self::due`]).
    pub fn import(&mut self, req: Request, wake: impl Fn() + Send + 'static) {
        if self.busy() {
            return;
        }
        self.last_import = Some(Instant::now());
        self.status = "Importing the character into Path of Building...".into();
        self.spawn(wake, move || {
            Done::Imported(Box::new(import(&req).map_err(|e| format!("{e:#}"))))
        });
    }

    /// Takes in a finished sign-in or import; true when a build was saved.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.running else {
            return false;
        };
        let done = match rx.try_recv() {
            Ok(done) => done,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.running = None;
                self.status = "The import stopped unexpectedly (see the log).".into();
                return false;
            }
        };
        self.running = None;
        // A sign-in as Err, an import as Ok: one match below.
        let done = match done {
            Done::Imported(import) => Ok(*import),
            Done::SignedIn(sign_in) => Err(sign_in),
        };
        match done {
            Err(Ok(account)) => {
                self.status = format!(
                    "Signed in{}.",
                    account
                        .as_deref()
                        .map(|a| format!(" as {a}"))
                        .unwrap_or_default()
                );
                self.account = Some(account.unwrap_or_default());
                // A new sign-in asks for trade too.
                self.can_trade = true;
                false
            }
            Err(Err(e)) => {
                tracing::warn!(error = %e, "the GGG sign-in");
                self.status = format!("Not signed in: {e}");
                false
            }
            Ok(Ok(out)) => {
                tracing::info!(
                    character = %out.character,
                    build = %out.build.display(),
                    backup = %out.backup.display(),
                    "imported the character into Path of Building"
                );
                let file = out
                    .build
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let mut status = format!(
                    "Imported {} (level {}) into {file} at {}.",
                    out.character,
                    out.level,
                    clock_now()
                );
                for m in &out.messages {
                    status.push(' ');
                    status.push_str(m);
                }
                self.status = status;
                true
            }
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "importing the character into Path of Building");
                if e.contains("not signed in") || e.contains("sign in again") {
                    self.account = None;
                }
                self.status = format!("Import failed: {e}");
                false
            }
        }
    }
}

/// The local time of day, `14:05`.
fn clock_now() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: no arguments; returns a struct by value.
    let t = unsafe { GetLocalTime() };
    format!("{:02}:{:02}", t.wHour, t.wMinute)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(port: u16, line: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(format!("{line}\r\nHost: localhost\r\n\r\n").as_bytes())
            .unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn the_redirect_gives_the_code_and_a_favicon_is_turned_away() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let browser = std::thread::spawn(move || {
            let favicon = ask(port, "GET /favicon.ico HTTP/1.1");
            let page = ask(port, "GET /?code=c0de&state=st HTTP/1.1");
            (favicon, page)
        });
        let code = wait_for_code(&listener, "st", Duration::from_secs(10)).unwrap();
        assert_eq!(code, "c0de");
        let (favicon, page) = browser.join().unwrap();
        assert!(favicon.starts_with("HTTP/1.1 404"), "{favicon}");
        assert!(page.contains("Signed in."), "{page}");
    }

    #[test]
    fn a_refused_sign_in_says_why_in_the_browser_too() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let browser = std::thread::spawn(move || {
            ask(
                port,
                "GET /?error=access_denied&error_description=No%20thanks&state=st HTTP/1.1",
            )
        });
        let err = wait_for_code(&listener, "st", Duration::from_secs(10)).unwrap_err();
        assert_eq!(err.to_string(), "the sign-in was refused: No thanks");
        assert!(browser.join().unwrap().contains("No thanks"));
    }

    #[test]
    fn waiting_ends() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        assert!(wait_for_code(&listener, "st", Duration::from_millis(200)).is_err());
    }

    #[test]
    fn a_build_is_replaced_whole_and_backups_are_capped() {
        let dir = tempfile::tempdir().unwrap();
        let build = dir.path().join("My Build.xml");
        std::fs::write(&build, "old").unwrap();
        write_replacing(&build, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&build).unwrap(), "new");
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            1,
            "no temporary file left"
        );
        let backups = dir.path().join("backups");
        for _ in 0..(BACKUPS + 3) {
            keep_backup(&backups, &build, "old").unwrap();
        }
        assert!(std::fs::read_dir(&backups).unwrap().count() <= BACKUPS);
    }
}
