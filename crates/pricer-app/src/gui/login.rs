//! The login window: a small browser window of the app's own on
//! pathofexile.com, to renew the POESESSID by itself. Ches asked for it on
//! 2026-12-22 ("automate opening a webbrowser to the trade website and
//! grabing the id when it's old"): copying the cookie out of a browser's
//! developer tools each time it lapses is the worst part of Travel to
//! Hideout.
//!
//! The user logs in on GGG's own page, so the app never sees a password
//! (CLAUDE.md rule 7). Once the page shows a logged-in account, the window
//! hands over its POESESSID cookie and closes.
//!
//! Decisions:
//! - **Its own browser profile** (`browser` beside the cache folder), never
//!   the user's Chrome or Edge: reading another browser's cookies is what
//!   password stealers do, and Chrome encrypts them against it. The profile
//!   is kept so a login the site still remembers closes the window by
//!   itself; "Forget" deletes it with the session.
//! - **Its own process** (the hidden `login-window` command, as PoB's helper
//!   is one): the overlay's event loop belongs to eframe, WebView2 pumps
//!   messages of its own while it starts, and a browser that crashes or
//!   hangs mustn't take the overlay with it.
//! - **Nothing automated on the page**: no clicks, no typing, no made-up
//!   user agent (rule 10). A Cloudflare check is the user's to pass.
//! - **Logged in is read off the page** (its log-out link), not off the
//!   cookie: the site gives a POESESSID to visitors who aren't logged in too.
//! - The cookie goes to the overlay through a pipe, which no other program
//!   can read, and is never logged.

use std::io::{BufRead, BufReader, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use pricer_net::live::Session;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId, WindowLevel};
use wry::{WebContext, WebView, WebViewBuilder};

/// The real site. Only a harness run names another ([`STAND_IN_VAR`]).
pub const SITE: &str = "https://www.pathofexile.com";

/// A stand-in site for harness runs, which never open the real one.
const STAND_IN_VAR: &str = "POE2_PRICER_LOGIN_URL";

/// The page opened: the account's own, which sends a visitor who isn't
/// logged in to the login page and back, and one who is straight there.
const START_PAGE: &str = "/my-account";

const COOKIE: &str = "POESESSID";

/// How often the page is asked whether it shows a logged-in account.
const LOOK_EVERY: Duration = Duration::from_millis(700);

/// Whether the page is a logged-in account's: every page of the site has a
/// log-out link then, and none otherwise (nor has a Cloudflare check).
const LOGGED_IN_JS: &str =
    r#"!!document.querySelector('a[href*="logout" i], form[action*="logout" i]')"#;

/// Before the cookie on the helper's standard output, and before a reason.
const FOUND: &str = "session ";
const FAILED: &str = "failed ";

/// The login window's browser profile: beside the cache folder, as the
/// saved session is, so clearing the cache doesn't log the user out.
pub fn profile(cache_dir: &Path) -> PathBuf {
    cache_dir.parent().unwrap_or(cache_dir).join("browser")
}

/// Deletes the browser profile, and the login it remembers. Tried for a
/// second: the browser's processes let go of it a moment after the window
/// closes.
pub fn forget_profile(cache_dir: &Path) -> std::io::Result<()> {
    let dir = profile(cache_dir);
    let mut tries = 0;
    loop {
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if tries >= 5 => return Err(e),
            Err(_) => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

/// How a login window ended.
#[derive(Debug, PartialEq)]
pub enum Ended {
    /// Logged in: the site's session (its `Debug` hides it).
    LoggedIn(Session),
    /// The user closed the window first.
    Closed,
    /// It couldn't be shown, and why.
    Failed(String),
}

/// The overlay's side: the open login window, if there is one.
#[derive(Default)]
pub struct Login {
    open: Option<Running>,
}

struct Running {
    child: Child,
    ended: Receiver<Ended>,
}

impl Login {
    /// Opens the window, unless it's open already. `wake` is called when it
    /// has ended. `harness`: a scripted run, which opens a stand-in's page
    /// out of the way, or nothing.
    pub fn open(
        &mut self,
        cache_dir: &Path,
        harness: bool,
        wake: impl Fn() + Send + 'static,
    ) -> Result<()> {
        if self.open.is_some() {
            return Ok(());
        }
        let stand_in = std::env::var(STAND_IN_VAR).ok();
        let site = match (harness, stand_in) {
            (true, Some(url)) => url,
            (true, None) => bail!("not in a harness run"),
            // Never a stand-in outside a harness run, whatever the
            // environment says: what comes back is saved and sent to GGG.
            (false, _) => SITE.to_owned(),
        };
        let mut command = Command::new(crate::pob_calc::helper_exe()?);
        command
            .arg("login-window")
            .arg("--site")
            .arg(site)
            .arg("--profile")
            .arg(profile(cache_dir))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if harness {
            command.arg("--out-of-the-way");
        }
        {
            use std::os::windows::process::CommandExt;
            // No console flashing up beside the window.
            command.creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
        }
        let mut child = command.spawn().context("starting the login window")?;
        // It ends with the overlay, its browser processes too. Without the
        // job it only outlives us, so that isn't worth failing for.
        if let Err(e) = crate::pob_calc::bind_to_us(&child) {
            tracing::warn!(error = %format!("{e:#}"), "the login window isn't tied to the app");
        }
        // The overlay is in front (the user just pressed something in it),
        // and Windows lets only the program in front pass that on.
        // SAFETY: a plain Win32 call with a process id.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id());
        }
        let out = child.stdout.take().context("no pipe to the login window")?;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            // The first line says it all; the pipe closing without one is
            // the user closing the window.
            let mut line = String::new();
            let read = BufReader::new(out).read_line(&mut line);
            let _ = tx.send(read.map_or(Ended::Closed, |_| ended(&line)));
            wake();
        });
        tracing::info!("the login window is open");
        self.open = Some(Running { child, ended: rx });
        Ok(())
    }

    /// How the window ended, once.
    pub fn poll(&mut self) -> Option<Ended> {
        let ended = match self.open.as_ref()?.ended.try_recv() {
            Ok(ended) => ended,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Ended::Failed("the login window stopped".into()),
        };
        match &ended {
            // Never the session itself.
            Ended::LoggedIn(_) => tracing::info!("the login window: logged in"),
            Ended::Closed => tracing::info!("the login window was closed before logging in"),
            Ended::Failed(e) => tracing::warn!(error = %e, "the login window failed"),
        }
        self.close();
        Some(ended)
    }

    /// Closes the window, if it's open.
    pub fn close(&mut self) {
        if let Some(mut running) = self.open.take() {
            // Usually over already: it says its line, then ends by itself.
            // Given a moment for that, so the browser saves the login in
            // its profile, and off this thread, so nothing freezes.
            std::thread::spawn(move || {
                let started = Instant::now();
                while started.elapsed() < Duration::from_secs(3) {
                    if !matches!(running.child.try_wait(), Ok(None)) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                let _ = running.child.kill();
                let _ = running.child.wait();
            });
        }
    }

    /// Closes the window at once (forgetting: nothing in it is kept).
    pub fn kill(&mut self) {
        if let Some(mut running) = self.open.take() {
            let _ = running.child.kill();
            let _ = running.child.wait();
        }
    }
}

/// Reads the helper's one line.
fn ended(line: &str) -> Ended {
    let line = line.trim_end();
    if let Some(id) = line.strip_prefix(FOUND) {
        return Session::new(id).map_or_else(
            || Ended::Failed("the site's POESESSID isn't letters and digits".into()),
            Ended::LoggedIn,
        );
    }
    match line.strip_prefix(FAILED) {
        Some(why) => Ended::Failed(why.to_owned()),
        None => Ended::Closed,
    }
}

/// Whether `url` is a page of `site` itself: not a login partner's (Steam,
/// Epic), nor one merely starting the same (`https://site.evil.com`).
fn on_site(url: &str, site: &str) -> bool {
    url.strip_prefix(site.trim_end_matches('/'))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
}

/// What the title bar says: the site the page is really on, as this window
/// has no address bar and the user is about to type a password in it.
fn title(url: &str) -> String {
    let origin = url
        .split_once("://")
        .map(|(scheme, rest)| {
            let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
            // `https://name@host`: the host is what's after the @.
            let host = host.rsplit('@').next().unwrap_or(host);
            format!("{scheme}://{host}")
        })
        .unwrap_or_default();
    format!("{origin} - log in for poe2-pricer (closes by itself)")
}

/// The helper: shows the window and prints how it ended on standard output.
pub fn run(site: &str, profile: &Path, out_of_the_way: bool) -> Result<()> {
    // It prints a live session, so never onto a screen.
    if std::io::stdout().is_terminal() {
        bail!("the login window is opened by the overlay (Settings, Log in)");
    }
    if let Err(e) = show(site, profile, out_of_the_way) {
        // One line, as the overlay reads one.
        say(&format!(
            "{FAILED}{}",
            format!("{e:#}").replace(['\r', '\n'], " ")
        ));
    }
    Ok(())
}

fn say(line: &str) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn show(site: &str, profile: &Path, out_of_the_way: bool) -> Result<()> {
    // Part of Windows 11 and of Edge; an old Windows 10 may lack it.
    wry::webview_version()
        .ok()
        .context("it needs Microsoft Edge WebView2 (free, from Microsoft)")?;
    let events = EventLoop::<Look>::with_user_event().build()?;
    let mut window = LoginWindow {
        site: site.trim_end_matches('/').to_owned(),
        context: WebContext::new(Some(profile.to_owned())),
        proxy: events.create_proxy(),
        out_of_the_way,
        next_look: Instant::now(),
        shown: None,
        failed: None,
    };
    events.run_app(&mut window)?;
    window.failed.map_or(Ok(()), Err)
}

/// The page's answer to [`LOGGED_IN_JS`]: whether it's a logged-in one.
struct Look(bool);

struct LoginWindow {
    site: String,
    context: WebContext,
    proxy: EventLoopProxy<Look>,
    out_of_the_way: bool,
    next_look: Instant,
    /// The page before the window it's in: dropped in this order.
    shown: Option<(WebView, Window)>,
    failed: Option<anyhow::Error>,
}

impl LoginWindow {
    fn start(&mut self, events: &ActiveEventLoop) -> Result<(WebView, Window)> {
        let mut look = Window::default_attributes()
            .with_title(title(&self.site))
            .with_inner_size(LogicalSize::new(1000.0, 800.0))
            // Over the game and the overlay's own panel, which is always on
            // top too: behind them it would look as if nothing happened.
            .with_window_level(WindowLevel::AlwaysOnTop);
        if self.out_of_the_way {
            // A harness run on the user's PC: off every screen, and not
            // taking the keyboard from what they're doing.
            look = look
                .with_position(winit::dpi::PhysicalPosition::new(-30000, -30000))
                .with_window_level(WindowLevel::Normal)
                .with_active(false);
        }
        let window = events.create_window(look)?;
        let page = WebViewBuilder::new_with_web_context(&mut self.context)
            .with_url(format!("{}{START_PAGE}", self.site))
            .with_focused(!self.out_of_the_way)
            .build(&window)?;
        if !self.out_of_the_way {
            window.focus_window();
        }
        Ok((page, window))
    }

    /// The site's POESESSID, from the browser (page scripts can't read it).
    fn cookie(&self) -> Result<Option<Session>> {
        let Some((page, _)) = &self.shown else {
            return Ok(None);
        };
        Ok(page
            .cookies_for_url(&self.site)?
            .iter()
            .find(|c| c.name() == COOKIE)
            .and_then(|c| Session::new(c.value())))
    }

    fn fail(&mut self, events: &ActiveEventLoop, e: anyhow::Error) {
        self.failed = Some(e);
        events.exit();
    }
}

impl ApplicationHandler<Look> for LoginWindow {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.shown.is_none() {
            match self.start(events) {
                Ok(shown) => self.shown = Some(shown),
                Err(e) => self.fail(events, e),
            }
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        // The page fills the window and follows its size by itself.
        if matches!(event, WindowEvent::CloseRequested) {
            events.exit();
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self.next_look <= Instant::now() {
            self.next_look = Instant::now() + LOOK_EVERY;
            if let Some((page, window)) = &self.shown {
                let url = page.url().unwrap_or_default();
                window.set_title(&title(&url));
                // Only the site's own pages are asked: another's word on
                // being logged in means nothing.
                if on_site(&url, &self.site) {
                    let proxy = self.proxy.clone();
                    // The answer comes back as an event rather than being
                    // used here: reading cookies inside one of WebView2's
                    // own callbacks deadlocks.
                    let _ = page.evaluate_script_with_callback(LOGGED_IN_JS, move |answer| {
                        let _ = proxy.send_event(Look(answer == "true"));
                    });
                }
            }
        }
        events.set_control_flow(ControlFlow::WaitUntil(self.next_look));
    }

    fn user_event(&mut self, events: &ActiveEventLoop, Look(logged_in): Look) {
        if !logged_in || events.exiting() {
            return;
        }
        match self.cookie() {
            Ok(Some(session)) => {
                say(&format!("{FOUND}{}", session.expose()));
                events.exit();
            }
            // Not set yet: looked for again at the next look.
            Ok(None) => {}
            Err(e) => self.fail(events, e.context("reading the site's cookie")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helpers_line_is_read() {
        assert_eq!(
            ended("session 0123abcd\r\n"),
            Ended::LoggedIn(Session::new("0123abcd").unwrap())
        );
        assert_eq!(ended(""), Ended::Closed);
        assert_eq!(
            ended("failed no WebView2\n"),
            Ended::Failed("no WebView2".into())
        );
        assert!(matches!(ended("session a b;c\n"), Ended::Failed(_)));
    }

    #[test]
    fn only_the_sites_own_pages_count() {
        assert!(on_site("https://www.pathofexile.com/my-account", SITE));
        assert!(on_site("https://www.pathofexile.com", SITE));
        assert!(!on_site("https://www.pathofexile.com.evil.com/", SITE));
        assert!(!on_site("https://www.pathofexile.com@evil.com/", SITE));
        assert!(!on_site("https://steamcommunity.com/openid/login", SITE));
        assert!(!on_site("http://www.pathofexile.com/", SITE));
    }

    #[test]
    fn the_title_names_the_site_really_shown() {
        assert!(
            title("https://steamcommunity.com/openid?x=1")
                .starts_with("https://steamcommunity.com -")
        );
        assert!(title("https://www.pathofexile.com@evil.com/").starts_with("https://evil.com -"));
    }

    #[test]
    fn the_profile_sits_beside_the_cache_and_is_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        assert_eq!(profile(&cache), dir.path().join("browser"));
        forget_profile(&cache).unwrap();
        std::fs::create_dir_all(profile(&cache).join("EBWebView")).unwrap();
        forget_profile(&cache).unwrap();
        assert!(!profile(&cache).exists());
    }
}
