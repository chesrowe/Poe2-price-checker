//! "Travel to Hideout" buttons: one by each instant-buyout listing the app
//! shows (a price check's, the Trader's, the build optimizer's), pressing
//! the trade site's own button for it (`pricer_core::hideout`). The site
//! sends the character in the running game to the seller's hideout, where
//! the item is bought; the app sends the game nothing (rule 1).
//!
//! One [`Travels`] serves every window, so a listing shows the same state
//! wherever it appears, and the app has one place to take the presses from.
//! It is kept in egui's context ([`shared`]) rather than handed down: the
//! price panel, the Trader and the optimizer draw their listings deep in
//! their own code, and each only needs "a button for this listing".
//!
//! It needs the user's POESESSID (Settings), which Ches allowed for this on
//! 2026-12-19, and again on 2026-12-22 told of the risk to the account
//! (CLAUDE.md rule 7). Without one, or once the site stops taking it, a
//! press opens the login window instead (`super::login`), which picks up a
//! new one; travelling itself then takes a press of its own, so nothing is
//! ever sent that the user didn't just press for.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::hideout::Outcome;
use pricer_core::trade::FetchResult;

const GOOD: Color32 = Color32::from_rgb(120, 200, 120);
const BAD: Color32 = Color32::from_rgb(220, 110, 100);
const ASK: Color32 = Color32::from_rgb(232, 196, 104);

/// How long "travelling" stands in the button's place. Long enough to be
/// read through the loading screen; then the button is back, because the
/// same listing may be travelled to again (left the hideout to fetch the
/// currency, say) and nothing but restarting the app would clear it.
const DONE_SHOWN: Duration = Duration::from_secs(20);

/// How long an ended login's result is said under the listings.
const LOGIN_SHOWN: Duration = Duration::from_secs(60);

/// Where one listing's travel stands.
#[derive(Debug, Clone, PartialEq)]
enum Status {
    /// Sent: the site is being asked (a search, a fetch and the press).
    Sending,
    /// The site sent the character, then (shown for [`DONE_SHOWN`]).
    Done(Instant),
    /// The site didn't on the first press: the listing is in demand. The
    /// button asks "Travel anyway?", as the site's page does.
    InDemand,
    /// The site didn't take the session. Apart from [`Status::Failed`], so
    /// a new session can clear it: nothing was wrong with the listing.
    SessionOver,
    /// Why it didn't happen.
    Failed(String),
}

/// Where the login window stands, as the buttons and notes say it.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum LoginState {
    #[default]
    None,
    /// The window is open: the user logs in there.
    Open,
    /// It brought a new session: press Travel again.
    Renewed,
    /// It didn't, and why.
    Failed(String),
}

/// A press to send: the listing, and whether it's the second press of one
/// in demand (`continue`).
#[derive(Debug, Clone, PartialEq)]
pub struct Press {
    pub result: Box<FetchResult>,
    pub anyway: bool,
}

/// Every listing's travel, by the trade site's listing id.
#[derive(Default)]
pub struct Travels {
    by_id: HashMap<String, Status>,
    /// Presses made this frame, for the app to send.
    presses: Vec<Press>,
    /// Whether a POESESSID is saved (set by the app each frame).
    pub session_saved: bool,
    login: LoginState,
    /// When `login` changed: a result is said for [`LOGIN_SHOWN`] only.
    login_at: Option<Instant>,
    /// A press, or an answer, that needs the login window: for the app to
    /// open ([`Travels::take_login_ask`]).
    login_asked: bool,
}

impl Travels {
    /// The button for `result`, drawn only on an instant buyout (the site
    /// offers it on nothing else), with what came of the last press beside
    /// it. Small, to sit in a listing's row.
    ///
    /// `label` is what the button says before it's pressed: "Travel" in a
    /// crowded row, "Travel to hideout" where there is room.
    pub fn button(&mut self, ui: &mut Ui, result: &FetchResult, label: &str) {
        if !pricer_core::hideout::can_travel(result) {
            return;
        }
        let status = self.by_id.get(&result.id).cloned().filter(|s| match s {
            Status::Done(at) => at.elapsed() < DONE_SHOWN,
            _ => true,
        });
        match status {
            Some(Status::Sending) => {
                ui.add(egui::Spinner::new().size(12.0))
                    .on_hover_text("Asking the trade site to send you to the seller's hideout...");
            }
            Some(Status::Done(at)) => {
                // Drawn again when the button is due back: egui draws only
                // on input otherwise.
                ui.ctx()
                    .request_repaint_after(DONE_SHOWN.saturating_sub(at.elapsed()));
                ui.label(RichText::new("✓ travelling").small().color(GOOD))
                    .on_hover_text(
                        "The trade site is sending your character to the seller's hideout: \
                         buy the item from their shop there.",
                    );
            }
            Some(Status::InDemand) => {
                if ui
                    .small_button(RichText::new("Travel anyway?").color(ASK))
                    .on_hover_text(
                        "The trade site says this item is in demand: others may be on their \
                         way. Press again to travel anyway (as the site's own page asks).",
                    )
                    .clicked()
                {
                    self.press(result, true);
                }
            }
            // Being logged in again: the window is where to look.
            Some(Status::SessionOver) if self.login == LoginState::Open => {
                ui.add(egui::Spinner::new().size(12.0))
                    .on_hover_text("Log in to pathofexile.com in the window that opened.");
            }
            Some(Status::SessionOver) => {
                if ui
                    .small_button(RichText::new("Travel ✗").color(BAD))
                    .on_hover_text(format!("{SESSION_OVER}\nPress to try again."))
                    .clicked()
                {
                    self.press(result, false);
                }
            }
            Some(Status::Failed(why)) => {
                // Pressing again is the user's own new press, never a retry
                // by the app (rule 4).
                if ui
                    .small_button(RichText::new("Travel ✗").color(BAD))
                    .on_hover_text(format!("{why}\nPress to try again."))
                    .clicked()
                {
                    self.press(result, false);
                }
            }
            None => {
                let hint = if self.session_saved {
                    "Travel to the seller's hideout, as the trade site's \"Travel to \
                     Hideout\" does: the game must be running, signed in to the same \
                     account. Buy the item from their shop there."
                } else {
                    "Travel to the seller's hideout needs you logged in to pathofexile.com: \
                     press to log in, in a window that opens."
                };
                if ui.small_button(label).on_hover_text(hint).clicked() {
                    self.press(result, false);
                }
            }
        }
    }

    /// Why the last press of any shown listing failed, as a line under the
    /// list (the ✗'s tooltip says it too, but a tooltip is easy to miss).
    /// The login window's state comes first: it holds for every listing.
    pub fn note<'a>(&self, ui: &mut Ui, shown: impl IntoIterator<Item = &'a str>) {
        // An ended login's result goes after a while: it stands under every
        // list of listings, and would otherwise stay until a next press.
        let left = LOGIN_SHOWN.saturating_sub(self.login_at.map_or(LOGIN_SHOWN, |t| t.elapsed()));
        let over = self.login != LoginState::Open && left.is_zero();
        if self.login != LoginState::None && !over {
            ui.ctx().request_repaint_after(left);
        }
        let login = match &self.login {
            _ if over => None,
            LoginState::None => None,
            LoginState::Open => Some((
                "log in to pathofexile.com in the window that opened. It closes by itself."
                    .to_owned(),
                ASK,
            )),
            LoginState::Renewed => Some(("logged in. Press Travel again.".to_owned(), GOOD)),
            LoginState::Failed(why) => Some((why.clone(), BAD)),
        };
        if let Some((text, color)) = login {
            let text = RichText::new(format!("Travel to Hideout: {text}"));
            ui.add(egui::Label::new(text.small().color(color)).wrap());
            return;
        }
        for id in shown {
            if let Some(Status::Failed(why)) = self.by_id.get(id) {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("Travel to Hideout: {why}"))
                            .small()
                            .color(BAD),
                    )
                    .wrap(),
                );
                return;
            }
        }
    }

    fn press(&mut self, result: &FetchResult, anyway: bool) {
        // One press at a time per listing: a double-click sends one.
        if self.by_id.get(&result.id) == Some(&Status::Sending) {
            return;
        }
        // No session to send it with: the press is for the login window.
        if !self.session_saved {
            self.login_asked = true;
            return;
        }
        // What the login window did is old news once Travel is pressed; an
        // open one stays said, as it stays open.
        if self.login != LoginState::Open {
            self.login = LoginState::None;
        }
        self.by_id.insert(result.id.clone(), Status::Sending);
        self.presses.push(Press {
            result: Box::new(result.clone()),
            anyway,
        });
    }

    /// The presses made since the last call, for the app to send.
    pub fn take_presses(&mut self) -> Vec<Press> {
        std::mem::take(&mut self.presses)
    }

    /// Whether the login window is wanted since the last call.
    pub fn take_login_ask(&mut self) -> bool {
        std::mem::take(&mut self.login_asked)
    }

    /// Where the login window stands now. A new session clears what the old
    /// one failed at, so those buttons say "Travel" again.
    pub fn set_login(&mut self, login: LoginState) {
        if login == LoginState::Renewed {
            self.by_id.retain(|_, s| *s != Status::SessionOver);
        }
        self.login = login;
        self.login_at = Some(Instant::now());
    }

    /// What the site made of listing `id`'s press.
    pub fn answered(&mut self, id: &str, result: Result<Outcome, String>) {
        let status = match result {
            Ok(Outcome::Done) => Status::Done(Instant::now()),
            Ok(Outcome::InDemand) => Status::InDemand,
            Ok(Outcome::Gone) => Status::Failed(
                "the trade site no longer has this listing as it was (sold, repriced or taken \
                 down): search again"
                    .into(),
            ),
            // The site gives no reason, only a listing without its token,
            // as anyone not logged in gets it.
            Ok(Outcome::NoToken) => {
                self.login_asked = true;
                Status::SessionOver
            }
            Err(why) => Status::Failed(why),
        };
        self.by_id.insert(id.to_owned(), status);
    }

    /// For the harness's `state` dump: where the login window stands.
    pub fn login_state(&self) -> String {
        match &self.login {
            LoginState::None => "none".into(),
            LoginState::Open => "open".into(),
            LoginState::Renewed => "renewed".into(),
            LoginState::Failed(why) => format!("failed: {why}"),
        }
    }

    /// For the harness's `state` dump: each listing's travel, by id.
    pub fn state(&self) -> serde_json::Value {
        self.by_id
            .iter()
            .map(|(id, s)| {
                let s = match s {
                    Status::Sending => "sending".to_owned(),
                    Status::Done(_) => "done".to_owned(),
                    Status::InDemand => "in demand".to_owned(),
                    Status::SessionOver => "session over".to_owned(),
                    Status::Failed(why) => format!("failed: {why}"),
                };
                (id.clone(), serde_json::Value::String(s))
            })
            .collect::<serde_json::Map<_, _>>()
            .into()
    }
}

/// Said of a listing the site didn't let the user travel to for want of a
/// login. "Probably": the site gives no reason.
const SESSION_OVER: &str = "The listing is still there, but the trade site didn't let you travel: \
                            your login has probably expired.";

/// The one [`Travels`] every window's buttons share, kept in `ctx`.
pub fn shared(ctx: &egui::Context) -> Arc<Mutex<Travels>> {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Arc<Mutex<Travels>>>(egui::Id::unique("travel to hideout"))
            .clone()
    })
}

/// Whether `result`'s button travels at once: an instant buyout, with a
/// POESESSID saved (without one a press opens the login window). The Trader shows it in place of "Open" then.
pub fn ready(ctx: &egui::Context, result: &FetchResult) -> bool {
    pricer_core::hideout::can_travel(result)
        && shared(ctx)
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .session_saved
}

/// [`Travels::button`] on the shared state: the button for `result`.
pub fn button(ui: &mut Ui, result: &FetchResult, label: &str) {
    let travels = shared(ui.ctx());
    let mut travels = travels.lock().unwrap_or_else(PoisonError::into_inner);
    travels.button(ui, result, label);
}

/// [`Travels::note`] on the shared state.
pub fn note<'a>(ui: &mut Ui, shown: impl IntoIterator<Item = &'a str>) {
    let travels = shared(ui.ctx());
    let travels = travels.lock().unwrap_or_else(PoisonError::into_inner);
    travels.note(ui, shown);
}

/// What came of a press, as the buttons take it. A session refused outright
/// is the same to the user as one the site gave no token for: log in again.
pub fn outcome(result: Result<Outcome, pricer_net::NetError>) -> Result<Outcome, String> {
    use pricer_net::NetError;
    match result {
        Err(NetError::Api { code: 8, .. } | NetError::Status { status: 401, .. }) => {
            Ok(Outcome::NoToken)
        }
        other => other.map_err(|e| e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instant(id: &str) -> FetchResult {
        serde_json::from_value(serde_json::json!({
            "id": id, "listing": {"fee": 1}, "item": {}
        }))
        .unwrap()
    }

    #[test]
    fn a_double_press_sends_once() {
        let mut t = Travels {
            session_saved: true,
            ..Travels::default()
        };
        t.press(&instant("a"), false);
        t.press(&instant("a"), false);
        assert_eq!(t.take_presses().len(), 1);
        assert_eq!(t.state()["a"], "sending");
    }

    #[test]
    fn in_demand_asks_and_the_second_press_says_anyway() {
        let mut t = Travels {
            session_saved: true,
            ..Travels::default()
        };
        t.press(&instant("a"), false);
        t.take_presses();
        t.answered("a", Ok(Outcome::InDemand));
        assert_eq!(t.state()["a"], "in demand");
        t.press(&instant("a"), true);
        let presses = t.take_presses();
        assert_eq!(presses.len(), 1);
        assert!(presses[0].anyway);
    }

    #[test]
    fn a_gone_listing_says_to_search_again() {
        let mut t = Travels::default();
        t.answered("a", Ok(Outcome::Gone));
        assert!(
            t.state()["a"].as_str().unwrap().contains("search again"),
            "{}",
            t.state()
        );
    }

    #[test]
    fn a_missing_token_asks_for_a_login_and_a_new_session_clears_it() {
        let mut t = Travels {
            session_saved: true,
            ..Travels::default()
        };
        t.answered("a", Ok(Outcome::NoToken));
        t.answered("b", Ok(Outcome::Gone));
        assert_eq!(t.state()["a"], "session over");
        assert!(t.take_login_ask());
        assert!(!t.take_login_ask(), "asked once, not each frame");
        t.set_login(LoginState::Open);
        assert_eq!(t.state()["a"], "session over");
        t.set_login(LoginState::Renewed);
        assert!(t.state().get("a").is_none(), "{}", t.state());
        assert!(t.state().get("b").is_some(), "a gone listing stays gone");
        assert!(t.take_presses().is_empty(), "travelling takes a press");
    }

    #[test]
    fn a_press_without_a_session_asks_for_a_login_only() {
        let mut t = Travels::default();
        t.press(&instant("a"), false);
        assert!(t.take_login_ask());
        assert!(t.take_presses().is_empty());
        assert_eq!(t.state(), serde_json::json!({}));
    }

    #[test]
    fn a_refused_session_counts_as_no_token() {
        let e = pricer_net::NetError::Api {
            service: "the trade site",
            code: 8,
            message: "Unauthorized".into(),
        };
        assert_eq!(outcome(Err(e)), Ok(Outcome::NoToken));
    }
}
