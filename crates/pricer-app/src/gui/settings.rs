//! The Settings window: a normal window (it takes the keyboard) for the
//! config, and a box to price an item's text by hand, without the game.

use eframe::egui::{self, RichText};
use pricer_core::{Config, ListingStatus};

use crate::paths::Paths;

pub struct Settings {
    pub(super) config: Config,
    test_text: String,
    pub status: String,
    /// A session is saved for live search alerts.
    pub session_saved: bool,
    /// The session being pasted (cleared once saved).
    session_input: String,
    pub session_status: String,
    /// A session file this Windows account can't open is there (looked at
    /// once, when first drawn; `None` again after a save or Forget).
    pub session_unreadable: Option<bool>,
    /// What the update check found, and the release's page if newer.
    pub update_note: Option<(String, Option<String>)>,
    /// A newer release this program can install ("Update now").
    pub update_offer: Option<pricer_core::update::Release>,
    /// What an empty Game folder means here: the install found, or that
    /// none was (looked for once, when the window opens).
    /// The Path of Building build in use, or why there is none (looked
    /// for once, when the window opens).
    pob_found: String,
    /// The app's PoB copy: which version is used, and which was before.
    pub pob_copy: PobCopyLine,
    /// The GGG sign-in for importing the character into PoB: the account
    /// (`Some("")`: signed in, name unknown), and the last thing done.
    pub pob_account: Option<String>,
    /// The sign-in may search the trade site (the Trader).
    pub pob_can_trade: bool,
    pub pob_import_status: String,
    /// An import or sign-in is running.
    pub pob_import_busy: bool,
}

pub enum Outcome {
    Open,
    Closed,
    Saved(Box<Config>),
    /// Price this item text.
    Price(String),
    /// Save this POESESSID (encrypted) for live search alerts.
    SaveSession(String),
    /// Open the login window, which brings a new POESESSID (`login.rs`).
    LogIn,
    /// Delete the saved POESESSID and the login window's own login.
    ForgetSession,
    /// Open this page (a release).
    OpenUrl(String),
    /// Ask GitHub now whether a newer release is out.
    CheckForUpdates,
    /// Fetch and check PoB's newest release now, even one held back.
    PobUpdateNow,
    /// Go back to the PoB copy used before.
    PobGoBack,
    /// Install this release and restart into it.
    UpdateNow(Box<pricer_core::update::Release>),
    /// Sign in to GGG (as Path of Building does), for the import.
    PobSignIn,
    PobSignOut,
    /// Import the character into the PoB build now (with the settings as
    /// shown, saved or not).
    PobImportNow(Box<Config>),
}

impl Settings {
    /// `session_saved`: a POESESSID is saved for live alerts.
    pub fn new(config: &Config, session_saved: bool, cache_dir: &std::path::Path) -> Self {
        Self {
            config: config.clone(),
            test_text: String::new(),
            status: String::new(),
            session_saved,
            session_input: String::new(),
            session_status: String::new(),
            session_unreadable: None,
            update_note: None,
            update_offer: None,
            pob_found: pob_hint(&crate::pob::place()),
            pob_copy: pob_copy_line(cache_dir),
            pob_account: None,
            pob_can_trade: false,
            pob_import_status: String::new(),
            pob_import_busy: false,
        }
    }
}

/// The Settings' "Build" line: the build in use and its
/// character, or why there is none.
fn pob_hint(setting: &str) -> String {
    let mut watched = crate::pob::Watched::default();
    match watched.current(setting) {
        Some(build) => {
            let file = watched
                .path()
                .and_then(|p| p.file_stem())
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            format!("using {file}: {}", crate::pob::character(&build))
        }
        None => watched
            .problem
            .unwrap_or_else(|| crate::pob::NO_BUILD.to_owned()),
    }
}

/// The grey text in an empty Game folder field.
/// The game's install as found, looked for once (`look_for_game`): every
/// drive is tried, and a disconnected network drive can take seconds, which
/// the Settings mustn't wait on.
static GAME_FOUND: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Starts looking for the game's install, beside the app (at its start).
pub fn look_for_game() {
    std::thread::spawn(|| {
        let _ = GAME_FOUND.set(game_found_hint(
            pricer_bundle::locate::find(None).as_deref(),
        ));
    });
}

/// The grey text under the game folder field.
pub(super) fn game_found() -> String {
    GAME_FOUND
        .get()
        .cloned()
        .unwrap_or_else(|| "looking for the game's install...".to_owned())
}

fn game_found_hint(found: Option<&std::path::Path>) -> String {
    match found {
        Some(dir) => format!("found: {}", dir.display()),
        None => "no Steam install found: type the folder".to_owned(),
    }
}

const STATUSES: [(ListingStatus, &str); 4] = [
    (ListingStatus::Securable, "securable (instant buyout)"),
    (ListingStatus::Available, "available"),
    (ListingStatus::Online, "online"),
    (ListingStatus::Any, "any"),
];

/// The Settings window's viewport (to bring it to the front).
pub const VIEWPORT: &str = "settings";
/// The window's title (found by it, to fold it).
pub const WINDOW_TITLE: &str = "poe2-pricer settings";

/// How the Settings window is made.
///
/// Always on top, as every other window of ours is (Market, Campaign,
/// Character...). It used to be a plain window, and that is why the menu's
/// Settings row took two clicks (Ches, 2026-12-21): the menu is used with
/// the game in front, and Windows won't let a window of a program that isn't
/// in front take the foreground, so a plain window opened *behind* the
/// game, unseen. Only the second click, which finds the Settings open and
/// sends them a Focus, brought them up. On top, they show over the game on
/// the first click, like the rest.
fn viewport_builder(fold: &mut super::title_bar::Fold) -> egui::ViewportBuilder {
    super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        .with_inner_size([560.0, 680.0])
        .with_min_inner_size(fold.least([420.0, 360.0]))
}

pub fn show(
    ctx: &egui::Context,
    s: &mut Settings,
    paths: &Paths,
    hotkey_status: &str,
    fold: &mut super::title_bar::Fold,
) -> Outcome {
    let builder = viewport_builder(fold);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of(VIEWPORT),
        builder,
        |ui, _class| {
            let mut outcome = Outcome::Open;
            let bar = super::title_bar::show(ui, WINDOW_TITLE, fold);
            if bar.closed {
                return Outcome::Closed;
            }
            if bar.folded {
                return Outcome::Open;
            }
            egui::CentralPanel::default().show(ui, |ui| {
                // Both ways: at a high UI scale, rows can be wider than the window.
                egui::ScrollArea::both().show(ui, |ui| {
                    outcome = contents(ui, s, paths, hotkey_status);
                });
            });
            super::title_bar::resize_edges(ui);
            outcome
        },
    )
}

pub(super) fn contents(
    ui: &mut egui::Ui,
    s: &mut Settings,
    paths: &Paths,
    hotkey_status: &str,
) -> Outcome {
    let mut outcome = Outcome::Open;
    // Dressed as currency, in the game's look: header bars and separators.
    super::look::set_dress(ui.ctx(), None);
    if let Some((note, url)) = &s.update_note {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(note).strong());
            if let Some(release) = &s.update_offer
                && ui.button("Update now").clicked()
            {
                outcome = Outcome::UpdateNow(Box::new(release.clone()));
            }
            if let Some(url) = url
                && ui.button("Open the release page").clicked()
            {
                outcome = Outcome::OpenUrl(url.clone());
            }
        });
        super::look::separator(ui);
    }
    let c = &mut s.config;
    let title = super::look::heading(ui, "Settings");
    super::panel::drag_handle(ui, title);
    if c.contact().is_none() {
        ui.label(
            "Welcome! Set a contact email below and press Save: the trade site and \
             poe.ninja ask every tool for one, and nothing is sent until it is set. \
             Then hover an item in game and press the hotkey.",
        );
    }
    if c.contact().is_none() {
        ui.label(
            RichText::new(
                "Set a contact email: both sites ask for one, and nothing is sent without it.",
            )
            .color(egui::Color32::from_rgb(232, 196, 104)),
        );
    }
    egui::Grid::new("settings")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Contact email")
                .on_hover_text("Sent in every request's User-Agent, as GGG and poe.ninja ask");
            ui.text_edit_singleline(&mut c.contact_email);
            ui.end_row();
            ui.label("League")
                .on_hover_text("Empty: the current challenge league");
            ui.text_edit_singleline(&mut c.league);
            ui.end_row();
            ui.label("Hotkey")
                .on_hover_text("For example Ctrl+D, Ctrl+Shift+D or F5");
            ui.text_edit_singleline(&mut c.hotkey);
            ui.end_row();
            ui.label("Game window title");
            ui.text_edit_singleline(&mut c.window_title);
            ui.end_row();
            ui.label("Stat range %")
                .on_hover_text("How far below each roll a stat filter starts");
            ui.add(egui::DragValue::new(&mut c.stat_range_pct).range(0..=100));
            ui.end_row();
            ui.label("Listings");
            egui::ComboBox::from_id_salt("status")
                .selected_text(
                    STATUSES
                        .iter()
                        .find(|(st, _)| *st == c.listing_status)
                        .map_or("", |(_, l)| l),
                )
                .show_ui(ui, |ui| {
                    for (status, label) in STATUSES {
                        ui.selectable_value(&mut c.listing_status, status, label);
                    }
                });
            ui.end_row();
            ui.label("Display currency")
                .on_hover_text("A trade site currency id: exalted, chaos, divine...");
            ui.text_edit_singleline(&mut c.display_currency);
            ui.end_row();
            ui.label("Game folder").on_hover_text(
                "Where Path of Exile 2 is installed (the folder holding Bundles2); \
                 its files give the currency icons. Empty: find the Steam install",
            );
            ui.add(egui::TextEdit::singleline(&mut c.game_dir).hint_text(game_found()));
            ui.end_row();
            // Only says which: the app follows the character being played, so
            // there is nothing to pick (Ches, 2026-12-23).
            ui.label("Build").on_hover_text(
                "The build of the character you're playing. The app makes it when it \
                 imports them",
            );
            // Small, so a long character name still fits beside the scrollbar.
            ui.label(RichText::new(&s.pob_found).small());
            ui.end_row();
            // Not named after Path of Building: a "PoB folder" here read as
            // a program to install (Ches, 2026-12-23). Only its version is
            // the user's business, for when an update breaks a number.
            ui.label("Build calculations").on_hover_text(
                "What works out your build's damage and defences. The app fetches it and \
                 keeps it up to date by itself",
            );
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(&s.pob_copy.version);
                    if ui
                        .small_button("Update")
                        .on_hover_text(
                            "Looks for a newer version now, and uses it if it passes the app's \
                             checks. (The app does this by itself too.)",
                        )
                        .clicked()
                    {
                        outcome = Outcome::PobUpdateNow;
                    }
                    // Only offered with a version to go back to.
                    if let Some(previous) = &s.pob_copy.previous
                        && ui
                            .small_button("Go back")
                            .on_hover_text(format!(
                                "Goes back to {previous}, the version before the last update"
                            ))
                            .clicked()
                    {
                        outcome = Outcome::PobGoBack;
                    }
                });
                if let Some(why) = &s.pob_copy.held_back {
                    ui.label(RichText::new(why).small().weak());
                }
            });
            ui.end_row();
            ui.label("Import every").on_hover_text(
                "Once signed in below, your character is imported at \
                 start and then this often while the game is open. \
                 0: only when you press Import now",
            );
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut c.pob_import_minutes).range(0..=1440));
                ui.label("minutes (0 = by hand)");
            });
            ui.end_row();
            ui.label("UI scale").on_hover_text(
                "How big the panel, the Settings, the Market and the crafting window \
                 are drawn: text, buttons and pictures alike. Applied when you Save",
            );
            ui.add(
                egui::Slider::new(&mut c.ui_scale_pct, pricer_core::config::UI_SCALE_PCT)
                    .step_by(5.0)
                    .suffix("%"),
            );
            ui.end_row();
            ui.label("");
            ui.checkbox(
                &mut c.match_base_type,
                "Search rares by their base type too",
            );
            ui.end_row();
            ui.label("");
            ui.checkbox(
                &mut c.restore_clipboard,
                "Put back what was on the clipboard",
            );
            ui.end_row();
            ui.label("");
            ui.checkbox(
                &mut c.price_copied_items,
                "Price items copied in the game (the market's copy button, Ctrl+C)",
            )
            .on_hover_text(
                "When the game puts an item's text on the clipboard by itself, \
                 the panel prices it: no hotkey needed",
            );
            ui.end_row();
            ui.label("");
            ui.checkbox(
                &mut c.collapse_listings,
                "One listing a seller (off: show repeats)",
            );
            ui.end_row();
            ui.label("");
            ui.checkbox(
                &mut c.wait_for_search,
                "Rares, magic items and most gems wait for Search",
            )
            .on_hover_text(
                "EE2's smart initial search: uniques, unidentified items, charms, \
                 normal bases and Kalguuran gems are still searched at once. Off: every item is searched at once.",
            );
            ui.end_row();
            ui.label("");
            ui.checkbox(
                &mut c.menu_button,
                "Show the menu button (drag it to move it)",
            )
            .on_hover_text(
                "One button over the game that opens each of the app's windows. Off: \
                 the tray icon's menu (and the window hotkeys below) still open them.",
            );
            ui.end_row();
            ui.label("");
            ui.checkbox(
                &mut c.boss_timer_button,
                "Show the boss timer's hourglass (drag it to move it)",
            )
            .on_hover_text(
                "Click it when the boss can first be hurt and again at the kill. The times and your \
                 average are in the Endgame tracker's Boss times.",
            );
            ui.end_row();
            ui.label("Boss timer key");
            // One row for both ways to start it: a row more would push Save
            // off the bottom of the window.
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut c.boss_timer_hotkey).desired_width(140.0))
                    .on_hover_text(
                        "Starts and stops the boss timer, e.g. F6 or Ctrl+T, while the game is in \
                         front. Pick one the game doesn't use. Empty: only the hourglass.",
                    );
                ui.checkbox(&mut c.boss_timer_auto, "Boss timer runs by itself (new)")
                    .on_hover_text(
                        "Still being tested. Starts at the first hit on a boss and stops when it \
                         dies. In maps, the app looks at the boss's health bar at the top of the \
                         screen four times a second, and counts the fight only if \"Map \
                         Completed\" follows. No picture is kept. The game has to be in English. \
                         Pressing by hand still works.",
                    );
            });
            ui.end_row();
            ui.label("");
            ui.checkbox(
                &mut c.death_pictures,
                "After a death, ask for a picture of the death summary",
            )
            .on_hover_text(
                "The app reads what killed you off it, for the Death journal. Off: the \
                 journal still has when and where you died.",
            );
            ui.end_row();
            ui.label("Death picture key");
            ui.add(egui::TextEdit::singleline(&mut c.recap_hotkey).desired_width(140.0))
                .on_hover_text(
                    "Takes that picture. The app holds this key only while its note after a \
                     death is up. Empty: use the note's button.",
                );
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut c.game_look, "Use the game's fonts and tooltip frames")
                .on_hover_text("Read from the game's files, like the icons. Off: the plain look.");
            ui.end_row();
            ui.label("");
            ui.horizontal(|ui| {
                ui.checkbox(&mut c.auto_update, "Install updates by themselves")
                    .on_hover_text(
                        "Looks for a new release on GitHub at start and every 30 minutes, \
                         installs it, and restarts into it once no panel or window is open.",
                    );
                if ui
                    .button("Check for updates")
                    .on_hover_text("Asks GitHub now whether a newer version is out.")
                    .clicked()
                {
                    outcome = Outcome::CheckForUpdates;
                }
            });
            ui.end_row();
        });
    window_hotkeys(ui, c);
    ui.horizontal(|ui| {
        if ui.button("Save").clicked() {
            match c.validate() {
                Ok(()) => outcome = Outcome::Saved(Box::new(c.clone())),
                Err(e) => s.status = e.to_string(),
            }
        }
        ui.label(&s.status);
    });
    ui.label(RichText::new(hotkey_status).small());
    ui.label(RichText::new(format!("Config: {}", paths.config_file.display())).small());
    ui.label(RichText::new(format!("Logs: {}", paths.log_dir.display())).small());
    ui.label(RichText::new(crate::NOT_AFFILIATED).small().weak());

    super::look::separator(ui);
    super::look::heading(ui, "Character import");
    ui.label(
        "Brings in your character's items, skills and passive tree, so \"vs your\" gear, DPS \
         and every build window are about the character you're playing. Sign in to GGG once \
         (in your browser); after that it happens by itself.",
    );
    ui.horizontal_wrapped(|ui| {
        ui.label(match &s.pob_account {
            Some(a) if !a.is_empty() => format!("Signed in as {a}."),
            Some(_) => "Signed in.".to_owned(),
            None => "Not signed in.".to_owned(),
        });
        let idle = !s.pob_import_busy;
        if s.pob_account.is_none() {
            if ui
                .add_enabled(idle && c.contact().is_some(), egui::Button::new("Sign in"))
                .on_hover_text("Opens GGG's sign-in page in your browser")
                .clicked()
            {
                outcome = Outcome::PobSignIn;
            }
        } else {
            if ui
                .add_enabled(idle, egui::Button::new("Import now"))
                .clicked()
            {
                outcome = Outcome::PobImportNow(Box::new(c.clone()));
            }
            if ui
                .add_enabled(idle, egui::Button::new("Sign out"))
                .clicked()
            {
                outcome = Outcome::PobSignOut;
            }
        }
    });
    if s.pob_account.is_some() && !s.pob_can_trade {
        ui.add(
            egui::Label::new(
                RichText::new(
                    "This sign-in can't search the trade site: sign out and in again to let \
                     the Trader (Trade for items) search with it.",
                )
                .small(),
            )
            .wrap(),
        );
    }
    if !s.pob_import_status.is_empty() {
        ui.add(egui::Label::new(RichText::new(&s.pob_import_status).small()).wrap());
    }
    ui.label(
        RichText::new(
            "The sign-in uses Path of Building's own GGG client, which GGG's rules don't allow \
             other tools to use. It also goes with the Trader's searches (the trade site takes \
             them only signed in); nothing else is sent signed in. It is kept encrypted for your Windows account only. An \
             import replaces the character's build (the old one is kept in the cache).",
        )
        .small()
        .weak(),
    );

    // Always shown since Travel to Hideout (2026-12-19) needs it too; the
    // words about live alerts only while they are offered (`LIVE_ALERTS`).
    // Below Save, so it pushes nothing out of the window.
    {
        let live = super::live_shown();
        super::look::separator(ui);
        super::look::heading(ui, "pathofexile.com session");
        ui.label(if live {
            "\"Travel\" by an instant-buyout listing takes you to the seller's hideout, and a \
             trade search's \"Live alert\" tells you as new listings appear. The trade site \
             does both only for a logged-in account: log in below."
        } else {
            "\"Travel\" by an instant-buyout listing (price checks, the Trader, the build \
             optimizer) takes you to the seller's hideout, as the trade site's \"Travel to \
             Hideout\" does. The site does that only for a logged-in account: log in below."
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Log in to pathofexile.com")
                .on_hover_text(
                    "Opens a small browser window on pathofexile.com. Log in there: the app \
                     never sees your password, only the session (POESESSID) the site gives \
                     once you're in. The window then closes by itself.",
                )
                .clicked()
            {
                outcome = Outcome::LogIn;
            }
            ui.label(if s.session_saved {
                "A session is saved."
            } else {
                "No session saved."
            });
            if ui
                .add_enabled(s.session_saved, egui::Button::new("Forget"))
                .on_hover_text("Deletes the session, and the login window's own login.")
                .clicked()
            {
                outcome = Outcome::ForgetSession;
            }
        });
        if !s.session_status.is_empty() {
            ui.label(RichText::new(&s.session_status).small());
        }
        ui.label(
            RichText::new(
                "When the site stops taking the session, pressing Travel opens that window by \
                 itself.",
            )
            .small()
            .weak(),
        );
        ui.label(
            RichText::new(
                "Anyone with the session can act as you on pathofexile.com, and GGG's terms don't allow \
             giving it to tools: your account, your call. It is kept encrypted for your \
             Windows account only, never in the config or the logs, and sent only to \
             pathofexile.com, with Travel presses (and live searches).",
            )
            .small()
            .color(egui::Color32::from_rgb(232, 196, 104)),
        );
        // By hand, for when the login window can't be used: folded, as the
        // button above does it all.
        session_guide(ui, &mut s.session_input, &mut outcome);
        // Looked at once while the Settings are open (it decrypts the file).
        let unreadable = !s.session_saved
            && *s.session_unreadable.get_or_insert_with(|| {
                super::session::unreadable(&super::session::file(&paths.cache_dir))
            });
        if unreadable {
            ui.label(
                RichText::new(
                    "A POESESSID is saved, but this Windows account can't open it (it was saved on \
                 another PC or account): log in again.",
                )
                .small()
                .color(egui::Color32::from_rgb(232, 196, 104)),
            );
        }
    }

    super::look::separator(ui);
    super::look::heading(ui, "Try an item");
    ui.label(
        "Paste an item's text (in game: hover it, Ctrl+Alt+C) and price it here, no hotkey needed.",
    );
    ui.add(
        egui::TextEdit::multiline(&mut s.test_text)
            .desired_rows(10)
            .desired_width(f32::INFINITY)
            .font(egui::TextStyle::Monospace),
    );
    ui.horizontal(|ui| {
        if ui.button("Paste").clicked()
            && let Some(text) = arboard::Clipboard::new()
                .ok()
                .and_then(|mut c| c.get_text().ok())
        {
            s.test_text = text;
        }
        if ui
            .add_enabled(
                !s.test_text.trim().is_empty(),
                egui::Button::new("Price it"),
            )
            .clicked()
        {
            outcome = Outcome::Price(s.test_text.clone());
        }
        if ui.button("Clear").clicked() {
            s.test_text.clear();
        }
    });
    outcome
}

/// The page the guide's button opens: the trade site's login.
const LOGIN_URL: &str = "https://www.pathofexile.com/login";

/// The guide's steps, in order, for finding the POESESSID in a browser.
const SESSION_STEPS: [&str; 5] = [
    "In your web browser, log in to pathofexile.com with the account you trade on \
     (the button below opens the login page).",
    "With a pathofexile.com page open, press F12: the browser's developer tools open.",
    "Chrome, Edge, Brave or Opera: open the Application tab (behind the >> if it's hidden), \
     then on the left Cookies, then https://www.pathofexile.com. \
     Firefox: the Storage tab, then Cookies, then https://www.pathofexile.com.",
    "Find the row whose Name is POESESSID. Double-click its Value (32 letters and digits), \
     press Ctrl+A, then Ctrl+C to copy it.",
    "Click the box below, press Ctrl+V, then Save session. You can close the developer tools.",
];

/// "Or paste your POESESSID by hand": the steps for finding it in a
/// browser, and the box for it.
fn session_guide(ui: &mut egui::Ui, input: &mut String, outcome: &mut Outcome) {
    egui::CollapsingHeader::new("Or paste your POESESSID by hand")
        .default_open(false)
        .show(ui, |ui| {
            for (n, step) in SESSION_STEPS.iter().enumerate() {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(format!("{}.", n + 1)).strong());
                    ui.add(egui::Label::new(*step).wrap());
                });
            }
            if ui.button("Open the pathofexile.com login").clicked() {
                *outcome = Outcome::OpenUrl(LOGIN_URL.to_owned());
            }
            ui.label(
                RichText::new(
                    "It lasts until you log out of pathofexile.com in that browser (closing \
                     the tab or the browser is fine). If Travel stops being accepted, \
                     log in again and paste the new one.",
                )
                .small()
                .weak(),
            );
            // Wrapped: on a narrow panel the button goes to a second line,
            // not under the scrollbar.
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(input)
                        .password(true)
                        .hint_text("paste POESESSID")
                        .desired_width(200.0),
                );
                if ui
                    .add_enabled(!input.trim().is_empty(), egui::Button::new("Save session"))
                    .clicked()
                {
                    *outcome = Outcome::SaveSession(std::mem::take(input));
                }
            });
        });
}

/// The windows' hotkeys: one box each (empty: none), saved with the rest.
fn window_hotkeys(ui: &mut egui::Ui, c: &mut Config) {
    ui.collapsing("Window hotkeys", |ui| {
        ui.label(
            RichText::new(
                "Open and close each window while the game is in front, e.g. Ctrl+M or F7. \
                 They are taken only while the game (or one of the app's windows) is in \
                 front. Empty: none.",
            )
            .small(),
        );
        egui::Grid::new("window hotkeys")
            .num_columns(2)
            .show(ui, |ui| {
                let boxes: [(&str, &mut String); 18] = [
                    ("Market at a glance", &mut c.market_hotkey),
                    (super::ask::WINDOW_TITLE, &mut c.ask_hotkey),
                    ("Loot filter", &mut c.loot_filter_hotkey),
                    ("Campaign tracker", &mut c.campaign_hotkey),
                    ("Check-up", &mut c.checkup_hotkey),
                    ("Endgame tracker", &mut c.road_hotkey),
                    ("Character (PoB)", &mut c.sheet_hotkey),
                    ("Calcs (PoB)", &mut c.calcs_hotkey),
                    ("Skill rotation (PoB)", &mut c.rotation_hotkey),
                    ("Configuration (PoB)", &mut c.pob_config_hotkey),
                    ("Skills (PoB)", &mut c.skills_hotkey),
                    ("Items (PoB)", &mut c.items_hotkey),
                    (
                        "Passive tree and next passives (PoB)",
                        &mut c.pob_tree_hotkey,
                    ),
                    ("Build (PoB)", &mut c.build_hotkey),
                    ("Build optimizer (PoB)", &mut c.optimizer_hotkey),
                    ("Trade for items (PoB)", &mut c.trader_hotkey),
                    ("Crafting simulator", &mut c.craft_hotkey),
                    ("Settings", &mut c.settings_hotkey),
                ];
                for (name, keys) in boxes {
                    ui.label(name);
                    ui.add(egui::TextEdit::singleline(keys).desired_width(140.0));
                    ui.end_row();
                }
            });
    });
}

/// The app's PoB copy, as the Settings' "Build calculations" row says it.
pub struct PobCopyLine {
    pub version: String,
    /// The version "Go back" goes to.
    pub previous: Option<String>,
    /// A newer version that failed the app's checks, and why.
    pub held_back: Option<String>,
}

pub fn pob_copy_line(cache_dir: &std::path::Path) -> PobCopyLine {
    let state = crate::pob_copy::load_state(cache_dir);
    PobCopyLine {
        version: match crate::pob_copy::in_use(cache_dir) {
            Some((v, _)) => format!("version {v}"),
            None => "not fetched yet".to_owned(),
        },
        previous: state.previous,
        held_back: state
            .held_back
            .map(|h| format!("{} isn't used: {}", h.version, h.reason)),
    }
}

#[cfg(test)]
mod tests {
    /// The menu's Settings row opened the window behind the game until a
    /// second click (Ches, 2026-12-21): it must be on top, as the others are.
    #[test]
    fn the_settings_window_stays_on_top_of_the_game() {
        assert_eq!(
            super::viewport_builder(&mut Default::default()).window_level,
            Some(egui::WindowLevel::AlwaysOnTop)
        );
    }

    use super::*;

    #[test]
    fn an_empty_game_folder_says_what_was_found() {
        assert_eq!(
            game_found_hint(Some(std::path::Path::new(
                r"F:\SteamLibrary\steamapps\common\Path of Exile 2"
            ))),
            r"found: F:\SteamLibrary\steamapps\common\Path of Exile 2"
        );
        assert_eq!(
            game_found_hint(None),
            "no Steam install found: type the folder"
        );
    }
}
