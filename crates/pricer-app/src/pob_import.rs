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
//! sign-in, an import (by hand, or every `pob_import_minutes` in the game).

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use pricer_core::account::{self, Token};
use pricer_net::account::{AccountClient, SignIn, character_hash};
use pricer_net::trade::Bearer;

use crate::pob;
use crate::pob_calc::files::{keep_backup, write_replacing};
use crate::pob_calc::{Calc, resolve};

/// Where the sign-in lives: beside the cache folder (like `session.dat`).
/// A sign-in to stand-ins (`POE2_PRICER_POE_WWW_URL` / `_API_URL`) is kept
/// apart, in `account-stand-in.dat`: with the real one's file the stand-in
/// would be sent the real OAuth token, which goes only to GGG (rule 7;
/// audit 2026-12-18, the trade side's `is_real` guard had no twin here).
pub fn token_file(cache_dir: &Path) -> PathBuf {
    let (www, api) = servers();
    token_file_for(cache_dir, &www, &api)
}

/// [`token_file`] for these servers.
fn token_file_for(cache_dir: &Path, www: &str, api: &str) -> PathBuf {
    let real = |url: &str, real: &str| url.trim_end_matches('/') == real.trim_end_matches('/');
    let name = if real(www, account::WWW_URL) && real(api, account::API_URL) {
        "account.dat"
    } else {
        "account-stand-in.dat"
    };
    cache_dir.parent().unwrap_or(cache_dir).join(name)
}

/// GGG's website and API, or the stand-ins named instead.
fn servers() -> (String, String) {
    let var = |name: &str, default: &str| {
        std::env::var(name)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| default.to_owned())
    };
    (
        var("POE2_PRICER_POE_WWW_URL", account::WWW_URL),
        var("POE2_PRICER_POE_API_URL", account::API_URL),
    )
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
    // Renamed into place: a half-written one would read as signed out.
    crate::config_file::write_atomically(path, &sealed)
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
/// The token it is given comes from [`token_file`], which keeps a
/// stand-in's sign-in apart from the real one.
pub fn client(contact_email: &str) -> Result<AccountClient> {
    let (www, api) = servers();
    Ok(AccountClient::new(contact_email, &www, &api)?)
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
        .context("ports 49082 to 49084 are all in use")?;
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
    // A request that isn't the sign-in's (no state, or another one: a
    // page poking at the port, an old tab reloaded) is told so and the
    // wait goes on; only the sign-in's own answer ends it. (Audit: any
    // `GET /?` ended the sign-in with an error.)
    if matches!(result, Err(account::AccountError::StateMismatch)) {
        let _ = stream.write_all(
            b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return None;
    }
    let text = match &result {
        Ok(_) => "Signed in. poe2-pricer can now import your character and search the trade site for the Trader; you can close this tab.".to_owned(),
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
    // One at a time: a refresh token works once, so when an import, the
    // campaign tracker and a Trader search came due together on an ended
    // sign-in, each sent it, and all but the first were refused (GGG may
    // take a second use as a stolen token and end the sign-in). The ones
    // after the first read the token it saved.
    static RENEWING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _renewing = RENEWING.lock().await;
    let saved = load_token(file).context(
        "not signed in to GGG: sign in under Settings > Character import (or `poe2-pricer pob-import --sign-in`)",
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

/// The signed-in account's name (`Name#1234`), as GGG gave it with the
/// sign-in; none when signed out. For the shop helper: only the name leaves
/// the sign-in, never the token.
pub fn account_name(cache_dir: &Path) -> Option<String> {
    load_token(&token_file(cache_dir))?
        .account
        .filter(|name| !name.trim().is_empty())
}

/// Whether a sign-in is kept.
pub fn signed_in(cache_dir: &Path) -> bool {
    token_file(cache_dir).exists()
}

/// What an import is asked to do.
pub struct Request {
    pub contact_email: String,
    pub cache_dir: PathBuf,
    /// [`pob::place`]: empty but in tests and the harness.
    pub pob_build: String,
    /// A character named by hand (`pob-import --character`); empty (the
    /// overlay, always): the one playing.
    pub character: String,
    /// A build file named by hand (`--file`).
    pub file: Option<PathBuf>,
    /// The character the game's log says is playing: imported (unless
    /// `character` names one) into their own build, made when they have
    /// none.
    pub playing: Option<String>,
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
    /// The build as it was, kept (none for a new build).
    pub backup: Option<PathBuf>,
    /// PoB's numbers for the build as imported.
    pub numbers: pricer_core::pob::CalcBuild,
}

/// Where the import goes: a build file as it was (its text and modified
/// time), or a new file for a character's first build.
enum Target {
    Existing {
        path: PathBuf,
        before: String,
        modified: Option<std::time::SystemTime>,
    },
    New(PathBuf),
}

impl Target {
    fn existing(path: PathBuf) -> Result<Target> {
        let before = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        Ok(Target::Existing {
            path,
            before,
            modified,
        })
    }

    fn path(&self) -> &Path {
        match self {
            Target::Existing { path, .. } | Target::New(path) => path,
        }
    }
}

/// Imports the character into their build and saves it: the character
/// named, else the one playing, else the one the build was imported from,
/// else the one last played. Their own build (imported from them before)
/// is the one written; a character with none gets a new build, so another
/// character's build is never written over. A build file named (`file`),
/// or one never imported into, takes the import as before.
pub fn import(req: &Request) -> Result<Outcome> {
    let mut watched = pob::Watched::default();
    watched.playing.clone_from(&req.playing);
    // The build in use (for its character, when none is named or playing).
    let in_use = match &req.file {
        Some(f) => Some(f.clone()),
        None => {
            watched.current(&req.pob_build);
            watched.path().map(Path::to_owned)
        }
    };
    let in_use_build = in_use
        .as_deref()
        .map(|p| {
            let text =
                std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
            pricer_core::pob::read(&text).with_context(|| p.display().to_string())
        })
        .transpose()?;
    let pob_dir = resolve(&req.cache_dir)?;

    let client = client(&req.contact_email)?;
    let file = token_file(&req.cache_dir);
    let wanted = if req.character.trim().is_empty() {
        req.playing.clone().unwrap_or_default()
    } else {
        req.character.clone()
    };
    let (summary, character) = runtime()?.block_on(async {
        let token = token(&client, &file).await?;
        let list = client.characters(&token).await?;
        // Who the player is, for the campaign tracker.
        if let Err(e) = crate::campaign::save_account(&req.cache_dir, &list) {
            tracing::warn!(error = format!("{e:#}"), "keeping the account's characters");
        }
        let hash = in_use_build
            .as_ref()
            .and_then(|b| b.character_hash.as_deref());
        // The character playing, by the log's name, may be one the account
        // doesn't list (another account): then as without it.
        let chosen = match account::choose(&list, &wanted, hash, character_hash) {
            Err(account::AccountError::NoSuchCharacter(_)) if req.character.trim().is_empty() => {
                account::choose(&list, "", hash, character_hash)
            }
            other => other,
        }?
        .clone();
        let character = client.character(&token, &chosen.name).await?;
        // The campaign bonuses it has used, for the campaign tracker, and
        // its experience, for the Road to 100.
        if let Err(e) = crate::campaign::save_character(&req.cache_dir, &character) {
            tracing::warn!(
                error = format!("{e:#}"),
                "keeping the character's passives and experience"
            );
        }
        anyhow::Ok((chosen, character))
    })?;

    let target = target(
        req,
        &mut watched,
        in_use,
        in_use_build.as_ref(),
        &summary.name,
    )?;
    let calc_dir = req.cache_dir.join("pob-import");
    let mut calc = Calc::start(&pob_dir, &calc_dir)?;
    let imported = match &target {
        Target::Existing { path, .. } => calc.import(path, &character, req.tree),
        Target::New(path) => {
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| summary.name.clone());
            calc.import_new(&name, &character, req.tree)
        }
    }
    .context("the import")?;
    drop(calc);

    // For the optimizer to fill the empty ones, and for what the gems left
    // out need. Before the build is saved: the overlay loads it again as
    // soon as it changes, and would load it with the last import's. The
    // build doesn't depend on it, so a failure only leaves them unknown.
    let sockets = account::gem_sockets(&character, &imported.skipped);
    if let Err(e) = crate::gem_sockets::keep(&req.cache_dir, target.path(), sockets) {
        tracing::warn!(error = format!("{e:#}"), "keeping the skill gems' sockets");
    }
    let backup = match &target {
        Target::Existing {
            path,
            before,
            modified,
        } => {
            // Saved in PoB while we worked: its save wins.
            if std::fs::metadata(path).and_then(|m| m.modified()).ok() != *modified {
                bail!("{} was saved meanwhile; import again", path.display());
            }
            let backup = keep_backup(&calc_dir.join("backups"), path, before)?;
            write_replacing(path, &imported.xml)?;
            Some(backup)
        }
        Target::New(path) => {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)
                    .with_context(|| format!("creating {}", dir.display()))?;
            }
            // Made by someone else meanwhile: never written over.
            if path.exists() {
                bail!("{} appeared meanwhile; import again", path.display());
            }
            write_replacing(path, &imported.xml)?;
            tracing::info!(build = %path.display(), character = %summary.name, "made a build for the character");
            None
        }
    };
    // The build history. A build that couldn't be kept there is no reason
    // to say the import failed: the character is imported.
    match crate::build_history::record(&req.cache_dir, &summary.name, &imported.xml, now_unix()) {
        Ok(true) => tracing::info!(character = %summary.name, "kept in the build history"),
        Ok(false) => {}
        Err(e) => tracing::warn!(error = format!("{e:#}"), "keeping the build history"),
    }
    Ok(Outcome {
        build: target.path().to_owned(),
        character: summary.name,
        level: summary.level,
        status: imported.status,
        messages: imported.messages,
        backup,
        numbers: imported.build,
    })
}

/// The build the character `name`'s import goes into (see [`import`]).
fn target(
    req: &Request,
    watched: &mut pob::Watched,
    in_use: Option<PathBuf>,
    in_use_build: Option<&pricer_core::pob::Build>,
    name: &str,
) -> Result<Target> {
    let hash = pricer_net::account::character_hash(name);
    let imported_from = in_use_build.and_then(|b| b.character_hash.as_deref());
    // A file named by hand, or the build in use when it is theirs; or one
    // never imported into that the setting names, or that wears nothing
    // (an empty build made for the import). Someone else's build that
    // happens to be newest is never written over.
    if let Some(path) = in_use {
        let named = Path::new(req.pob_build.trim()) == path;
        let empty = in_use_build.is_some_and(|b| b.equipped().is_empty());
        let take = match imported_from {
            Some(h) => h.eq_ignore_ascii_case(&hash),
            None => named || empty,
        };
        if req.file.is_some() || take {
            return Target::existing(path);
        }
    }
    if let Some((path, _)) = watched.theirs(&req.pob_build, name) {
        return Target::existing(path);
    }
    let folder = pob::builds_folder(&req.pob_build).context("no folder for builds")?;
    Ok(Target::New(pob::new_build_path(&folder, name)))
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
    match &out.backup {
        Some(b) => println!("The build as it was: {}", b.display()),
        None => println!("A new build for {}.", out.character),
    }
    Ok(())
}

/// How long after a look that found an import due, but having to wait, the
/// overlay looks again: soon enough to follow the game being started or a
/// panel closed, and next to nothing to do.
pub const LOOK_EVERY: Duration = Duration::from_secs(60);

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
    /// When [`Self::look`] last said to look whether an import is due.
    last_look: Option<Instant>,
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
            last_look: None,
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

    /// How long until the overlay should look by itself whether an import
    /// is due; zero: now (and it is taken as looked). None: no clock is
    /// needed, as imports are by hand only, nobody is signed in, or one is
    /// running (its end draws a frame, which asks again).
    ///
    /// It exists because the overlay draws no frames while nothing is on
    /// screen. Imports used to be looked for only on a price check, so
    /// gear put on and played for half an hour without one never reached
    /// the build (Ches, 2026-12-25), though Settings say "every 15
    /// minutes". A look may find the import has to wait (a plan on the
    /// build, a price panel open, the game closed): the next is then
    /// [`LOOK_EVERY`] later, not on every frame.
    pub fn look(&mut self, minutes: u32, now: Instant) -> Option<Duration> {
        if minutes == 0 || self.account.is_none() || self.busy() {
            return None;
        }
        let left = |since: Option<Instant>, every: Duration| {
            since.map_or(Duration::ZERO, |t| {
                every.saturating_sub(now.saturating_duration_since(t))
            })
        };
        let every = Duration::from_secs(u64::from(minutes) * 60);
        let wait = left(self.last_import, every).max(left(self.last_look, LOOK_EVERY));
        if wait.is_zero() {
            self.last_look = Some(now);
        }
        Some(wait)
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
        self.status = "Importing the character...".into();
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
                    backup = ?out.backup,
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

    /// Audit (2026-12-26): two asks on an ended sign-in renewed it once
    /// each with the same refresh token, which GGG takes only once.
    #[test]
    fn two_asks_at_once_renew_the_sign_in_once() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        runtime().unwrap().block_on(async {
            // A server of its own, not a pooled one: a block on an address
            // is kept for the whole process.
            let server = MockServer::builder().start().await;
            Mock::given(method("POST"))
                .respond_with(
                    ResponseTemplate::new(200)
                        // Long enough for the second to ask meanwhile.
                        .set_delay(std::time::Duration::from_millis(300))
                        .set_body_json(serde_json::json!({
                            "access_token": "new",
                            "refresh_token": "next",
                            "expires_in": 3600,
                            "token_type": "bearer",
                            "scope": "account:characters",
                        })),
                )
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("account.dat");
            let ended = Token {
                access_token: "old".into(),
                refresh_token: Some("once".into()),
                expires_at: 1,
                account: None,
                scope: None,
            };
            save_token(&file, &ended).unwrap();
            let client =
                AccountClient::new("test@example.com", &server.uri(), &server.uri()).unwrap();
            let (a, b) = tokio::join!(token(&client, &file), token(&client, &file));
            assert_eq!(a.unwrap().access_token, "new");
            assert_eq!(b.unwrap().access_token, "new");
            server.verify().await;
        });
    }

    /// Audit (2026-12-18): the stand-in URLs were sent the real sign-in
    /// (account.dat). A stand-in's sign-in is a file of its own.
    #[test]
    fn a_stand_in_never_gets_the_real_sign_in() {
        let cache = Path::new("C:/x/cache");
        let real = token_file_for(cache, account::WWW_URL, account::API_URL);
        assert!(real.ends_with("account.dat"));
        let stand_in = token_file_for(cache, "http://127.0.0.1:9", account::API_URL);
        assert_ne!(stand_in, real);
        assert_ne!(
            token_file_for(cache, account::WWW_URL, "http://127.0.0.1:9/"),
            real
        );
        // A trailing slash is still the real site.
        assert_eq!(
            token_file_for(cache, "https://www.pathofexile.com/", account::API_URL),
            real
        );
    }

    /// Ches, 2026-12-25: new gear wasn't in the build half an hour later, as
    /// only a price check looked whether an import was due. The clock says
    /// when to look with nothing else going on.
    #[test]
    fn an_import_comes_due_with_no_price_check() {
        let start = Instant::now();
        let min = |m: u64| Duration::from_secs(m * 60);
        let mut importer = Importer::new(None);
        // Signed out: never.
        assert_eq!(importer.look(15, start), None);
        importer.account = Some(String::new());
        // By hand only: never.
        assert_eq!(importer.look(0, start), None);

        importer.last_import = Some(start);
        assert_eq!(importer.look(15, start), Some(min(15)));
        assert_eq!(importer.look(15, start + min(10)), Some(min(5)));
        // Due: look now. Nothing imported (it had to wait): a minute on,
        // not on every frame till then.
        assert_eq!(importer.look(15, start + min(15)), Some(Duration::ZERO));
        assert_eq!(importer.look(15, start + min(15)), Some(LOOK_EVERY));
        assert_eq!(importer.look(15, start + min(16)), Some(Duration::ZERO));
        // Imported (here or by a price check): the whole wait again.
        importer.last_import = Some(start + min(16));
        assert_eq!(importer.look(15, start + min(17)), Some(min(14)));

        // One running: its end asks again.
        let (_tx, rx) = std::sync::mpsc::channel();
        importer.running = Some(rx);
        assert_eq!(importer.look(15, start + min(60)), None);
    }

    #[test]
    fn each_character_s_import_goes_into_their_own_build() {
        let dir = tempfile::tempdir().unwrap();
        let fixture = include_str!("../../../fixtures/pob/build.xml");
        let of = |name: &str| {
            fixture.replace(
                "<Import exportParty=\"false\"/>",
                &format!(
                    "<Import exportParty=\"false\" lastCharacterHash=\"{}\"/>",
                    pricer_net::account::character_hash(name)
                ),
            )
        };
        let a = dir.path().join("A build.xml");
        std::fs::write(&a, of("Alpha")).unwrap();
        let folder = dir.path().to_string_lossy().into_owned();
        let req = |file: Option<PathBuf>| Request {
            contact_email: String::new(),
            cache_dir: dir.path().join("cache"),
            pob_build: folder.clone(),
            character: String::new(),
            file,
            playing: None,
            tree: true,
        };
        let read = |p: &Path| pricer_core::pob::read(&std::fs::read_to_string(p).unwrap()).unwrap();
        let mut w = pob::Watched::default();
        let pick = |w: &mut pob::Watched, r: &Request, in_use: Option<&Path>, name: &str| {
            let build = in_use.map(read);
            target(r, w, in_use.map(Path::to_owned), build.as_ref(), name)
                .unwrap()
                .path()
                .to_owned()
        };
        // Alpha's import: Alpha's build.
        assert_eq!(pick(&mut w, &req(None), Some(&a), "Alpha"), a);
        // Beta, playing with Alpha's build in use: a new build, never Alpha's.
        let beta = dir.path().join("Beta.xml");
        let t = target(&req(None), &mut w, Some(a.clone()), Some(&read(&a)), "Beta").unwrap();
        assert!(matches!(t, Target::New(ref p) if *p == beta));
        // Once Beta has one, it's theirs.
        std::fs::write(&beta, of("Beta")).unwrap();
        assert_eq!(pick(&mut w, &req(None), Some(&a), "Beta"), beta);
        // A file named by hand takes the import whoever it was from.
        assert_eq!(pick(&mut w, &req(Some(a.clone())), Some(&a), "Beta"), a);
        // A build never imported into: taken when it wears nothing, not
        // when it is someone's build that happens to be newest.
        let empty = dir.path().join("Empty.xml");
        std::fs::write(
            &empty,
            "<PathOfBuilding2><Build level=\"1\"/></PathOfBuilding2>",
        )
        .unwrap();
        assert_eq!(pick(&mut w, &req(None), Some(&empty), "Gamma"), empty);
        let guide = dir.path().join("Guide.xml");
        std::fs::write(&guide, fixture).unwrap();
        assert_eq!(
            pick(&mut w, &req(None), Some(&guide), "Gamma"),
            dir.path().join("Gamma.xml")
        );
    }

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
}
