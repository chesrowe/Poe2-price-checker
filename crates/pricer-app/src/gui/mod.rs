//! The Windows app: a tray icon, a global hotkey, and a price panel that
//! opens by the cursor without taking the keyboard from the game.
//!
//! Threads: the main one runs the window (eframe), which also pumps the
//! messages the hotkey and the tray need. The hotkey thread copies the item
//! (`capture`) and hands it to the worker's tokio runtime, which prices it
//! and sends the answer back over a channel, waking the window.
//!
//! The panel is one borderless, transparent, always-on-top window that is
//! never hidden: when idle it is one pixel, off the screen, so it keeps
//! running and shows again without the window library activating it.

mod build;
mod calcs;
mod campaign;
mod capture;
mod clip;
mod craft;
mod dropdown;
mod gem_icons;
mod gem_scan;
mod gems;
mod harness;
mod inventory;
mod items;
pub mod login;
mod look;
mod loot_filter;
mod market;
mod menu;
mod no_build;
mod optimizer;
mod pack_grid;
mod panel;
mod pob_config;
mod preview;
mod rotation;
pub(crate) mod session;
mod settings;
mod sheet;
mod skills;
mod textures;
mod title_bar;
mod trader;
mod travel;
mod tree;
pub(crate) mod win;
mod worker;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use eframe::egui::{self, Color32};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use pricer_core::{Config, ParsedItem};
use pricer_net::NetError;
use pricer_net::pricer::{Check, TradeQuote};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{TrayIcon, TrayIconBuilder};

use crate::clip_watch::ClipWatch;
use crate::paths::Paths;
pub use harness::Harness;
use panel::{Action, Bulk, Content, Failure};
pub use preview::Preview;
use win::Window;
pub use win::wait_for_exit;
use worker::{Anchor, ToUi, Worker};

/// Physical pixels between the cursor and the panel.
/// The height, in points, the panel is laid out in (the window then fits it).
/// The id bits of a save or drop of the build's plan (the panel's id
/// beside; with [`crate::pob_calc::TRADER`], so no panel job replaces it).
const PLAN: u64 = crate::pob_calc::TRADER | 1 << 59;

const PANEL_ROOM: f32 = 4000.0;
/// The name the build optimizer's "Open on trade site" goes by, where the
/// Trader's go by their slot: the listing's page comes back to it.
const OPTIMIZER_LISTING: &str = "(build optimizer)";
/// Where the idle panel waits.
const IDLE_POS: i32 = -32_000;

pub fn run(config: Config, paths: Paths) -> Result<()> {
    launch(config, paths, None, None)
}

/// Runs a harness script against the overlay (no tray, no hotkey); fails
/// if a step failed or the script didn't finish.
pub fn harness(
    config: Config,
    paths: Paths,
    harness: Harness,
    outcome: harness::Outcome,
) -> Result<()> {
    launch(config, paths, None, Some(harness))?;
    Harness::result(&outcome)
}

/// Prices `job`'s item in the panel, saves a screenshot and quits: no tray,
/// no hotkey. Fails if no screenshot was written.
pub fn preview(config: Config, paths: Paths, job: Preview) -> Result<()> {
    let out = job.out.clone();
    if out.exists() {
        std::fs::remove_file(&out)?;
    }
    launch(config, paths, Some(job), None)?;
    if out.is_file() {
        Ok(())
    } else {
        Err(anyhow!("no screenshot was taken (the log says why)"))
    }
}

fn launch(
    config: Config,
    paths: Paths,
    job: Option<Preview>,
    harness: Option<Harness>,
) -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("poe2-pricer")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(false)
            .with_resizable(false)
            .with_inner_size([1.0, 1.0])
            .with_position([IDLE_POS as f32, IDLE_POS as f32])
            .with_icon(egui::IconData {
                rgba: icon_rgba(32),
                width: 32,
                height: 32,
            }),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "poe2-pricer",
        options,
        Box::new(move |cc| {
            App::new(cc, config, paths, job, harness)
                .map(|app| Box::new(app) as Box<dyn eframe::App>)
                .map_err(Into::into)
        }),
    )
    .map_err(|e| anyhow!("the window failed: {e}"))
}

/// What the hotkey thread reads.
struct Shared {
    config: Mutex<Config>,
    hotkey_id: AtomicU32,
    /// The game (or one of our windows) is the foreground window: the
    /// menu button shows only then.
    game_in_front: AtomicBool,
    /// Which clipboard changes are the game's (or another program's) and
    /// which the app made itself: a hotkey copy, the filter's reload.
    clip: Arc<ClipWatch>,
    /// The windows' hotkeys in place: each one's id and its window.
    window_keys: Mutex<Vec<(u32, menu::Entry)>>,
    /// Windows whose hotkey was pressed, for the UI to open or close.
    window_pressed: Mutex<Vec<menu::Entry>>,
}

/// The item's picture, as far as the worker got.
enum Art {
    Waiting,
    Shown(String),
    None,
}

struct Open {
    id: u64,
    item: Option<ParsedItem>,
    art: Art,
    content: Content,
    anchor: Anchor,
    /// Clicked (the harness checks this; the panel closes only by its x).
    focused: bool,
    /// It has the keyboard, taken from the game while a text box is being
    /// typed in (and given back the moment none is).
    keyboard: bool,
    placed: Option<(i32, i32, i32, i32)>,
    /// Room above the panel, in points, for a tooltip that doesn't fit
    /// below it (near the screen's bottom).
    pad: f32,
    /// The window's room for tooltips while the pointer is over it, in
    /// pixels (above the panel, then the height): it only grows until the
    /// pointer leaves, so the window can't swing back and forth.
    room: Option<(i32, i32)>,
    /// The item against the PoB build's gear in its slot(s): worked out
    /// once the panel is drawn.
    yours: Option<Vec<pricer_core::pob::Yours>>,
    /// Which build that gear is from and when PoB saved it ("Poison
    /// Shadow, last saved 2 days ago").
    pob_saved: Option<String>,
    /// Path of Building's own calculation for the item, once asked.
    pob: Option<panel::PobCalc>,
    /// The build compared with has a plan (edits not saved).
    pob_plan: bool,
    /// Why the last save or drop of that plan failed.
    pob_plan_failed: Option<String>,
    /// A rare's first look (`triage`), worked out when it opens.
    triage: Option<pricer_core::triage::Triage>,
    /// What sits in its sockets, worked out when it opens; priced later.
    sockets: Option<panel::Sockets>,
}

struct MenuIds {
    price_clipboard: MenuId,
    market: MenuId,
    campaign: MenuId,
    trader: MenuId,
    sheet: MenuId,
    calcs: MenuId,
    rotation: MenuId,
    pob_config: MenuId,
    skills: MenuId,
    items: MenuId,
    pob_tree: MenuId,
    build_win: MenuId,
    optimizer: MenuId,
    settings: MenuId,
    reload: MenuId,
    logs: MenuId,
    update: MenuId,
    quit: MenuId,
}

struct App {
    paths: Paths,
    shared: Arc<Shared>,
    worker: Arc<Worker>,
    rx: Receiver<ToUi>,
    menu_rx: Receiver<MenuEvent>,
    menu: MenuIds,
    _tray: Option<TrayIcon>,
    hotkeys: Option<GlobalHotKeyManager>,
    hotkey: Option<HotKey>,
    hotkey_status: String,
    /// The windows' hotkeys registered, and the config values they are for
    /// (None: none registered, as while the game isn't in front).
    window_hotkeys: Vec<HotKey>,
    window_hotkeys_for: Option<Vec<String>>,
    /// Why a window's hotkey couldn't be put in place (empty: all were).
    window_hotkey_status: String,
    window: Option<Window>,
    open: Option<Open>,
    /// The build optimizer's "Open on trade site" for a rare: the next
    /// check started (then that check's id) opens its trade search in the
    /// browser once made, as the panel's own "Open on trade site" does.
    open_site_next: bool,
    open_site_for: Option<u64>,
    /// The game, to give the keyboard back to after the panel took it.
    game: Option<Window>,
    settings: Option<settings::Settings>,
    /// The Settings, open already, were asked for again: brought to the
    /// front on the next frame.
    settings_to_front: bool,
    /// Its fold alone, as the Trader's.
    settings_window: Placed,
    icons: textures::Icons,
    /// The game's tooltip art, when `game_look` is on and it is extracted.
    look: Option<Arc<look::Art>>,
    /// The Market's window has the exe's icon (it is set once it opens).
    market_iconed: bool,
    /// The Market's own window while it is open (found by its title), once
    /// put at its saved place.
    market_window: Placed,
    /// The game's fonts and art were extracted: load them again.
    look_stale: bool,
    /// The UI scale in place (egui's zoom factor), from `ui_scale_pct`.
    zoom: f32,
    /// Frames drawn since the game's look was last loaded after the worker
    /// checked the art (None: not yet, or the config changed since). The
    /// harness waits for it, so the fonts don't change under a click.
    look_frames: Option<u32>,
    /// `poe2-pricer preview`'s job, when that is what runs.
    preview: Option<preview::State>,
    /// `poe2-pricer harness`'s script, when that is what runs.
    harness: Option<Harness>,
    /// "Market at a glance": its window's state.
    market: market::Market,
    /// The Market's Kalguuran gems, looked up in the background.
    gem_scan: gem_scan::GemScan,
    /// The crafting simulator: its window's state.
    craft: craft::Craft,
    /// The simulator's window has the exe's icon.
    craft_iconed: bool,
    /// Its fold alone: it opens at a place of its own each time.
    craft_window: Placed,
    /// The campaign tracker: its window's state, and the log followed.
    campaign: campaign::Campaign,
    campaign_iconed: bool,
    /// Its fold alone: it opens at a place of its own each time.
    campaign_window: Placed,
    /// The Loot filter window, and the filter kept written on its schedule.
    loot_filter: loot_filter::LootFilter,
    loot_filter_iconed: bool,
    /// Its fold alone: it opens at a place of its own each time.
    loot_filter_window: Placed,
    /// The Trader: PoB's "Trade for these items".
    trader: trader::Trader,
    trader_iconed: bool,
    /// Its fold alone: it opens at a place of its own each time.
    trader_window: Placed,
    /// The build the Trader's rows are of: its file and when it was saved.
    trader_build: Option<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    /// The support gems (the skill gem planner), the build optimizer's
    /// Support gems tab: PoB's numbers for each support gem on a group's
    /// skill.
    gems: gems::Gems,
    /// The build its list is of: its file and when it was saved.
    gems_build: Option<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    /// The Character window: PoB's sidebar for the character playing.
    sheet: sheet::Sheet,
    sheet_iconed: bool,
    /// The build its stats are of: its file and when it was saved.
    sheet_build: Option<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    sheet_window: Placed,
    /// The Calcs window: PoB's Calcs tab for the character playing.
    calcs: calcs::Calcs,
    calcs_iconed: bool,
    calcs_build: Option<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    calcs_window: Placed,
    /// The Skill rotation window: the rotation's damage, step by step.
    rotation: rotation::RotationWindow,
    rotation_iconed: bool,
    rotation_build: Option<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    rotation_window: Placed,
    /// A harness run's own clipboard (its `clipboard` step), in place of
    /// the PC's: a run on the user's PC mustn't replace what they copied,
    /// nor read it. None outside one.
    harness_clipboard: Option<String>,
    /// The Configuration window: PoB's Configuration tab for the character
    /// playing (kept in their build, or in the plan while one is open).
    pob_config: pob_config::PobConfig,
    pob_config_iconed: bool,
    pob_config_build: Option<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    pob_config_window: Placed,
    /// The Skills window: PoB's Skills tab for the character playing
    /// (changes are a plan until saved).
    skills: skills::Skills,
    skills_iconed: bool,
    skills_build: Option<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    skills_window: Placed,
    /// The Items window: PoB's Items tab for the character playing
    /// (changes are a plan until saved).
    items: items::Items,
    items_iconed: bool,
    items_build: Option<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    items_window: Placed,
    /// The passive tree window: PoB's tree for the character playing
    /// (changes are a plan until saved).
    pob_tree: tree::Tree,
    pob_tree_iconed: bool,
    /// The build its numbers are for, and what the file said
    /// ([`crate::pob::Watched::print`]).
    pob_tree_build: Option<(std::path::PathBuf, Option<u64>)>,
    pob_tree_window: Placed,
    /// The Build window: PoB's notes, build code and share links for the
    /// character playing.
    build_win: build::BuildWindow,
    build_win_iconed: bool,
    build_win_build: Option<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    build_win_window: Placed,
    /// The build optimizer's window, and its search (on a PoB helper of
    /// its own, running with the window closed too).
    optimizer: optimizer::Optimizer,
    optimizer_run: Option<crate::pob_calc::OptimizeRun>,
    optimizer_iconed: bool,
    optimizer_build: Option<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    optimizer_window: Placed,
    /// The latest checks' items by check id, newest last: an answer is
    /// recorded in Recent checks even when its panel has closed.
    checked_items: CheckedItems,
    /// The saved POESESSID, for live alerts and Travel to Hideout
    /// (`session::load`).
    session: Option<pricer_net::live::Session>,
    /// Every window's "Travel to Hideout" buttons (also kept in egui's
    /// context, where the buttons find it: `travel::shared`).
    travels: Arc<Mutex<travel::Travels>>,
    /// The window that logs in to pathofexile.com for a new POESESSID.
    login: login::Login,
    /// When it last brought one. If the site still refuses soon after, the
    /// session wasn't the trouble, and opening it again would only go round
    /// in circles ([`RENEWED_LATELY`]).
    renewed: Option<Instant>,
    next_alert: u64,
    /// The menu button's window and drag.
    menu_button: Floating,
    /// The menu's list is open.
    menu_open: bool,
    /// A row of the list drawn in the panel (a harness run), done after
    /// drawing.
    menu_clicked: Option<menu::Entry>,
    /// The mouse button was down last look (a new press outside the
    /// button and the list closes the list).
    menu_pressed: bool,
    /// A click in the Market drawn in the panel, done after drawing.
    market_clicked: Option<market::MarketUse>,
    /// The panel, while its title is being dragged.
    panel_grab: Option<win::Grab>,
    /// The Path of Building build items are compared with.
    pob: crate::pob::Watched,
    /// Path of Building's own calculations (a helper process).
    calc: crate::pob_calc::Service,
    /// Importing the character into the PoB build (signed in to GGG).
    importer: crate::pob_import::Importer,
    /// The app's first copy of PoB just came in ([`App::first_pob_copy`]).
    pob_copy_first: bool,
    /// The character playing when last looked: another one playing is
    /// imported into their own build at once (made if they have none).
    imported_for: Option<String>,
    /// What the Settings drawn in the panel (a harness run) asked for.
    settings_clicked: Option<settings::Outcome>,
    /// How far a scripted run moves the panel's window from where it is
    /// laid out (on the main monitor) to its `--screen`; (0, 0) otherwise.
    stage: (i32, i32),
    /// The program to update in place: the running exe, unless this is a
    /// scripted run or a build in a Cargo `target` folder.
    exe: Option<std::path::PathBuf>,
    /// A newer release is installed: start it once nothing is open.
    restart_pending: bool,
    /// ... or at once: the user pressed "Update now".
    restart_now: bool,
}

/// Whether live search alerts are offered (the Live alert button, the
/// Market's Live tab, the session in Settings). Off since 2026-12-15: the
/// trade site's live search refused every connection, the browser's too.
/// Set to `true` to bring them back.
const LIVE_ALERTS: bool = false;

static LIVE_SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(LIVE_ALERTS);

/// Whether this run shows live alerts: [`LIVE_ALERTS`], or a scripted run
/// against a live stand-in.
pub(super) fn live_shown() -> bool {
    LIVE_SHOWN.load(std::sync::atomic::Ordering::Relaxed)
}

impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        config: Config,
        paths: Paths,
        job: Option<Preview>,
        harness: Option<Harness>,
    ) -> Result<Self> {
        let ctx = cc.egui_ctx.clone();
        // A preview or a harness run: no tray, no hotkey, no saved session.
        let scripted = job.is_some() || harness.is_some();
        // One watcher for everything that writes the clipboard: the hotkey's
        // copy and the loot filter's reload both tell it.
        let clip = Arc::new(ClipWatch::new(capture::clipboard_sequence));
        // Read before `paths` moves into the app.
        let loot_filter = loot_filter::LootFilter::new(
            &paths.config_file,
            !paths.config_read_only,
            scripted,
            Arc::clone(&clip),
        );
        let gem_scan = gem_scan::GemScan::new(&paths.cache_dir, scripted);
        let stage = job
            .as_ref()
            .map(|j| j.screen)
            .or(harness.as_ref().map(Harness::screen))
            .map_or((0, 0), win::stage_offset);
        if stage != (0, 0) {
            tracing::info!(
                dx = stage.0,
                dy = stage.1,
                "a scripted run: the panel shows off the main monitor"
            );
        }
        ctx.set_visuals(egui::Visuals::dark());
        // The size is the Settings' UI scale alone: Ctrl+ and Ctrl- would
        // change it unsaved, and the next frame would put it back.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let (tx, rx) = channel();
        // Only `preview --live` (checked to run against a stand-in, with a
        // made-up session) opens live sockets anywhere but pathofexile.com.
        // A `"live"` harness script (its stand-in checked to be local) too.
        let live_stand_in =
            worker::live_stand_in(job.as_ref()) || harness.as_ref().is_some_and(Harness::live);
        // Hidden while the trade site's live search is down; a "live"
        // harness script or `preview --live` still shows it, to keep it tested.
        LIVE_SHOWN.store(
            LIVE_ALERTS || live_stand_in,
            std::sync::atomic::Ordering::Relaxed,
        );
        let worker = Worker::new(
            &config,
            paths.cache_dir.clone(),
            tx,
            ctx.clone(),
            live_stand_in,
        )?;
        let shared = Arc::new(Shared {
            config: Mutex::new(config.clone()),
            hotkey_id: AtomicU32::new(0),
            game_in_front: AtomicBool::new(false),
            clip: Arc::clone(&clip),
            window_keys: Mutex::new(Vec::new()),
            window_pressed: Mutex::new(Vec::new()),
        });

        // A preview has no tray and no hotkey (the overlay may be running).
        let (menu, tray, menu_rx) = if scripted {
            let none = || MenuId::new("");
            let menu = MenuIds {
                price_clipboard: none(),
                market: none(),
                campaign: none(),
                trader: none(),
                sheet: none(),
                calcs: none(),
                rotation: none(),
                pob_config: none(),
                skills: none(),
                items: none(),
                pob_tree: none(),
                build_win: none(),
                optimizer: none(),
                settings: none(),
                reload: none(),
                logs: none(),
                update: none(),
                quit: none(),
            };
            (menu, None, channel().1)
        } else {
            tray(&ctx)
        };
        let icons = textures::Icons::new(paths.cache_dir.clone());
        gem_icons::set_cache_dir(paths.cache_dir.clone());
        // A preview never holds the real session (`preview --live` makes
        // one up), so no preview path can send it to a stand-in.
        let session = if scripted {
            None
        } else {
            session::load(&session::file(&paths.cache_dir))
        };
        let history = std::fs::read_to_string(history_file(&paths))
            .map(|j| pricer_core::history::History::from_json(&j))
            .unwrap_or_default();
        // A scripted run never uses the GGG sign-in.
        let importer =
            crate::pob_import::Importer::new((!scripted).then_some(paths.cache_dir.as_path()));
        let mut app = Self {
            paths,
            shared: Arc::clone(&shared),
            worker: Arc::clone(&worker),
            rx,
            menu_rx,
            menu,
            _tray: tray,
            hotkeys: if scripted {
                None
            } else {
                GlobalHotKeyManager::new()
                    .inspect_err(|e| tracing::error!(error = %e, "no global hotkeys"))
                    .ok()
            },
            hotkey: None,
            hotkey_status: String::new(),
            window_hotkeys: Vec::new(),
            window_hotkeys_for: None,
            window_hotkey_status: String::new(),
            window: None,
            open: None,
            open_site_next: false,
            open_site_for: None,
            game: None,
            settings: None,
            icons,
            preview: None,
            harness: None,
            stage,
            market: market::Market::new(),
            gem_scan,
            craft: craft::Craft::new(),
            craft_iconed: false,
            craft_window: Placed::default(),
            campaign: campaign::Campaign::new(config.campaign_hide_done),
            campaign_iconed: false,
            campaign_window: Placed::default(),
            loot_filter,
            loot_filter_iconed: false,
            loot_filter_window: Placed::default(),
            trader: trader::Trader::new(),
            trader_iconed: false,
            trader_window: Placed::default(),
            trader_build: None,
            gems: gems::Gems::new(),
            gems_build: None,
            sheet: sheet::Sheet::new(),
            sheet_iconed: false,
            sheet_build: None,
            sheet_window: Placed::default(),
            calcs: calcs::Calcs::new(),
            calcs_iconed: false,
            calcs_build: None,
            calcs_window: Placed::default(),
            rotation: rotation::RotationWindow::new(),
            rotation_iconed: false,
            rotation_build: None,
            rotation_window: Placed::default(),
            harness_clipboard: harness.is_some().then(String::new),
            pob_config: pob_config::PobConfig::new(),
            pob_config_iconed: false,
            pob_config_build: None,
            pob_config_window: Placed::default(),
            skills: skills::Skills::new(),
            skills_iconed: false,
            skills_build: None,
            skills_window: Placed::default(),
            items: items::Items::new(),
            items_iconed: false,
            items_build: None,
            items_window: Placed::default(),
            pob_tree: tree::Tree::new(),
            pob_tree_iconed: false,
            pob_tree_build: None,
            pob_tree_window: Placed::default(),
            build_win: build::BuildWindow::new(),
            build_win_iconed: false,
            build_win_build: None,
            build_win_window: Placed::default(),
            optimizer: optimizer::Optimizer::new(),
            optimizer_run: None,
            optimizer_iconed: false,
            optimizer_build: None,
            optimizer_window: Placed::default(),
            checked_items: CheckedItems::default(),
            session,
            travels: travel::shared(&ctx),
            login: login::Login::default(),
            renewed: None,
            next_alert: 1,
            menu_button: Floating::default(),
            menu_open: false,
            menu_clicked: None,
            menu_pressed: false,
            market_clicked: None,
            panel_grab: None,
            settings_clicked: None,
            settings_to_front: false,
            settings_window: Placed::default(),
            look: None,
            look_stale: false,
            zoom: 1.0,
            look_frames: None,
            market_iconed: false,
            market_window: Placed::default(),
            pob: crate::pob::Watched::default(),
            imported_for: None,
            exe: None,
            restart_pending: false,
            restart_now: false,
            calc: {
                let waker = ctx.clone();
                crate::pob_calc::Service::new(move || waker.request_repaint())
            },
            importer,
            pob_copy_first: false,
        };
        app.refresh_look(&ctx);
        app.market.history = history;
        app.market.baselines = std::fs::read_to_string(app.paths.cache_dir.join("alerts.json"))
            .map(|j| pricer_core::alerts::Baselines::from_json(&j))
            .unwrap_or_default();
        if let Some(job) = job {
            let anchor = Anchor {
                area: win::work_area_at(job.at.0, job.at.1),
            };
            match job.market {
                Some(tab) => {
                    app.market.open = true;
                    app.market.show_tab(tab);
                    app.open = Some(Open::new(0, None, Content::Market, anchor));
                }
                None => app.price_text_at(job.text.clone(), anchor),
            }
            app.preview = Some(preview::State::new(job));
            return Ok(app);
        }
        // The Settings' hint for the game folder, found beside the app.
        settings::look_for_game();
        // The campaign tracker follows the game's log from the start, so a
        // reward got while its window is closed is ticked too.
        app.campaign.start(
            &ctx,
            config.game_dir.clone(),
            app.paths.cache_dir.clone(),
            !app.paths.user_data_read_only,
            // GGG's character answer, for the bonuses: never in a scripted
            // run, nor on files kept read-only.
            config
                .contact()
                .filter(|_| harness.is_none() && !app.paths.user_data_read_only)
                .map(str::to_owned),
        );
        if harness.is_some() {
            app.harness = harness;
            return Ok(app);
        }
        app.register_hotkey(&config.hotkey);
        // Get Path of Building started and the build loaded now, so the
        // first price check doesn't wait for it.
        if app.pob.current(&crate::pob::place()).is_some()
            && let Some(path) = app.pob.path()
        {
            app.calc.ask(crate::pob_calc::Job {
                id: 0,
                calc_dir: app.paths.cache_dir.join("pob-calc"),
                build: path.to_owned(),
                item: None,
                skill: String::new(),
                trader: None,
            });
        }
        // After the build in use is found: a plan kept on it holds the
        // import back.
        app.import_if_due(&ctx, &config);
        app.exe = std::env::current_exe()
            .ok()
            .filter(|exe| !crate::self_update::is_dev_build(exe));
        if !scripted {
            let shared = Arc::clone(&shared);
            let cache_dir = app.paths.cache_dir.clone();
            worker.auto_pob_update(move || {
                let config = shared.config.lock().unwrap().clone();
                // The first copy is fetched even with updates off: without it
                // the app has no numbers at all, and it asks nobody to
                // install PoB. Turning updates off keeps the copy there is.
                let wanted = config.auto_update || crate::pob_copy::in_use(&cache_dir).is_none();
                (config.contact_email, wanted)
            });
        }
        if let Some(exe) = &app.exe {
            let shared = Arc::clone(&shared);
            worker.auto_update(
                move || {
                    let config = shared.config.lock().unwrap();
                    (config.contact_email.clone(), config.auto_update)
                },
                exe.clone(),
            );
        }
        if crate::self_update::JUST_UPDATED.load(Ordering::Relaxed) {
            let from = crate::self_update::FROM_VERSION.get().cloned();
            app.updated(&config.contact_email, from, pricer_net::VERSION);
        }
        spawn_front_thread(Arc::clone(&shared), ctx.clone());
        spawn_clipboard_thread(Arc::clone(&shared), Arc::clone(&worker));
        spawn_hotkey_thread(shared, worker, ctx.clone());
        if config.contact().is_none() {
            app.settings = Some(settings::Settings::new(
                &config,
                app.session.is_some(),
                &app.paths.cache_dir,
            ));
        }
        tracing::info!(hotkey = %config.hotkey, "poe2-pricer is running; the tray icon has its menu");
        Ok(app)
    }

    /// Makes `text` the hotkey. The old one is let go only once the new one
    /// works: a typo, or a hotkey another program holds, leaves the old in
    /// place (and says why). Whether the new one is in place.
    fn register_hotkey(&mut self, text: &str) -> bool {
        let ok = self.try_hotkey(text);
        tracing::info!("{}", self.hotkey_status);
        ok
    }

    fn try_hotkey(&mut self, text: &str) -> bool {
        let Some(manager) = &self.hotkeys else {
            self.hotkey_status = "Global hotkeys are unavailable.".into();
            return false;
        };
        // Windows fires a hotkey on injected keys too: as the copy keys, each
        // copy would press it again, without end (rule 1).
        if pricer_core::config::is_copy_keys(text) {
            self.hotkey_status =
                format!("Hotkey {text} can't be used: it is the copy keys the app sends.");
            return false;
        }
        let hotkey = match text.parse::<HotKey>() {
            Ok(hotkey) => hotkey,
            Err(e) => {
                self.hotkey_status = format!("Hotkey {text:?} is not understood: {e}");
                return false;
            }
        };
        // And as the parser reads it, whatever the spelling.
        let copy_keys = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyC);
        if hotkey.id() == copy_keys.id() {
            self.hotkey_status =
                format!("Hotkey {text} can't be used: it is the copy keys the app sends.");
            return false;
        }
        // The same keys written another way: already in place.
        if self.hotkey.is_some_and(|old| old.id() == hotkey.id()) {
            self.hotkey_status = format!("Hotkey {text} is ready.");
            return true;
        }
        if let Err(e) = manager.register(hotkey) {
            self.hotkey_status =
                format!("Hotkey {text} could not be registered (in use by another program?): {e}");
            return false;
        }
        if let Some(old) = self.hotkey.replace(hotkey) {
            let _ = manager.unregister(old);
        }
        self.shared.hotkey_id.store(hotkey.id(), Ordering::Relaxed);
        self.hotkey_status = format!("Hotkey {text} is ready.");
        true
    }

    fn config(&self) -> Config {
        self.shared.config.lock().unwrap().clone()
    }

    /// Keeps the windows' hotkeys registered while the game (or one of our
    /// windows) is in front, and only then, so they never take keys from
    /// another program; opens or closes the windows whose hotkey was
    /// pressed.
    fn keep_window_hotkeys(&mut self) {
        let Some(manager) = &self.hotkeys else {
            return;
        };
        let config = self.config();
        let in_front = self.shared.game_in_front.load(Ordering::Relaxed);
        let wanted: Option<Vec<String>> = in_front.then(|| {
            config
                .window_hotkeys()
                .iter()
                .map(|(_, keys)| keys.trim().to_owned())
                .collect()
        });
        if wanted != self.window_hotkeys_for {
            for old in self.window_hotkeys.drain(..) {
                let _ = manager.unregister(old);
            }
            let mut ids = Vec::new();
            let mut problems = Vec::new();
            for (entry, keys) in menu::Entry::ALL.into_iter().zip(wanted.iter().flatten()) {
                if keys.is_empty() {
                    continue;
                }
                // The price hotkey is the price hotkey (Settings refuse it).
                let hotkey = match keys.parse::<HotKey>() {
                    Ok(h) if self.hotkey.is_some_and(|p| p.id() == h.id()) => {
                        problems.push(format!("{keys} is the price hotkey"));
                        continue;
                    }
                    Ok(h) => h,
                    Err(e) => {
                        problems.push(format!("{keys} is not understood: {e}"));
                        continue;
                    }
                };
                match manager.register(hotkey) {
                    Ok(()) => {
                        ids.push((hotkey.id(), entry));
                        self.window_hotkeys.push(hotkey);
                    }
                    Err(e) => problems.push(format!(
                        "{keys} ({}) could not be registered: {e}",
                        entry.label()
                    )),
                }
            }
            if wanted.is_some() {
                self.window_hotkey_status = problems.join("; ");
                if !problems.is_empty() {
                    tracing::warn!(problems = %self.window_hotkey_status, "window hotkeys");
                }
            }
            *self.shared.window_keys.lock().unwrap() = ids;
            self.window_hotkeys_for = wanted;
        }
        let pressed = std::mem::take(&mut *self.shared.window_pressed.lock().unwrap());
        for entry in pressed {
            {
                tracing::debug!(window = entry.label(), "window hotkey");
                self.menu_pick(entry);
            }
        }
    }

    /// Uses this config from now on, in memory (a harness `config` step).
    fn set_config(&mut self, config: Config) {
        crate::pob_calc::set_patches_off(&config.pob_patches_off);
        *self.shared.config.lock().unwrap() = config.clone();
        self.worker.reload(&config);
        self.market.pricer_rebuilt();
        self.craft.settings_changed();
        self.look_stale = true;
        // The worker checks the art again for the new config.
        self.look_frames = None;
    }

    /// Sends the "Travel to Hideout" presses made last frame, with the
    /// saved session; tells the buttons whether there is one.
    fn send_travels(&mut self) {
        let presses = {
            let mut travels = self
                .travels
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            travels.session_saved = self.session.is_some();
            travels.take_presses()
        };
        for press in presses {
            match &self.session {
                Some(session) => self.worker.travel(press, session.clone()),
                // Forgotten between the press and now.
                None => self
                    .travels
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .answered(
                        &press.result.id,
                        Err("log in to pathofexile.com first (Settings)".into()),
                    ),
            }
        }
    }

    /// Says where the login window stands by the Travel buttons.
    fn say_login(&self, state: travel::LoginState) {
        self.travels
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_login(state);
    }

    /// Opens the login window when a Travel press needs one (no session, or
    /// the site no longer takes it), and takes what an open one brought.
    fn follow_login(&mut self, ctx: &egui::Context) {
        let asked = self
            .travels
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take_login_ask();
        if asked {
            let just_renewed = self.renewed.is_some_and(|t| t.elapsed() < RENEWED_LATELY);
            if self.session.is_some() && just_renewed {
                self.say_login(travel::LoginState::Failed(
                    "you just logged in, but the trade site still doesn't let you travel to \
                     this listing. Try another, or \"Travel to Hideout\" on the site itself."
                        .into(),
                ));
            } else {
                self.open_login(ctx);
            }
        }
        let Some(ended) = self.login.poll() else {
            return;
        };
        let (state, status) = match ended {
            login::Ended::LoggedIn(session) => match self.keep_session(session) {
                Ok(kept) => {
                    self.renewed = Some(Instant::now());
                    (travel::LoginState::Renewed, format!("Logged in. {kept}"))
                }
                Err(e) => (travel::LoginState::Failed(e.clone()), e),
            },
            login::Ended::Closed => {
                let why = "the login window was closed before you were logged in.";
                (
                    travel::LoginState::Failed(why.into()),
                    "The login window was closed before you were logged in.".into(),
                )
            }
            login::Ended::Failed(e) => {
                let why = format!(
                    "the login window couldn't be used ({e}). You can paste your POESESSID in \
                     Settings instead."
                );
                (travel::LoginState::Failed(why.clone()), why)
            }
        };
        self.say_login(state);
        if let Some(settings) = &mut self.settings {
            settings.session_status = status;
        }
    }

    /// Opens the login window; what comes of it is taken by
    /// [`Self::follow_login`].
    fn open_login(&mut self, ctx: &egui::Context) {
        // Only a `"live"` harness run, whose session stays in memory, logs
        // in, and only at a stand-in; and never with the user's own browser
        // profile, which sits beside the user's own cache.
        let scripted = self.harness.is_some();
        let allowed = !scripted
            || self.harness.as_ref().is_some_and(Harness::live) && !self.paths.user_data_read_only;
        let waker = ctx.clone();
        let opened = if allowed {
            self.login.open(&self.paths.cache_dir, scripted, move || {
                waker.request_repaint();
            })
        } else {
            Err(anyhow::anyhow!("not in a harness run"))
        };
        let (state, status) = match opened {
            Ok(()) => (
                travel::LoginState::Open,
                "Log in in the window that opened: it closes by itself.".to_owned(),
            ),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "couldn't open the login window");
                let why = format!("couldn't open the login window: {e:#}");
                (travel::LoginState::Failed(why.clone()), why)
            }
        };
        self.say_login(state);
        if let Some(settings) = &mut self.settings {
            settings.session_status = status;
        }
    }

    /// Uses this session from now on, saved encrypted; in memory only in a
    /// `"live"` harness run (a stand-in on this machine), which shows what
    /// a new session does without touching the user's own. What to say.
    fn keep_session(&mut self, session: pricer_net::live::Session) -> Result<String, String> {
        let said = if self.harness.is_some() {
            "Kept for this harness run only."
        } else {
            session::save(&session::file(&self.paths.cache_dir), &session)
                .map_err(|e| format!("Could not save it: {e:#}"))?;
            "Saved, encrypted for your Windows account."
        };
        if replaces(self.session.as_ref(), &session) {
            self.stop_all_live("stopped: a new session was saved (Reopen uses it)");
        }
        self.session = Some(session);
        if let Some(settings) = &mut self.settings {
            settings.session_saved = true;
            settings.session_unreadable = None;
        }
        Ok(said.into())
    }

    fn handle(&mut self, message: ToUi) {
        match message {
            ToUi::Started { id, item, anchor } => {
                // Any check started after "Open on trade site" is the one
                // asked for (the next started is the only one: a check
                // replaces the one before).
                self.open_site_for = std::mem::take(&mut self.open_site_next).then_some(id);
                self.checked_items.started(id, (*item).clone());
                self.open = Some(Open::new(id, Some(*item), Content::Pricing, anchor));
            }
            ToUi::Checked { id, result } => {
                match &result {
                    Ok(Check::Ninja(q)) => self.record(
                        id,
                        pricer_core::history::Found::Ninja {
                            each: q.each.clone(),
                            stack: q.stack.clone(),
                        },
                    ),
                    Ok(Check::Trade(q)) => self.record_trade(id, q),
                    Err(_) => {}
                }
                if self.open_site_for == Some(id) {
                    self.open_site_for = None;
                    if let Ok(Check::Trade(q)) = &result {
                        self.open_link(q.url.clone());
                    }
                }
                if let Some(open) = self.open.as_mut().filter(|o| o.id == id) {
                    open.content = match result {
                        Ok(Check::Ninja(quote)) => Content::Ninja {
                            quote,
                            bulk: Bulk::NotAsked,
                            min_stock: 0,
                            searching: false,
                            failed: None,
                        },
                        Ok(Check::Trade(q)) => Content::Trade {
                            plan: Box::new(q.plan.clone()),
                            quote: q,
                            searching: false,
                            failed: None,
                        },
                        Err(e) => Content::Error(Failure::of(&e)),
                    };
                }
            }
            ToUi::Planned { id, plan } => {
                if let Some(open) = self.open.as_mut().filter(|o| o.id == id) {
                    open.content = Content::Planned {
                        plan,
                        searching: false,
                        failed: None,
                    };
                }
            }
            ToUi::Searched { id, result } => {
                if let Ok(q) = &result {
                    self.record_trade(id, q);
                }
                if let Some(open) = self.open.as_mut().filter(|o| o.id == id) {
                    // A check that waited for Search had no listings to take
                    // the item's picture from.
                    if matches!(open.art, Art::None)
                        && let (Some(item), Ok(q)) = (&open.item, &result)
                        && let Some(art) =
                            pricer_core::items::art_in_listings(item, &q.summary.listings)
                    {
                        open.art = Art::Waiting;
                        self.worker.item_art(id, art.to_owned());
                    }
                    searched(&mut open.content, result);
                }
            }
            ToUi::Bulk { id, result } => {
                if let Some(Open {
                    content: Content::Ninja { bulk, .. },
                    ..
                }) = self.open.as_mut().filter(|o| o.id == id)
                {
                    *bulk = match result {
                        Ok(quote) => Bulk::Got { quote, tab: 0 },
                        Err(e) => Bulk::Failed(e.to_string()),
                    };
                }
            }
            ToUi::Failed { anchor, message } => {
                self.open = Some(Open::new(
                    0,
                    None,
                    Content::Error(Failure::new(message)),
                    anchor,
                ));
            }
            ToUi::CraftData(result) => self.craft.loaded(result),
            ToUi::CraftPrice { n, result } => self.craft.priced(
                n,
                result
                    .map(|c| craft::Price::of(&c))
                    .map_err(|e| e.to_string()),
            ),
            ToUi::IconsReady => {
                self.icons.forget();
                gem_icons::forget();
            }
            ToUi::GameUiReady => {
                self.look_stale = true;
                self.look_frames = Some(0);
            }
            ToUi::Market {
                tab,
                made_for,
                result,
            } => self.market.answered_for(tab, made_for, result),
            ToUi::GemPriced {
                name,
                setting,
                result,
            } => self.gem_scan.answered(&name, &setting, result),
            ToUi::TraderFound { id, result } => self.trader.found(id, result.map(|f| *f)),
            ToUi::TraderStats(result) => self.trader.stats_answered(result),
            ToUi::TraderListingPage { slot, result } if slot == OPTIMIZER_LISTING => match result {
                Ok(url) => self.market_use(market::MarketUse::Open(url)),
                Err(e) => self.optimizer.open_failed = Some(e),
            },
            ToUi::TraderListingPage { slot, result } => {
                if let Some(url) = self.trader.listing_page(&slot, result) {
                    self.market_use(market::MarketUse::Open(url));
                }
            }
            ToUi::Update(result) => {
                let current = pricer_net::VERSION;
                let mut offer = None;
                let note = match result {
                    Ok(Some(r)) if pricer_core::update::is_newer(&r.tag_name, current) => {
                        let note = format!("Version {} is out (you have {current}).", r.tag_name);
                        let url = r.html_url.clone();
                        if self.exe.is_some() && pricer_core::update::exe_asset(&r).is_some() {
                            offer = Some(r);
                        }
                        (note, Some(url))
                    }
                    Ok(Some(_)) => (format!("You have the newest version ({current})."), None),
                    Ok(None) => (
                        "No public release found: GitHub shows releases of a private \
                         repository only to its members when signed in."
                            .to_owned(),
                        None,
                    ),
                    Err(e) => (format!("Couldn't check for updates: {e}"), None),
                };
                let config = self.config();
                let settings = self.settings.get_or_insert_with(|| {
                    settings::Settings::new(&config, self.session.is_some(), &self.paths.cache_dir)
                });
                settings.update_note = Some(note);
                settings.update_offer = offer;
            }
            ToUi::Installed { version, asked } => {
                self.restart_pending = true;
                if let Some(settings) = &mut self.settings {
                    settings.update_offer = None;
                    settings.update_note = Some((
                        format!("Version {version} is installed; the app restarts into it."),
                        None,
                    ));
                }
                self.restart_now = asked;
            }
            ToUi::Shared(link) => self.build_win.shared(link),
            ToUi::UniquePrices(prices) => {
                // Asked for by either: each takes them only while it waits
                // for them.
                self.trader.priced(&prices);
                if self.optimizer.awaits_prices() {
                    self.optimizer.priced(prices);
                }
            }
            ToUi::ReleaseNotes(notes) => {
                if let Some(Open {
                    content:
                        Content::Notice {
                            notes: shown,
                            until,
                            ..
                        },
                    ..
                }) = &mut self.open
                    && !notes.is_empty()
                {
                    *shown = notes;
                    *until = (*until).max(Instant::now() + crate::self_update::NOTES_FOR);
                }
            }
            ToUi::PobCopy { note, first } => {
                self.pob_copy_first |= first;
                if let Some(settings) = &mut self.settings {
                    settings.update_note = Some((note, None));
                    settings.pob_copy = settings::pob_copy_line(&self.paths.cache_dir);
                }
            }
            ToUi::InstallFailed(e) => {
                if let Some(settings) = &mut self.settings {
                    settings.update_note = Some((format!("Couldn't update: {e}"), None));
                }
            }
            // Taken before `handle` (see `ui`).
            ToUi::Travel { .. } => {}
            ToUi::Live { alert, run, event } => {
                if let Some(a) = self.market.live.iter_mut().find(|a| a.id == alert) {
                    a.heard(run, event);
                }
            }
            ToUi::SocketPrices { id, prices } => {
                if let Some(s) = self
                    .open
                    .as_mut()
                    .filter(|o| o.id == id)
                    .and_then(|o| o.sockets.as_mut())
                {
                    s.prices = Some(prices);
                }
            }
            ToUi::ItemArt { id, art } => {
                if let Some(open) = self.open.as_mut().filter(|o| o.id == id) {
                    open.art = art.map_or(Art::None, Art::Shown);
                }
            }
        }
    }

    /// Closes the panel: its window goes back off-screen here, whatever
    /// closed it (a hotkey press is handled before the panel is drawn).
    fn close(&mut self) {
        let Some(open) = self.open.take() else { return };
        if let Some(window) = self.window {
            win::place(window, IDLE_POS, IDLE_POS, 1, 1);
        }
        if open.keyboard
            && let Some(game) = self.game
        {
            win::activate(game);
        }
    }

    /// Nothing the user is looking at or waiting on: a restart loses nothing.
    fn idle(&self) -> bool {
        restart_waits_for(
            &self.menu_rows(),
            self.open.is_some(),
            self.market.live.iter().any(market::LiveAlert::running),
            self.optimizer_run.is_some(),
            self.importer.busy(),
            self.pob_tree.finishing(),
        )
        .is_none()
    }

    /// Starts the installed release and quits; it waits for this process
    /// to end before taking the hotkey and the tray.
    fn restart(&mut self, ctx: &egui::Context) {
        self.restart_pending = false;
        let Some(exe) = &self.exe else { return };
        let args = crate::self_update::restart_args(
            std::env::args_os().skip(1),
            std::process::id(),
            pricer_net::VERSION,
        );
        match std::process::Command::new(exe).args(args).spawn() {
            Ok(_) => {
                tracing::info!("restarting into the update");
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            // It runs from the next start instead.
            Err(e) => tracing::warn!(error = %e, "could not start the update"),
        }
    }

    fn menu_event(&mut self, ctx: &egui::Context, event: &MenuEvent) {
        let id = &event.id;
        if *id == self.menu.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if *id == self.menu.settings {
            self.open_settings();
        } else if *id == self.menu.reload {
            self.worker.forget_trade_lists();
            self.worker.reload(&self.config());
            self.market.pricer_rebuilt();
            self.craft.settings_changed();
            tracing::info!("data reloaded");
        } else if *id == self.menu.logs {
            if let Err(e) = open::that_detached(&self.paths.log_dir) {
                tracing::warn!(error = %e, "could not open the logs folder");
            }
        } else if *id == self.menu.update {
            let contact = self.config().contact_email.clone();
            self.worker.check_update(contact);
        } else if *id == self.menu.price_clipboard {
            self.price_text(clipboard_text().unwrap_or_default());
        } else if *id == self.menu.market {
            self.market.open = !self.market.open;
        } else if *id == self.menu.campaign {
            self.campaign.open = !self.campaign.open;
        } else if *id == self.menu.trader {
            self.trader.open = !self.trader.open;
        } else if *id == self.menu.sheet {
            self.sheet.open = !self.sheet.open;
        } else if *id == self.menu.calcs {
            self.calcs.open = !self.calcs.open;
        } else if *id == self.menu.rotation {
            self.rotation.open = !self.rotation.open;
        } else if *id == self.menu.pob_config {
            self.pob_config.open = !self.pob_config.open;
        } else if *id == self.menu.skills {
            self.skills.open = !self.skills.open;
        } else if *id == self.menu.items {
            self.items.open = !self.items.open;
        } else if *id == self.menu.pob_tree {
            self.pob_tree.open = !self.pob_tree.open;
        } else if *id == self.menu.build_win {
            self.build_win.open = !self.build_win.open;
        } else if *id == self.menu.optimizer {
            self.optimizer.open = !self.optimizer.open;
        }
    }

    /// Says the app was updated (from `from`, when known) to `to`, and asks
    /// GitHub for what changed since, to show in the notice.
    fn updated(&mut self, contact_email: &str, from: Option<String>, to: &str) {
        let version = to.trim_start_matches(['v', 'V']);
        self.notice(
            format!("Updated to version {version}."),
            Some(format!(
                "https://github.com/{}/releases/tag/v{version}",
                pricer_net::update::REPO,
            )),
        );
        // Rule 5: nothing is asked without a contact.
        if !contact_email.is_empty() {
            self.worker
                .release_notes(contact_email.to_owned(), from, version.to_owned());
        }
    }

    /// Shows a word from the app in the panel (unless a panel is open),
    /// for [`NOTICE_FOR`](crate::self_update::NOTICE_FOR).
    fn notice(&mut self, text: String, url: Option<String>) {
        if self.open.is_some() {
            return;
        }
        let (x, y) = win::cursor();
        let anchor = Anchor {
            area: win::work_area_at(x, y),
        };
        let until = Instant::now() + crate::self_update::NOTICE_FOR;
        self.open = Some(Open::new(
            0,
            None,
            Content::Notice {
                text,
                url,
                notes: Vec::new(),
                until,
            },
            anchor,
        ));
    }

    /// Why there is no build and how the app makes one, for a window.
    fn no_build(&self) -> String {
        crate::pob::no_build_advice(self.pob.problem.as_deref(), self.importer.account.is_some())
    }

    /// Import pressed in a build window: the character is imported, or the
    /// Settings open for the sign-in it needs. (A scripted run is never
    /// signed in, so it never imports.)
    fn import_pressed(&mut self, ctx: &egui::Context, config: &Config) {
        if self.importer.account.is_some() && self.harness.is_none() {
            let req = self.import_request(config);
            let waker = ctx.clone();
            self.importer.import(req, move || waker.request_repaint());
        } else {
            self.open_settings();
        }
    }

    /// The app's first copy of Path of Building is in: whatever waited for
    /// it goes ahead. The windows and the open panel ask again (they show
    /// why there were no numbers), and the character is imported.
    fn first_pob_copy(&mut self, ctx: &egui::Context) {
        self.pob_windows_changed();
        if let Some(open) = self.open.as_mut() {
            open.pob = None;
        }
        let config = self.config();
        self.import_on_switch(ctx, &config);
        self.import_if_due(ctx, &config);
    }

    /// What an import is asked with: the config's PoB settings.
    fn import_request(&self, config: &Config) -> crate::pob_import::Request {
        crate::pob_import::Request {
            contact_email: config.contact_email.clone(),
            cache_dir: self.paths.cache_dir.clone(),
            pob_build: crate::pob::place(),
            // Always the one playing: no setting names another.
            character: String::new(),
            playing: self.pob.playing.clone().filter(|n| !n.trim().is_empty()),
            file: None,
            tree: true,
        }
    }

    /// Asks the PoB helper to change the plan on the build in use (an
    /// edit, undo or redo; a save or drop), for the panel `id`; false
    /// with no build. The panel compares again once it's done.
    fn ask_plan(&mut self, id: u64, ask: crate::pob_calc::TraderAsk) -> bool {
        let config = self.config();
        let Some(path) = self.pob.path().map(std::path::Path::to_owned) else {
            return false;
        };
        self.calc.ask(crate::pob_calc::Job {
            id: PLAN | id,
            calc_dir: self.paths.cache_dir.join("pob-calc"),
            build: path,
            item: None,
            skill: config.pob_skill.clone(),
            trader: Some(ask),
        });
        true
    }

    /// The build follows the character playing: when the game's log says
    /// another character is playing, they are imported into their own
    /// build at once (made if they have none), not at the next due import.
    /// The first character seen at start is imported only when they have
    /// no build yet (the due import keeps theirs fresh).
    fn import_on_switch(&mut self, ctx: &egui::Context, config: &Config) {
        let playing = self.pob.playing.clone().filter(|n| !n.trim().is_empty());
        if playing.is_none() || playing == self.imported_for {
            return;
        }
        if self.harness.is_some()
            || self.preview.is_some()
            || config.contact().is_none()
            || self.importer.account.is_none()
            || self.importer.busy()
            // Nothing to import with yet: `first_pob_copy` comes back here.
            || crate::pob_calc::not_fetched(&self.paths.cache_dir)
        {
            return;
        }
        let first = self.imported_for.is_none();
        self.imported_for.clone_from(&playing);
        let name = playing.unwrap_or_default();
        let theirs = self.pob.theirs(&crate::pob::place(), &name).map(|t| t.0);
        let has_build = theirs.is_some();
        if first && has_build {
            return;
        }
        // Their build has a plan: the import waits until it's saved or
        // dropped (Ches's choice), as the due import does.
        if theirs
            .is_some_and(|p| crate::pob_calc::has_plan(&self.paths.cache_dir.join("pob-calc"), &p))
        {
            return;
        }
        tracing::info!(character = %name, has_build, "another character playing: importing them");
        let req = self.import_request(config);
        let waker = ctx.clone();
        self.importer.import(req, move || waker.request_repaint());
    }

    /// Imports the character into the PoB build by itself, when signed in
    /// and `pob_import_minutes` have passed since the last (never in a
    /// scripted run, which is never signed in).
    fn import_if_due(&mut self, ctx: &egui::Context, config: &Config) {
        if self.harness.is_some()
            || self.preview.is_some()
            || config.contact().is_none()
            || !self.importer.due(config.pob_import_minutes)
            // As above: a failed try now would put off the real one.
            || crate::pob_calc::not_fetched(&self.paths.cache_dir)
            // A plan on the build: the import waits (it would bring the
            // game's state in under it), whether open in the helper or
            // kept from an earlier run and not loaded yet.
            || crate::pob_calc::import_waits(
                self.calc.plan_open(),
                &self.paths.cache_dir.join("pob-calc"),
                self.pob.path(),
            )
        {
            return;
        }
        let req = self.import_request(config);
        let waker = ctx.clone();
        self.importer.import(req, move || waker.request_repaint());
    }

    /// Prices item text given by hand (the clipboard, or Settings' test box).
    /// Opens a link in the browser; a harness run notes it instead.
    fn open_link(&mut self, url: String) {
        if let Some(harness) = &mut self.harness {
            harness.opened(url);
        } else if let Err(e) = open::that_detached(&url) {
            tracing::warn!(error = %e, "could not open the browser");
        }
    }

    fn price_text(&self, text: String) {
        // A harness run opens panels where its script says, not by the mouse.
        let (x, y) = self.harness.as_ref().map_or_else(win::cursor, Harness::at);
        let anchor = Anchor {
            area: win::work_area_at(x, y),
        };
        self.price_text_at(text, anchor);
    }

    /// Prices item text, opening the panel by `anchor`.
    fn price_text_at(&self, text: String, anchor: Anchor) {
        match pricer_core::parse(&text) {
            Ok(item) => self.worker.check(item, anchor),
            Err(e) => self.worker.fail(
                anchor,
                format!("That isn't an item's text ({e}). Copy one in game with Ctrl+Alt+C."),
            ),
        }
    }

    /// Draws the panel, sizes and places its window, and applies the rules
    /// that close it.
    fn show_panel(&mut self, ui: &mut egui::Ui) {
        let Some(window) = self.window else { return };
        let ctx = ui.ctx().clone();
        let harnessed = self.harness.is_some();
        let stage = self.stage;
        let force_tooltip = self.preview.as_ref().and_then(|p| p.job().hover_row);
        let config = self.config();
        let import_failed = self
            .importer
            .status
            .strip_prefix("Import failed: ")
            .map(str::to_owned);
        let import_signed_in = self.importer.account.is_some();
        let import_busy = self.importer.busy();
        let menu_rows = self
            .open
            .as_ref()
            .is_some_and(|o| matches!(o.content, Content::Menu))
            .then(|| self.menu_rows());
        let Some(open) = self.open.as_mut() else {
            return;
        };
        let waystone = open.item.as_ref().and_then(|i| {
            pricer_core::waystone::check(i, &config.waystone_avoid, &config.waystone_want)
        });
        // Against the PoB build's gear, once a panel: the build is read
        // again here when PoB has saved it since.
        if open.yours.is_none()
            && let Some(item) = &open.item
        {
            let build = self.pob.current(&crate::pob::place());
            open.yours = Some(
                build
                    .as_ref()
                    .map(|b| pricer_core::pob::compare(item, b))
                    .unwrap_or_default(),
            );
            open.pob_saved = build
                .as_ref()
                .and(self.pob.path().zip(self.pob.saved()))
                .map(|(path, saved)| {
                    crate::pob::saved_note(path, saved, std::time::SystemTime::now())
                });
            open.pob_plan = self.pob.path().is_some_and(|p| {
                crate::pob_calc::has_plan(&self.paths.cache_dir.join("pob-calc"), p)
            });
            // And PoB's own calculation, for an item a slot of the build takes.
            let slotted = pricer_core::category::trade_category(item)
                .is_some_and(|c| !pricer_core::pob::slots_for(c).is_empty());
            if let (true, Some(path)) = (slotted && build.is_some(), self.pob.path()) {
                open.pob = Some(panel::PobCalc::Asking);
                self.calc.ask(crate::pob_calc::Job {
                    id: open.id,
                    calc_dir: self.paths.cache_dir.join("pob-calc"),
                    build: path.to_owned(),
                    item: Some(item.copied.clone()),
                    skill: config.pob_skill.clone(),
                    trader: None,
                });
            }
        }

        // An item's price check, with the game's look on, is framed as the
        // game frames an item's tooltip (Ches's ask, 2026-12-19): square
        // corners, a near-black body and an edge in the rarity's colour.
        // Every other window drawn in the panel (the Market, the menu, the
        // PoB windows) keeps the rounded gold-edged frame it had.
        let tooltip = open
            .item
            .as_ref()
            .filter(|_| {
                matches!(
                    open.content,
                    Content::Pricing
                        | Content::Error(_)
                        | Content::Ninja { .. }
                        | Content::Planned { .. }
                        | Content::Trade { .. }
                )
            })
            .filter(|_| look::current(&ctx).is_some())
            .map(|item| look::dress(&item.rarity));
        let frame = match tooltip {
            // Opaque: even a little see-through lets bright game text show.
            Some(dress) => egui::Frame::new()
                .fill(Color32::from_rgb(8, 8, 10))
                .stroke(egui::Stroke::new(1.0, look::edge(dress)))
                .corner_radius(0.0)
                .inner_margin(10.0),
            None => egui::Frame::new()
                .fill(Color32::from_rgb(18, 18, 22))
                .stroke(egui::Stroke::new(1.0, Color32::from_rgb(120, 96, 50)))
                .corner_radius(8.0)
                .inner_margin(10.0),
        };
        // Laid out with room to spare below, not in the window's height: the
        // window is sized to the panel, so a panel limited by the window (the
        // listings' scroll area shrinks to fit) would never grow.
        // The screen it is on, by its saved place.
        let ppp = ctx.pixels_per_point();
        let saved = (config.panel_x, config.panel_y);
        let area = win::work_area_at(saved.0, saved.1)
            .or(open.anchor.area)
            .unwrap_or(win::Area {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            });
        // At most as wide as that screen: a panel wider (a high UI scale)
        // scrolls across (a scroll bar below it, or shift and the wheel).
        let screen_width = (area.right - area.left).max(1) as f32 / ppp;
        let room = egui::Rect::from_min_size(
            ui.max_rect().min + egui::vec2(0.0, open.pad),
            egui::vec2(screen_width, PANEL_ROOM),
        );
        let shown = ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
            // A solid bar, shown whenever it scrolls: a floating one hides
            // until hovered, and nothing would say the panel goes on.
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::horizontal()
                .id_salt("panel across")
                .show(ui, |ui| {
                    frame.show(ui, |ui| {
                        ui.set_width(panel::WIDTH);
                        if matches!(open.content, Content::Market) {
                            // The title, and the gear the window's bar has.
                            let gear = ui
                                .horizontal(|ui| {
                                    panel::drag_title(
                                        ui,
                                        egui::RichText::new("Market at a glance")
                                            .strong()
                                            .size(15.0),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| title_bar::settings_gear(ui).clicked(),
                                    )
                                    .inner
                                })
                                .inner;
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            self.market_clicked =
                                market::contents(ui, &mut self.market, &mut self.icons, 560.0);
                            if gear {
                                self.market_clicked = Some(market::MarketUse::Settings);
                            }
                            return None;
                        }
                        if let Some(rows) = &menu_rows {
                            panel::drag_title(ui, egui::RichText::new("Menu").strong().size(15.0));
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            // The button as it shows over the game (twice
                            // its size), to look at in a harness picture.
                            let size = egui::Vec2::from(menu::BUTTON_SIZE) * 2.0;
                            let (rect, response) =
                                ui.allocate_exact_size(size, egui::Sense::hover());
                            menu::paint_button(ui, rect, &response, false);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            self.menu_clicked = menu::contents(ui, rows);
                            return None;
                        }
                        if matches!(open.content, Content::Trader) {
                            panel::drag_title(
                                ui,
                                egui::RichText::new(trader::WINDOW_TITLE)
                                    .strong()
                                    .size(15.0),
                            );
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            trader::contents(ui, &mut self.trader, CRAFT_PANEL_HEIGHT);
                            return None;
                        }
                        if matches!(open.content, Content::Optimizer) {
                            panel::drag_title(
                                ui,
                                egui::RichText::new(optimizer::WINDOW_TITLE)
                                    .strong()
                                    .size(15.0),
                            );
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            optimizer::contents(
                                ui,
                                &mut self.optimizer,
                                &mut self.gems,
                                CRAFT_PANEL_HEIGHT,
                            );
                            self.optimizer.typing = ui.ctx().text_edit_focused();
                            return None;
                        }
                        if matches!(open.content, Content::Build) {
                            panel::drag_title(
                                ui,
                                egui::RichText::new(build::WINDOW_TITLE).strong().size(15.0),
                            );
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            build::contents(ui, &mut self.build_win, CRAFT_PANEL_HEIGHT);
                            return None;
                        }
                        if matches!(open.content, Content::Tree) {
                            panel::drag_title(
                                ui,
                                egui::RichText::new(tree::WINDOW_TITLE).strong().size(15.0),
                            );
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            tree::contents(ui, &mut self.pob_tree, CRAFT_PANEL_HEIGHT);
                            return None;
                        }
                        if matches!(open.content, Content::Items) {
                            panel::drag_title(
                                ui,
                                egui::RichText::new(items::WINDOW_TITLE).strong().size(15.0),
                            );
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            items::contents(ui, &mut self.items, CRAFT_PANEL_HEIGHT);
                            return None;
                        }
                        if matches!(open.content, Content::Skills) {
                            panel::drag_title(
                                ui,
                                egui::RichText::new(skills::WINDOW_TITLE)
                                    .strong()
                                    .size(15.0),
                            );
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            skills::contents(ui, &mut self.skills, CRAFT_PANEL_HEIGHT);
                            return None;
                        }
                        if matches!(open.content, Content::PobConfig) {
                            panel::drag_title(
                                ui,
                                egui::RichText::new(pob_config::WINDOW_TITLE)
                                    .strong()
                                    .size(15.0),
                            );
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            pob_config::contents(ui, &mut self.pob_config, CRAFT_PANEL_HEIGHT);
                            return None;
                        }
                        if matches!(open.content, Content::Rotation) {
                            panel::drag_title(
                                ui,
                                egui::RichText::new(rotation::WINDOW_TITLE)
                                    .strong()
                                    .size(15.0),
                            );
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            rotation::contents(ui, &mut self.rotation, CRAFT_PANEL_HEIGHT);
                            return None;
                        }
                        if matches!(open.content, Content::Calcs) {
                            panel::drag_title(
                                ui,
                                egui::RichText::new(calcs::WINDOW_TITLE).strong().size(15.0),
                            );
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            calcs::contents(ui, &mut self.calcs, CRAFT_PANEL_HEIGHT);
                            return None;
                        }
                        if matches!(open.content, Content::Sheet) {
                            panel::drag_title(
                                ui,
                                egui::RichText::new(sheet::WINDOW_TITLE).strong().size(15.0),
                            );
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            sheet::contents(ui, &mut self.sheet, CRAFT_PANEL_HEIGHT);
                            return None;
                        }
                        if matches!(open.content, Content::LootFilter) {
                            panel::drag_title(
                                ui,
                                egui::RichText::new(loot_filter::WINDOW_TITLE)
                                    .strong()
                                    .size(15.0),
                            );
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            loot_filter::contents(ui, &mut self.loot_filter, CRAFT_PANEL_HEIGHT);
                            return None;
                        }
                        if matches!(open.content, Content::Campaign) {
                            panel::drag_title(
                                ui,
                                egui::RichText::new(campaign::WINDOW_TITLE)
                                    .strong()
                                    .size(15.0),
                            );
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            campaign::contents(ui, &mut self.campaign, CRAFT_PANEL_HEIGHT);
                            return None;
                        }
                        if matches!(open.content, Content::Craft) {
                            panel::drag_title(
                                ui,
                                egui::RichText::new(craft::WINDOW_TITLE).strong().size(15.0),
                            );
                            look::set_dress(ui.ctx(), None);
                            look::separator(ui);
                            egui::ScrollArea::vertical()
                                .id_salt("craft in panel")
                                .max_height(CRAFT_PANEL_HEIGHT)
                                .show(ui, |ui| {
                                    craft::contents(ui, &mut self.craft, &mut self.icons, 320.0)
                                });
                            return None;
                        }
                        if matches!(open.content, Content::Settings) {
                            let status =
                                hotkeys_status(&self.hotkey_status, &self.window_hotkey_status);
                            if let Some(s) = self.settings.as_mut() {
                                egui::ScrollArea::vertical()
                                    .max_height(SETTINGS_HEIGHT)
                                    .show(ui, |ui| {
                                        self.settings_clicked =
                                            Some(settings::contents(ui, s, &self.paths, &status));
                                    });
                            }
                            return None;
                        }
                        let art = match &open.art {
                            Art::Shown(art) => Some(art.as_str()),
                            Art::Waiting | Art::None => None,
                        };
                        look::set_dress(ui.ctx(), open.item.as_ref());
                        panel::draw(
                            ui,
                            open.item.as_ref(),
                            art,
                            &mut open.content,
                            &mut self.icons,
                            force_tooltip,
                            panel::Beside {
                                triage: open.triage.as_ref(),
                                sockets: open.sockets.as_ref(),
                                waystone: waystone.as_ref(),
                                yours: open.yours.as_deref().unwrap_or_default(),
                                pob_saved: open.pob_saved.as_deref(),
                                pob: open.pob.as_ref(),
                                import: panel::PobImport {
                                    signed_in: import_signed_in,
                                    busy: import_busy,
                                    failed: import_failed.clone(),
                                    plan: open.pob_plan,
                                    plan_failed: open.pob_plan_failed.clone(),
                                },
                            },
                        )
                    })
                })
        });
        let action = shown.inner.inner.inner;

        // Size the window to the panel (its scroll bar too), at its saved place.
        let panel_rect = shown.response.rect;
        let px = |points: f32| (points * ppp).ceil() as i32;
        let panel_size = (px(panel_rect.width()), px(panel_rect.height()));
        // Placed by the panel alone, so a tooltip never moves it (out from
        // under the pointer, which would close the tooltip and move it back);
        // kept on the screen nearest its saved place.
        let (x, y) = win::keep_inside(saved, panel_size, area);
        // A listing's tooltip can only be drawn inside the window: the window
        // grows down to hold it, as far as the screen goes, then up, with the
        // panel drawn lower in it so it stays where it is on the screen.
        let needed = panel::take_tooltip_bottom(&ctx).map(|b| px(b - panel_rect.min.y));
        // Growing up moves the window under a still pointer, and egui only
        // learns where the pointer now is a frame later: it sees another
        // row, whose tooltip wants other room, and the window would swing
        // between the two every frame. So the room is kept while the
        // pointer is over the window, and only grows.
        let hover = ctx.input(|i| i.pointer.hover_pos());
        let keep = keeps_room(hover, panel_rect, needed.is_some());
        let kept = if keep { open.room } else { None };
        let (above, height) = tooltip_room(needed, panel_size.1, y, area, kept);
        open.room = keep.then_some((above, height));
        let pad = above as f32 / ppp;
        if (pad - open.pad).abs() > 0.5 {
            // Draw this frame again with the panel where it belongs.
            open.pad = pad;
            ctx.request_discard("room for a listing's tooltip");
        }
        let (y, size) = (y - above, (panel_size.0, height));
        // Dragged by its title: it follows the cursor while the button is
        // held, and where it is let go is saved (the panel opens there from
        // then on). Not placed meanwhile, nor in the frame it is dropped:
        // the next frame places it from the saved place.
        if panel::take_drag(&ctx) && !harnessed {
            self.panel_grab = win::Grab::start(window, "the panel");
        }
        let dragging = match self.panel_grab.as_ref().map(win::Grab::follow) {
            None => false,
            Some(win::Grabbed::Moving(_)) => {
                ctx.request_repaint();
                true
            }
            Some(win::Grabbed::Dropped((x, y))) => {
                self.panel_grab = None;
                self.save_panel_position((x, y + above));
                ctx.request_repaint();
                true
            }
        };
        let Some(open) = self.open.as_mut() else {
            return;
        };
        if !dragging && open.placed != Some((x, y, size.0, size.1)) {
            tracing::debug!(w = size.0, h = size.1, "sizing the panel's window");
            win::place(window, x + stage.0, y + stage.1, size.0, size.1);
            open.placed = Some((x, y, size.0, size.1));
        }

        // A click keeps the panel open; it takes the keyboard (and the
        // foreground) from the game only while a text box is typed in, so
        // buttons, ticks and tabs leave the game in front.
        let (hovered, pressed) =
            ctx.input(|i| (i.pointer.hover_pos().is_some(), i.pointer.any_pressed()));
        if pressed && hovered {
            open.focused = true;
        }
        let typing = ctx.text_edit_focused();
        if typing != open.keyboard {
            open.keyboard = typing;
            // A harness drives egui only: the window never takes the foreground.
            if !harnessed {
                win::set_styles(window, !typing);
                match (typing, self.game) {
                    (true, _) => win::activate(window),
                    (false, Some(game)) => win::activate(game),
                    (false, None) => {}
                }
            }
        }

        let counting = match &open.content {
            Content::Pricing => true,
            Content::Error(f) => f.counting(),
            Content::Planned { failed, .. }
            | Content::Trade { failed, .. }
            | Content::Ninja { failed, .. } => failed.as_ref().is_some_and(Failure::counting),
            _ => false,
        };
        if counting {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if let Content::Notice { until, .. } = &mut open.content {
            // Not closed under the pointer: someone is reading it.
            if ctx.input(|i| i.pointer.has_pointer()) {
                *until = (*until).max(Instant::now() + Duration::from_secs(5));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() && action.is_none() {
                self.close();
                return;
            }
            ctx.request_repaint_after(left);
        }

        match action {
            Some(Action::Close) => self.close(),
            Some(Action::Craft) => {
                if let Some(item) = open.item.clone() {
                    // The panel's price for it, unless its filters were
                    // changed since its search.
                    let price = match &open.content {
                        Content::Trade { quote, plan, .. } if quote.plan == **plan => {
                            Some(craft::Price::trade(quote))
                        }
                        Content::Ninja { quote, .. } => Some(craft::Price::ninja(quote)),
                        _ => None,
                    };
                    self.craft.open_item(item, price);
                    // A scripted run shows the simulator in the panel.
                    if harnessed || self.preview.is_some() {
                        open.content = Content::Craft;
                    }
                }
            }
            Some(Action::ImportPob) if import_signed_in && !harnessed => {
                let req = self.import_request(&config);
                let waker = ctx.clone();
                self.importer.import(req, move || waker.request_repaint());
            }
            // The plan saved or dropped by the PoB helper; the panel asks
            // again once it's done.
            Some(action @ (Action::SavePlan | Action::DropPlan)) => {
                open.pob_plan_failed = None;
                let id = open.id;
                self.ask_plan(
                    id,
                    if matches!(action, Action::SavePlan) {
                        crate::pob_calc::TraderAsk::Save { anyway: false }
                    } else {
                        crate::pob_calc::TraderAsk::DropPlan
                    },
                );
            }
            // Not signed in (a scripted run never is): the Settings, where
            // the sign-in is (drawn in the panel in a scripted run).
            Some(Action::ImportPob) => {
                if self.settings.is_none() {
                    self.settings = Some(settings::Settings::new(
                        &config,
                        self.session.is_some(),
                        &self.paths.cache_dir,
                    ));
                }
                if harnessed {
                    open.content = Content::Settings;
                }
            }
            // Kept, and PoB asked again (with the gear compared again).
            Some(Action::PobSkill(skill)) => {
                open.yours = None;
                self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
                ctx.request_repaint();
            }
            Some(Action::LiveAlert) => self.live_alert(),
            Some(Action::MarkWaystone(templates, mark)) => {
                self.change_config("waystone marks", |c| {
                    pricer_core::waystone::remark(
                        &mut c.waystone_avoid,
                        &mut c.waystone_want,
                        &templates,
                        mark,
                    );
                });
            }
            Some(Action::Open(url)) => self.open_link(url),
            Some(Action::Search(plan)) => {
                if let Content::Trade {
                    searching, failed, ..
                }
                | Content::Planned {
                    searching, failed, ..
                } = &mut open.content
                {
                    *searching = true;
                    *failed = None;
                }
                self.worker.search(open.id, *plan);
            }
            Some(Action::Bulk) => {
                if let (
                    Some(item),
                    Content::Ninja {
                        bulk, min_stock, ..
                    },
                ) = (open.item.clone(), &mut open.content)
                {
                    *bulk = Bulk::Asking;
                    self.worker.bulk(open.id, item, *min_stock);
                }
            }
            Some(Action::SearchExact) => {
                if let Some(item) = open.item.clone() {
                    // poe.ninja's price stays until the listings come, and
                    // if the search fails.
                    if let Content::Ninja {
                        searching, failed, ..
                    } = &mut open.content
                    {
                        *searching = true;
                        *failed = None;
                    } else {
                        open.content = Content::Pricing;
                    }
                    self.worker.search_exact(open.id, item);
                }
            }
            None => {}
        }
    }
}

impl Open {
    fn new(id: u64, item: Option<ParsedItem>, content: Content, anchor: Anchor) -> Self {
        let triage = item.as_ref().and_then(pricer_core::triage::triage);
        let sockets = item
            .as_ref()
            .and_then(pricer_core::socketables::identify)
            .map(|found| panel::Sockets {
                found,
                prices: None,
            });
        Self {
            id,
            art: if item.is_some() {
                Art::Waiting
            } else {
                Art::None
            },
            item,
            content,
            anchor,
            focused: false,
            keyboard: false,
            placed: None,
            pad: 0.0,
            room: None,
            yours: None,
            pob_saved: None,
            pob: None,
            pob_plan: false,
            pob_plan_failed: None,
            triage,
            sockets,
        }
    }
}

/// How many checks' items are kept for recording answers that come after
/// their panel closed (a check still running when several more start is
/// stopped by them anyway).
const CHECKED_KEPT: usize = 8;

/// Why live alert can't start, checked in this order: too many already
/// run (`running`: the others), the trade site is a stand-in, or no
/// session is saved. `None`: it may start.
fn live_refusal(running: usize, stand_in: bool, has_session: bool) -> Option<String> {
    if running >= LIVE_MOST {
        Some(format!(
            "at most {LIVE_MOST} live alerts run at once: stop one first"
        ))
    } else if stand_in {
        Some(
            "live alerts are off while POE2_PRICER_TRADE_URL names a stand-in \
             trade site: its searches aren't on pathofexile.com"
                .into(),
        )
    } else if !has_session {
        Some("no POESESSID saved (Settings)".into())
    } else {
        None
    }
}

/// The window's room for a listing's tooltip: how far it reaches above the
/// panel and how tall it is, in pixels. A tooltip reaching `needed` below
/// the panel's top grows the window down, as far as the screen goes, then
/// up. `kept`, the room while the pointer has stayed over the window, is
/// never shrunk.
fn tooltip_room(
    needed: Option<i32>,
    panel_height: i32,
    y: i32,
    area: win::Area,
    kept: Option<(i32, i32)>,
) -> (i32, i32) {
    let (up, down) = match needed {
        Some(needed) if needed > panel_height => {
            let down = needed.min(area.bottom - y).max(panel_height);
            let up = (needed - down).clamp(0, (y - area.top).max(0));
            (up, down)
        }
        _ => (0, panel_height),
    };
    let (up, down) = match kept {
        // Still on the screen if the panel has moved since.
        Some((kept_up, kept_height)) => (
            up.max(kept_up).min((y - area.top).max(0)),
            down.max(kept_height - kept_up)
                .min((area.bottom - y).max(panel_height)),
        ),
        None => (up, down),
    };
    (up, up + down)
}

/// Whether a config change saved over the file brought in keys edited
/// there by hand (the merged config isn't just the change made).
fn brings_hand_edits(intended: &Config, saved: &Config) -> bool {
    intended != saved
}

/// Whether a Save registers the hotkey again (on top of a changed one,
/// registered before saving): the file had another one (edited by hand),
/// or none is in place, while global hotkeys can be used at all.
fn retries_hotkey(file_differs: bool, in_place: bool, hotkeys: bool) -> bool {
    hotkeys && (file_differs || !in_place)
}

/// Which window gets the keyboard when typing in `window` starts or
/// stops: the window itself while typing; the game after, but only while
/// `window` is still the one in front. Audit: the game was brought to the
/// front whenever a text box lost focus, also when that was because the
/// user had clicked into another program (a browser, Discord), pulling
/// them out of it.
fn hand_keyboard(
    typing: bool,
    window: win::Window,
    game: Option<win::Window>,
    in_front: Option<win::Window>,
) -> Option<win::Window> {
    match (typing, game) {
        (true, _) => Some(window),
        (false, Some(game)) if in_front == Some(window) => Some(game),
        (false, _) => None,
    }
}

/// Whether the room grown for a tooltip is kept this frame: while a
/// tooltip is drawn, or the pointer is over the panel itself (where the
/// window's growing up can make egui see the wrong row for a frame).
/// Audit: it was kept while the pointer was anywhere over the window, so
/// with the tooltip gone the empty room above or below the panel stayed,
/// an invisible strip catching the clicks meant for the game under it.
fn keeps_room(hover: Option<egui::Pos2>, panel: egui::Rect, tooltip: bool) -> bool {
    tooltip || hover.is_some_and(|p| panel.contains(p))
}

/// "Live alert" pressed again on a search already watched.
#[derive(Debug, PartialEq, Eq)]
enum Pressed {
    /// It ended: open it again.
    Reopen,
    /// It runs: leave its socket be (another handshake would only drop
    /// what it holds) and just show it.
    Show,
}

fn pressed_again(running: bool) -> Pressed {
    if running {
        Pressed::Show
    } else {
        Pressed::Reopen
    }
}

/// Whether "Live alert" should ask for the POESESSID: only when none is
/// saved and the alert wouldn't be refused anyway.
fn asks_for_session(has_session: bool, refused: bool) -> bool {
    !has_session && !refused
}

/// How long after a login the site refusing Travel isn't taken for a lapsed
/// session (they last for weeks), so the login window doesn't open again.
const RENEWED_LATELY: Duration = Duration::from_secs(600);

/// Whether saving `new` replaces the session running alerts were opened
/// with (so they stop); saving the same one again changes nothing.
fn replaces(old: Option<&pricer_net::live::Session>, new: &pricer_net::live::Session) -> bool {
    old != Some(new)
}

/// The recent-checks entry for an answer about `item` (the check's own,
/// from [`CheckedItems`]); none for an item not among the latest, or one
/// with no copied text to check again.
fn history_entry(
    item: Option<&ParsedItem>,
    found: pricer_core::history::Found,
    at: u64,
) -> Option<pricer_core::history::Entry> {
    let item = item.filter(|i| !i.copied.is_empty())?;
    Some(pricer_core::history::Entry::new(item, found, at))
}

/// The latest checks' items by check id, newest last, so an answer is
/// recorded under its own item even after its panel closed.
#[derive(Default)]
struct CheckedItems(std::collections::VecDeque<(u64, ParsedItem)>);

impl CheckedItems {
    /// Check `id` started on `item`; the oldest beyond [`CHECKED_KEPT`] go.
    fn started(&mut self, id: u64, item: ParsedItem) {
        self.0.push_back((id, item));
        while self.0.len() > CHECKED_KEPT {
            self.0.pop_front();
        }
    }

    fn get(&self, id: u64) -> Option<&ParsedItem> {
        self.0
            .iter()
            .rev()
            .find(|(i, _)| *i == id)
            .map(|(_, item)| item)
    }
}

/// How many live alerts may run at once: each holds a socket to the trade
/// site, which allows only a few.
const LIVE_MOST: usize = 5;

/// How often the app wakes to see whether a favourite's tab is due for its
/// hourly look (price-move alerts).
const ALERT_WAKE: Duration = Duration::from_secs(300);

/// Where the recent checks are kept: beside the cache's answers.
fn history_file(paths: &Paths) -> std::path::PathBuf {
    paths.cache_dir.join("history.json")
}

/// What a trade search found, for the recent checks.
fn found_in(q: &TradeQuote) -> pricer_core::history::Found {
    let s = &q.summary;
    pricer_core::history::Found::trade(s.estimate.as_ref(), s.lowest.as_ref(), s.total)
}

/// A search's answer for the panel: its listings replace what is shown. A
/// search that failed or was refused keeps the filters as edited, the
/// listings found before (or poe.ninja's price, for "Search exact rolls"),
/// and Search, and says why above them; only with nothing to keep is the
/// error the panel.
fn searched(content: &mut Content, result: Result<Box<TradeQuote>, NetError>) {
    let failure = match result {
        Ok(q) => {
            *content = Content::Trade {
                plan: Box::new(q.plan.clone()),
                quote: q,
                searching: false,
                failed: None,
            };
            return;
        }
        Err(e) => Failure::of(&e),
    };
    match content {
        Content::Planned {
            searching, failed, ..
        }
        | Content::Trade {
            searching, failed, ..
        }
        | Content::Ninja {
            searching, failed, ..
        } => {
            *searching = false;
            *failed = Some(failure);
        }
        other => *other = Content::Error(failure),
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.keep_window_hotkeys();
        // The PoB build in use is the character playing's, when there is one.
        self.pob.playing = self.campaign.playing();
        {
            let config = self.config();
            self.import_on_switch(&ctx, &config);
            no_build::tell(
                &ctx,
                no_build::Import {
                    signed_in: self.importer.account.is_some(),
                    busy: self.importer.busy(),
                    status: self.importer.status.clone(),
                },
            );
            if no_build::take_press(&ctx) {
                self.import_pressed(&ctx, &config);
            }
        }
        if self.window.is_none()
            && let Ok(handle) = frame.window_handle()
            && let RawWindowHandle::Win32(h) = handle.as_raw()
        {
            let window = Window(h.hwnd.get());
            win::place(window, IDLE_POS, IDLE_POS, 1, 1);
            win::use_exe_icon(window);
            self.window = Some(window);
        }

        while let Ok(message) = self.rx.try_recv() {
            if let ToUi::Started { .. } = message {
                if let Some((game, title)) = win::foreground()
                    && title == self.config().window_title
                {
                    self.game = Some(game);
                }
                let config = self.config();
                self.import_if_due(&ctx, &config);
            }
            // A press's answer goes to the shared buttons' state, which
            // `handle` doesn't hold.
            if let ToUi::Travel { id, result } = message {
                self.travels
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .answered(&id, result);
                continue;
            }
            self.handle(message);
        }
        if std::mem::take(&mut self.pob_copy_first) {
            self.first_pob_copy(&ctx);
        }
        self.send_travels();
        self.follow_login(&ctx);
        // A build just imported: the open panel compares with it again.
        if self.importer.poll()
            && let Some(open) = self.open.as_mut()
        {
            open.yours = None;
            open.pob_saved = None;
            open.pob = None;
        }
        if let Some(s) = self.settings.as_mut() {
            s.pob_account.clone_from(&self.importer.account);
            s.pob_can_trade = self.importer.can_trade;
            s.pob_import_status.clone_from(&self.importer.status);
            s.pob_import_busy = self.importer.busy();
        }
        // The UI scale: every window (all are this context's viewports) is
        // drawn this much bigger, from the next frame on.
        let zoom = self.shared.config.lock().unwrap().ui_scale_pct as f32 / 100.0;
        if zoom != self.zoom {
            ctx.set_zoom_factor(zoom);
            self.zoom = zoom;
        }
        if std::mem::take(&mut self.look_stale) {
            self.refresh_look(&ctx);
        } else if let Some(frames) = &mut self.look_frames {
            *frames = frames.saturating_add(1);
        }
        while let Ok(event) = self.menu_rx.try_recv() {
            self.menu_event(&ctx, &event);
        }
        if self.restart_pending {
            if self.restart_now || self.idle() {
                self.restart(&ctx);
            } else {
                ctx.request_repaint_after(Duration::from_secs(30));
            }
        }

        if let Some(window) = self.window {
            let keyboard = self.open.as_ref().is_some_and(|o| o.keyboard);
            win::set_styles(window, self.harness.is_some() || !keyboard);
        }
        if self.preview.as_ref().is_some_and(|p| p.job().hover_filler) {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique(panel::FORCE_FILLER_TOOLTIP), true));
        }
        while let Ok((id, answer)) = self.calc.trader_answers.try_recv() {
            if id & PLAN == PLAN {
                use crate::pob_calc::TraderAnswer;
                match &answer {
                    Ok(TraderAnswer::Edited(e)) => tracing::info!(
                        undo = e.edits.undo,
                        unsaved = e.edits.unsaved,
                        dps = ?e.build.dps,
                        life = ?e.build.life,
                        "the build's plan changed"
                    ),
                    Ok(TraderAnswer::Saved { backup }) => tracing::info!(
                        backup = %backup.display(),
                        "the build's plan saved"
                    ),
                    Ok(TraderAnswer::Configured { edited, backup }) => tracing::info!(
                        planned = backup.is_none(),
                        dps = ?edited.build.dps,
                        "the build's configuration changed"
                    ),
                    Ok(TraderAnswer::Dropped(b)) => {
                        tracing::info!(dps = ?b.dps, life = ?b.life, "the build's plan dropped");
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "the build's plan"),
                }
                if id & pob_config::POB_CONFIG != 0 {
                    self.pob_config.set_answered(&answer);
                }
                if id & skills::SKILLS != 0 {
                    self.skills.edit_answered(&answer);
                }
                if id & items::ITEMS != 0 {
                    self.items.edit_answered(&answer);
                }
                if id & tree::TREE != 0 {
                    self.pob_tree.edit_answered(&answer);
                }
                if id & craft::CRAFT_PLAN != 0 {
                    self.craft.edit_answered(&answer);
                }
                if id & build::BUILD != 0 {
                    self.build_win.set_answered(&answer);
                }
                if id & optimizer::OPTIMIZER != 0 {
                    self.optimizer.edit_answered(&answer);
                }
                // The Character window shows the build as it now is.
                self.pob_windows_changed();
                // Done: the open panel compares again.
                if let Some(open) = self.open.as_mut().filter(|o| o.id == id & !PLAN) {
                    match answer {
                        Ok(_) => {
                            open.yours = None;
                            open.pob_saved = None;
                            open.pob = None;
                            open.pob_plan_failed = None;
                        }
                        Err(e) => open.pob_plan_failed = Some(e),
                    }
                }
                continue;
            }
            if id & build::BUILD != 0 {
                self.build_win.answered(id, answer);
            } else if id & optimizer::OPTIMIZER != 0 {
                self.optimizer.answered(id, answer);
            } else if id & tree::TREE != 0 {
                self.pob_tree.answered(id, answer);
            } else if id & items::ITEMS != 0 {
                self.items.answered(id, answer);
            } else if id & skills::SKILLS != 0 {
                self.skills.answered(id, answer);
            } else if id & pob_config::POB_CONFIG != 0 {
                self.pob_config.answered(id, answer);
            } else if id & calcs::CALCS != 0 {
                self.calcs.answered(id, answer);
            } else if id & rotation::ROTATION != 0 {
                self.rotation.answered(id, answer);
            } else if id & sheet::SHEET != 0 {
                self.sheet.answered(id, answer);
            } else if id & gems::GEMS != 0 {
                self.gems.answered(id, answer);
            } else {
                self.trader.answered(id, answer);
            }
        }
        while let Ok((id, answer)) = self.calc.answers.try_recv() {
            if id & crate::pob_calc::CRAFT != 0 {
                self.craft.pob_answered(
                    id,
                    match answer {
                        Ok(a) => panel::PobCalc::Got(Box::new(a)),
                        Err(e) => panel::PobCalc::Failed(e),
                    },
                );
                continue;
            }
            if let Some(open) = self.open.as_mut().filter(|o| o.id == id) {
                open.pob = Some(match answer {
                    Ok(a) => panel::PobCalc::Got(Box::new(a)),
                    Err(e) => panel::PobCalc::Failed(e),
                });
            }
        }
        self.show_panel(ui);
        if let Some(used) = self.market_clicked.take() {
            self.market_use(used);
        }
        if let Some(entry) = self.menu_clicked.take() {
            self.menu_pick(entry);
        }
        // `preview --live` (a stand-in site only) presses "Live alert" with a
        // made-up session once the trade search is in, then shows the Live tab.
        if self.preview.as_ref().is_some_and(|p| p.job().live)
            && self.market.live.is_empty()
            && self
                .open
                .as_ref()
                .is_some_and(|o| matches!(o.content, Content::Trade { .. }))
        {
            self.session = pricer_net::live::Session::new("previewstandin");
            self.live_alert();
            if let Some(open) = self.open.as_mut() {
                open.content = Content::Market;
            }
        }
        if let Some(state) = &mut self.preview {
            let wants_bulk = state.job().bulk;
            let wants_search = state.job().search;
            // `preview --search` presses Search on an item that waits for it.
            if let Some(open) = self.open.as_mut()
                && wants_search
                && let Content::Planned {
                    plan, searching, ..
                } = &mut open.content
                && !*searching
            {
                *searching = true;
                self.worker.search(open.id, (**plan).clone());
            }
            // `preview --bulk` presses "Bulk offers" once poe.ninja has answered.
            if let Some(open) = self.open.as_mut()
                && wants_bulk
                && let Content::Ninja { bulk, .. } = &mut open.content
                && matches!(bulk, Bulk::NotAsked)
                && let Some(item) = open.item.clone()
                && matches!(
                    pricer_core::route::route(&item),
                    pricer_core::route::Route::Exchange { .. }
                )
            {
                *bulk = Bulk::Asking;
                self.worker.bulk(open.id, item, 0);
            }
            let ready = self
                .open
                .as_ref()
                .is_some_and(|o| !matches!(o.art, Art::Waiting))
                && !self
                    .open
                    .as_ref()
                    .is_some_and(|o| matches!(o.pob, Some(panel::PobCalc::Asking)))
                && self.open.as_ref().is_some_and(|o| match &o.content {
                    Content::Market => self.market.settled(),
                    Content::Craft => self.craft.settled(),
                    Content::Campaign => self.campaign.settled(),
                    Content::LootFilter => self.loot_filter.settled(),
                    Content::Trader => self.trader.settled(),
                    Content::Menu => true,
                    Content::Sheet => self.sheet.settled(),
                    Content::Calcs => self.calcs.settled(),
                    Content::Rotation => self.rotation.settled(),
                    Content::PobConfig => self.pob_config.settled(),
                    Content::Skills => self.skills.settled(),
                    Content::Items => self.items.settled(),
                    Content::Tree => self.pob_tree.settled(),
                    Content::Build => self.build_win.settled(),
                    Content::Optimizer => self.optimizer.settled() && self.gems.settled(),
                    Content::Planned { .. } => !wants_search,
                    Content::Pricing => false,
                    Content::Ninja { bulk, .. } => {
                        let stackable = o.item.as_ref().is_some_and(|i| {
                            matches!(
                                pricer_core::route::route(i),
                                pricer_core::route::Route::Exchange { .. }
                            )
                        });
                        !matches!(bulk, Bulk::Asking)
                            && !(wants_bulk && stackable && matches!(bulk, Bulk::NotAsked))
                    }
                    _ => true,
                });
            state.step(&ctx, ready);
        }
        if let Some(mut harness) = self.harness.take() {
            harness.frame(self, &ctx);
            self.harness = Some(harness);
        }
        self.show_menu(&ctx);
        self.show_market(&ctx);
        self.show_craft(&ctx);
        self.show_campaign(&ctx);
        self.show_loot_filter(&ctx);
        self.show_trader(&ctx);
        self.show_gems();
        self.show_sheet(&ctx);
        self.show_calcs(&ctx);
        self.show_rotation(&ctx);
        self.show_pob_config(&ctx);
        self.show_skills(&ctx);
        self.show_items(&ctx);
        self.show_pob_tree(&ctx);
        self.show_build(&ctx);
        self.show_optimizer(&ctx);

        self.show_settings(&ctx);
        // Gems' pictures the windows showed and the cache lacks.
        let wanted = gem_icons::take_wanted();
        if !wanted.is_empty() {
            self.worker.pictures(wanted);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(harness) = &mut self.harness {
            harness.inject(raw_input);
        }
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        if let Some(harness) = &mut self.harness {
            harness.observe(output);
        }
    }
}

impl App {
    /// The Trader's window, while open (in the panel for a harness run):
    /// its build kept up to date, and what it asks done.
    fn show_trader(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.trader.configure(&config);
        if !self.trader.open {
            self.trader_iconed = false;
            self.trader_window = Placed::default();
        } else {
            let build = self.pob.current(&crate::pob::place());
            match (build, self.pob.path().map(std::path::Path::to_owned)) {
                (Some(_), Some(path)) => {
                    self.trader.problem = None;
                    let now = Some((path, self.pob.saved()));
                    if self.trader_build != now {
                        let first = self.trader_build.is_none();
                        // Another file (not the same one saved again):
                        // the Trader's results for the old build go.
                        let other = self.trader_build.as_ref().map(|(p, _)| p)
                            != now.as_ref().map(|(p, _)| p);
                        self.trader_build = now;
                        if !first {
                            self.trader.build_changed(other);
                        }
                    }
                    if self.trader.wants_info() {
                        self.trader.refresh();
                    }
                }
                _ => {
                    self.trader.problem = Some(self.no_build());
                }
            }
        }
        let asks = self.trader.take_asks();
        if !asks.is_empty() {
            match self.trader_build.clone() {
                Some((build, _)) => {
                    for (id, ask) in asks {
                        self.calc.ask(crate::pob_calc::Job {
                            id,
                            calc_dir: self.paths.cache_dir.join("pob-calc"),
                            build: build.clone(),
                            item: None,
                            skill: config.pob_skill.clone(),
                            trader: Some(ask),
                        });
                    }
                }
                None => {
                    for (id, _) in asks {
                        self.trader.answered(id, Err("no build yet".into()));
                    }
                }
            }
        }
        for s in self.trader.take_searches() {
            self.worker.trader_search(
                s.id,
                s.query,
                s.unique,
                s.want,
                s.price_in,
                config.contact_email.clone(),
            );
        }
        for used in self.trader.take_uses() {
            match used {
                trader::TraderUse::Open(url) => {
                    self.market_use(market::MarketUse::Open(url));
                }
                trader::TraderUse::Keep {
                    weights,
                    listings,
                    uniques,
                    required,
                } => {
                    self.change_config("the Trader's weights", |c| {
                        c.trader_weights = weights.clone();
                        c.trader_listings = listings;
                        c.trader_uniques = uniques;
                        c.trader_required = required.clone();
                    });
                }
                trader::TraderUse::Stats => self.worker.trader_stats(),
                trader::TraderUse::UniquePrices => self.worker.unique_prices(),
                trader::TraderUse::OpenListing { slot, listing } => {
                    self.worker.trader_listing_page(slot, listing);
                }
            }
        }
        // A preview or harness run shows the Trader in the panel.
        if !self.trader.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        trader::window(ctx, &mut self.trader, &mut self.trader_window.fold);
        self.trader_window.follow_fold(trader::WINDOW_TITLE);
        if !self.trader_iconed
            && let Some(window) = win::find(trader::WINDOW_TITLE)
        {
            self.trader_iconed = win::use_exe_icon(window);
        }
    }

    /// Whose the PoB build is (`Hero's build "Poison Shadow"`), and a
    /// warning when the character being played has no build of their own.
    fn whose_build(
        &self,
        b: &pricer_core::pob::Build,
        path: &std::path::Path,
    ) -> (String, Option<String>) {
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let playing = self.pob.playing.clone().filter(|n| !n.is_empty());
        let theirs = playing.as_deref().is_some_and(|n| {
            b.character_hash
                .as_deref()
                .is_some_and(|h| h.eq_ignore_ascii_case(&pricer_net::account::character_hash(n)))
        });
        let whose = match (&playing, theirs) {
            (Some(n), true) => format!("{n}'s build \"{name}\""),
            _ => format!("the build \"{name}\""),
        };
        let mismatch = match (&playing, theirs) {
            (Some(n), false) => Some(format!(
                "You're playing {n}, who hasn't been imported yet: these numbers are for \
                 \"{name}\". Import {n} (Settings > Character import) to see theirs."
            )),
            _ => None,
        };
        (whose, mismatch)
    }

    /// The Character window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on.
    fn show_sheet(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.sheet.configure(&config);
        if let Some(skill) = self.sheet.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        if let Some(ask) = self.sheet.take_plan()
            && !self.ask_plan(sheet::SHEET, ask)
        {
            tracing::warn!("no PoB build for the plan");
        }
        if !self.sheet.open {
            self.sheet_iconed = false;
            self.sheet_window = Placed::default();
        } else {
            let build = self.pob.current(&crate::pob::place());
            match (build, self.pob.path().map(std::path::Path::to_owned)) {
                (Some(b), Some(path)) => {
                    self.sheet.problem = None;
                    let (whose, mismatch) = self.whose_build(&b, &path);
                    self.sheet.whose = Some(whose);
                    self.sheet.mismatch = mismatch;
                    let now = Some((path, self.pob.saved()));
                    if self.sheet_build != now {
                        let first = self.sheet_build.is_none();
                        self.sheet_build = now;
                        if !first {
                            self.sheet.build_changed();
                        }
                    }
                    if self.sheet.wants_info() {
                        self.sheet.refresh();
                    }
                }
                _ => {
                    self.sheet.problem = Some(self.no_build());
                }
            }
        }
        let asks = self.sheet.take_asks();
        if !asks.is_empty() {
            match self.sheet_build.clone() {
                Some((build, _)) => {
                    for (id, ask) in asks {
                        self.calc.ask(crate::pob_calc::Job {
                            id,
                            calc_dir: self.paths.cache_dir.join("pob-calc"),
                            build: build.clone(),
                            item: None,
                            skill: config.pob_skill.clone(),
                            trader: Some(ask),
                        });
                    }
                }
                None => {
                    for (id, _) in asks {
                        self.sheet.answered(id, Err("no build yet".into()));
                    }
                }
            }
        }
        // A preview or harness run shows it in the panel.
        if !self.sheet.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = sheet::window(ctx, &mut self.sheet, &mut self.sheet_window.fold);
        self.sheet_window.follow_fold(sheet::WINDOW_TITLE);
        let saved = [
            config.sheet_window_x,
            config.sheet_window_y,
            config.sheet_window_width,
            config.sheet_window_height,
        ];
        let min = points_to_pixels(ctx, sheet::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.sheet_window
                .keep(self.sheet.open, sheet::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Character window is", |c| {
                (c.sheet_window_x, c.sheet_window_y) = (x, y);
                (c.sheet_window_width, c.sheet_window_height) = (w, h);
            });
        }
        if self.sheet_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(sheet::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard.
            win::set_styles(window, true);
            if !self.sheet_iconed {
                self.sheet_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The Calcs window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on.
    fn show_calcs(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.calcs.configure(&config);
        if let Some(skill) = self.calcs.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        if !self.calcs.open {
            self.calcs_iconed = false;
            self.calcs_window = Placed::default();
        } else {
            let build = self.pob.current(&crate::pob::place());
            match (build, self.pob.path().map(std::path::Path::to_owned)) {
                (Some(b), Some(path)) => {
                    self.calcs.problem = None;
                    let (whose, mismatch) = self.whose_build(&b, &path);
                    self.calcs.whose = Some(whose);
                    self.calcs.mismatch = mismatch;
                    let now = Some((path, self.pob.saved()));
                    if self.calcs_build != now {
                        let first = self.calcs_build.is_none();
                        self.calcs_build = now;
                        if !first {
                            self.calcs.build_changed();
                        }
                    }
                    if self.calcs.wants_info() {
                        self.calcs.refresh();
                    }
                }
                _ => {
                    self.calcs.problem = Some(self.no_build());
                }
            }
        }
        let asks = self.calcs.take_asks();
        if !asks.is_empty() {
            match self.calcs_build.clone() {
                Some((build, _)) => {
                    for (id, ask) in asks {
                        self.calc.ask(crate::pob_calc::Job {
                            id,
                            calc_dir: self.paths.cache_dir.join("pob-calc"),
                            build: build.clone(),
                            item: None,
                            skill: config.pob_skill.clone(),
                            trader: Some(ask),
                        });
                    }
                }
                None => {
                    for (id, _) in asks {
                        self.calcs.answered(id, Err("no build yet".into()));
                    }
                }
            }
        }
        // A preview or harness run shows it in the panel.
        if !self.calcs.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = calcs::window(ctx, &mut self.calcs, &mut self.calcs_window.fold);
        self.calcs_window.follow_fold(calcs::WINDOW_TITLE);
        let saved = [
            config.calcs_window_x,
            config.calcs_window_y,
            config.calcs_window_width,
            config.calcs_window_height,
        ];
        let min = points_to_pixels(ctx, calcs::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.calcs_window
                .keep(self.calcs.open, calcs::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Calcs window is", |c| {
                (c.calcs_window_x, c.calcs_window_y) = (x, y);
                (c.calcs_window_width, c.calcs_window_height) = (w, h);
            });
        }
        if self.calcs_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(calcs::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard.
            win::set_styles(window, true);
            if !self.calcs_iconed {
                self.calcs_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The Skill rotation window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on.
    fn show_rotation(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.rotation_clipboard();
        self.rotation
            .set_store(crate::rotation::store(&self.paths.cache_dir));
        if !self.rotation.open {
            self.rotation_iconed = false;
            self.rotation_window = Placed::default();
        } else {
            let build = self.pob.current(&crate::pob::place());
            match (build, self.pob.path().map(std::path::Path::to_owned)) {
                (Some(b), Some(path)) => {
                    self.rotation.problem = None;
                    let (whose, mismatch) = self.whose_build(&b, &path);
                    self.rotation.whose = Some(whose);
                    self.rotation.mismatch = mismatch;
                    self.rotation.set_build(&path);
                    let now = Some((path, self.pob.saved()));
                    if self.rotation_build != now {
                        let first = self.rotation_build.is_none();
                        self.rotation_build = now;
                        if !first {
                            self.rotation.build_changed();
                        }
                    }
                    if self.rotation.wants_info() {
                        self.rotation.refresh();
                    }
                }
                _ => {
                    self.rotation.problem = Some(self.no_build());
                }
            }
        }
        let asks = self.rotation.take_asks();
        if !asks.is_empty() {
            match self.rotation_build.clone() {
                Some((build, _)) => {
                    for (id, ask) in asks {
                        self.calc.ask(crate::pob_calc::Job {
                            id,
                            calc_dir: self.paths.cache_dir.join("pob-calc"),
                            build: build.clone(),
                            item: None,
                            skill: config.pob_skill.clone(),
                            trader: Some(ask),
                        });
                    }
                }
                None => {
                    for (id, _) in asks {
                        self.rotation.answered(id, Err("no build yet".into()));
                    }
                }
            }
        }
        // A preview or harness run shows it in the panel.
        if !self.rotation.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = rotation::window(ctx, &mut self.rotation, &mut self.rotation_window.fold);
        self.rotation_window.follow_fold(rotation::WINDOW_TITLE);
        let saved = [
            config.rotation_window_x,
            config.rotation_window_y,
            config.rotation_window_width,
            config.rotation_window_height,
        ];
        let min = points_to_pixels(ctx, rotation::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.rotation_window
                .keep(self.rotation.open, rotation::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Skill rotation window is", |c| {
                (c.rotation_window_x, c.rotation_window_y) = (x, y);
                (c.rotation_window_width, c.rotation_window_height) = (w, h);
            });
        }
        if self.rotation_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(rotation::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard,
            // but while the rotation's name box is typed in: then the
            // window takes the keyboard (and gives it back after), or the
            // keys would go to the game and the box couldn't be renamed.
            self.keyboard_while_typing(window, self.rotation.typing, |me| {
                &mut me.rotation.keyboard
            });
            if !self.rotation_iconed {
                self.rotation_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The Skill rotation window's Copy rotation and Paste rotation.
    fn rotation_clipboard(&mut self) {
        match self.rotation.take_clip_ask() {
            Some(rotation::ClipAsk::Copy(code)) => {
                let done = self.copy_out(code);
                self.rotation.copied(done);
            }
            Some(rotation::ClipAsk::Paste) => {
                let text = match &self.harness_clipboard {
                    Some(held) => Some(held.clone()),
                    None => clipboard_text(),
                };
                self.rotation.pasted(text.as_deref());
            }
            None => {}
        }
    }

    /// Puts `text` on the clipboard, told to its watcher as the app's own
    /// write ([`ClipWatch::own_writes`]). Not egui's `copy_text`: that
    /// writes after the frame has been drawn, when nothing can hold the
    /// watcher off any more.
    fn copy_out(&mut self, text: String) -> Result<(), String> {
        if let Some(held) = &mut self.harness_clipboard {
            *held = text;
            return Ok(());
        }
        let _own = self.shared.clip.own_writes();
        arboard::Clipboard::new()
            .and_then(|mut c| c.set_text(text))
            .map_err(|e| e.to_string())
    }

    /// A window of the app's that leaves the keyboard with the game takes
    /// it while one of its text boxes is typed in (as the panel does), and
    /// gives it back to the game after. `given`: whether it has it now.
    fn keyboard_while_typing(
        &mut self,
        window: Window,
        typing: bool,
        given: impl Fn(&mut Self) -> &mut bool,
    ) {
        win::set_styles(window, !typing);
        if *given(self) == typing {
            return;
        }
        *given(self) = typing;
        let in_front = win::foreground().map(|(w, _)| w);
        if let Some(to) = hand_keyboard(typing, window, self.game, in_front) {
            win::activate(to);
        }
    }

    /// Every PoB window asks again (the build or how PoB reads it changed).
    fn pob_windows_changed(&mut self) {
        self.sheet.build_changed();
        self.calcs.build_changed();
        self.rotation.build_changed();
        self.pob_config.build_changed(false);
        self.skills.build_changed(false);
        self.gems.build_changed();
        self.items.build_changed();
        self.pob_tree.build_changed();
        self.build_win.build_changed(false);
        self.optimizer.build_changed();
        // The Trader too: it lists the plan's slots, so a jewel socket just
        // allocated in the tree window must show in it. (It was left out,
        // and an open Trader kept its old slots until the build was saved:
        // found by the harness, 2026-12-23.)
        self.trader.build_changed(false);
    }

    /// The Configuration window, while open (in the panel for a harness
    /// run): asked again when the build is saved, switched or planned on;
    /// each option set goes to the build (or its plan) as an edit.
    fn show_pob_config(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.pob_config.configure(&config);
        if let Some(skill) = self.pob_config.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        if let Some((name, on)) = self.pob_config.patch_toggled.take() {
            self.change_config("the PoB patches", |c| {
                c.pob_patches_off.retain(|n| *n != name);
                if !on {
                    c.pob_patches_off.push(name.clone());
                }
            });
            // The helper starts again with the patch on or off.
            self.pob_windows_changed();
        }
        for change in self.pob_config.take_sets() {
            if self.ask_plan(
                pob_config::POB_CONFIG,
                crate::pob_calc::TraderAsk::SetConfig(change),
            ) {
                self.pob_config.setting += 1;
            } else {
                self.pob_config.failed = Some("no build yet".into());
            }
        }
        if !self.pob_config.open {
            self.pob_config_iconed = false;
            self.pob_config_window = Placed::default();
            if std::mem::take(&mut self.pob_config.keyboard)
                && let Some(game) = self.game
            {
                win::activate(game);
            }
        } else {
            let build = self.pob.current(&crate::pob::place());
            match (build, self.pob.path().map(std::path::Path::to_owned)) {
                (Some(b), Some(path)) => {
                    self.pob_config.problem = None;
                    let (whose, mismatch) = self.whose_build(&b, &path);
                    self.pob_config.whose = Some(whose);
                    self.pob_config.mismatch = mismatch;
                    let now = Some((path, self.pob.saved()));
                    if self.pob_config_build != now {
                        let first = self.pob_config_build.is_none();
                        // Another file (not the same one saved again):
                        // what was typed for the old build goes with it.
                        let other = self.pob_config_build.as_ref().map(|(p, _)| p)
                            != now.as_ref().map(|(p, _)| p);
                        self.pob_config_build = now;
                        if !first {
                            self.pob_config.build_changed(other);
                        }
                    }
                    if self.pob_config.wants_info() {
                        self.pob_config.refresh();
                    }
                }
                _ => {
                    self.pob_config.problem = Some(self.no_build());
                }
            }
        }
        let asks = self.pob_config.take_asks();
        if !asks.is_empty() {
            match self.pob_config_build.clone() {
                Some((build, _)) => {
                    for (id, ask) in asks {
                        self.calc.ask(crate::pob_calc::Job {
                            id,
                            calc_dir: self.paths.cache_dir.join("pob-calc"),
                            build: build.clone(),
                            item: None,
                            skill: config.pob_skill.clone(),
                            trader: Some(ask),
                        });
                    }
                }
                None => {
                    for (id, _) in asks {
                        self.pob_config.answered(id, Err("no build yet".into()));
                    }
                }
            }
        }
        // A preview or harness run shows it in the panel.
        if !self.pob_config.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = pob_config::window(ctx, &mut self.pob_config, &mut self.pob_config_window.fold);
        self.pob_config_window.follow_fold(pob_config::WINDOW_TITLE);
        let saved = [
            config.pob_config_window_x,
            config.pob_config_window_y,
            config.pob_config_window_width,
            config.pob_config_window_height,
        ];
        let min = points_to_pixels(ctx, pob_config::MIN_SIZE);
        if let Some([x, y, w, h]) = self.pob_config_window.keep(
            self.pob_config.open,
            pob_config::WINDOW_TITLE,
            saved,
            hold,
            min,
        ) {
            self.change_config("where the Configuration window is", |c| {
                (c.pob_config_window_x, c.pob_config_window_y) = (x, y);
                (c.pob_config_window_width, c.pob_config_window_height) = (w, h);
            });
        }
        if self.pob_config_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(pob_config::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard,
            // but while Find or a Custom Modifiers box is typed in.
            self.keyboard_while_typing(window, self.pob_config.typing, |me| {
                &mut me.pob_config.keyboard
            });
            if !self.pob_config_iconed {
                self.pob_config_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The Skills window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on; its
    /// changes go to the build's plan.
    fn show_skills(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.skills.configure(&config);
        if let Some(skill) = self.skills.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        for ask in self.skills.take_edits() {
            if self.ask_plan(skills::SKILLS, ask) {
                self.skills.editing += 1;
            } else {
                self.skills.failed = Some("no build yet".into());
            }
        }
        if !self.skills.open {
            self.skills_iconed = false;
            self.skills_window = Placed::default();
            if std::mem::take(&mut self.skills.keyboard)
                && let Some(game) = self.game
            {
                win::activate(game);
            }
        } else {
            let build = self.pob.current(&crate::pob::place());
            match (build, self.pob.path().map(std::path::Path::to_owned)) {
                (Some(b), Some(path)) => {
                    self.skills.problem = None;
                    let (whose, mismatch) = self.whose_build(&b, &path);
                    self.skills.whose = Some(whose);
                    self.skills.mismatch = mismatch;
                    let now = Some((path, self.pob.saved()));
                    if self.skills_build != now {
                        let first = self.skills_build.is_none();
                        // Another file (not the same one saved again):
                        // what was typed for the old build goes with it.
                        let other = self.skills_build.as_ref().map(|(p, _)| p)
                            != now.as_ref().map(|(p, _)| p);
                        self.skills_build = now;
                        if !first {
                            self.skills.build_changed(other);
                        }
                    }
                    if self.skills.wants_info() {
                        self.skills.refresh();
                    }
                }
                _ => {
                    self.skills.problem = Some(self.no_build());
                }
            }
        }
        let asks = self.skills.take_asks();
        if !asks.is_empty() {
            match self.skills_build.clone() {
                Some((build, _)) => {
                    for (id, ask) in asks {
                        self.calc.ask(crate::pob_calc::Job {
                            id,
                            calc_dir: self.paths.cache_dir.join("pob-calc"),
                            build: build.clone(),
                            item: None,
                            skill: config.pob_skill.clone(),
                            trader: Some(ask),
                        });
                    }
                }
                None => {
                    for (id, _) in asks {
                        self.skills.answered(id, Err("no build yet".into()));
                    }
                }
            }
        }
        // A preview or harness run shows it in the panel.
        if !self.skills.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = skills::window(ctx, &mut self.skills, &mut self.skills_window.fold);
        self.skills_window.follow_fold(skills::WINDOW_TITLE);
        let saved = [
            config.skills_window_x,
            config.skills_window_y,
            config.skills_window_width,
            config.skills_window_height,
        ];
        let min = points_to_pixels(ctx, skills::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.skills_window
                .keep(self.skills.open, skills::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Skills window is", |c| {
                (c.skills_window_x, c.skills_window_y) = (x, y);
                (c.skills_window_width, c.skills_window_height) = (w, h);
            });
        }
        if self.skills_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(skills::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard,
            // but while a gem's name or a label is typed in.
            self.keyboard_while_typing(window, self.skills.typing, |me| &mut me.skills.keyboard);
            if !self.skills_iconed {
                self.skills_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The Items window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on; its
    /// changes go to the build's plan.
    fn show_items(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.items.configure(&config);
        if let Some(skill) = self.items.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        for ask in self.craft.take_edits() {
            if self.ask_plan(craft::CRAFT_PLAN, ask) {
                self.craft.editing += 1;
            } else {
                self.craft.put_refused("no build yet");
            }
        }
        for ask in self.items.take_edits() {
            if self.ask_plan(items::ITEMS, ask) {
                self.items.editing += 1;
            } else {
                self.items.failed = Some("no build yet".into());
            }
        }
        if !self.items.open {
            self.items_iconed = false;
            self.items_window = Placed::default();
            if std::mem::take(&mut self.items.keyboard)
                && let Some(game) = self.game
            {
                win::activate(game);
            }
        } else {
            let build = self.pob.current(&crate::pob::place());
            match (build, self.pob.path().map(std::path::Path::to_owned)) {
                (Some(b), Some(path)) => {
                    self.items.problem = None;
                    let (whose, mismatch) = self.whose_build(&b, &path);
                    self.items.whose = Some(whose);
                    self.items.mismatch = mismatch;
                    let now = Some((path, self.pob.saved()));
                    if self.items_build != now {
                        let first = self.items_build.is_none();
                        self.items_build = now;
                        if !first {
                            self.items.build_changed();
                        }
                    }
                    if self.items.wants_info() {
                        self.items.refresh();
                    }
                }
                _ => {
                    self.items.problem = Some(self.no_build());
                }
            }
        }
        let asks = self.items.take_asks();
        if !asks.is_empty() {
            match self.items_build.clone() {
                Some((build, _)) => {
                    for (id, ask) in asks {
                        self.calc.ask(crate::pob_calc::Job {
                            id,
                            calc_dir: self.paths.cache_dir.join("pob-calc"),
                            build: build.clone(),
                            item: None,
                            skill: config.pob_skill.clone(),
                            trader: Some(ask),
                        });
                    }
                }
                None => {
                    for (id, _) in asks {
                        self.items.answered(id, Err("no build yet".into()));
                    }
                }
            }
        }
        // A preview or harness run shows it in the panel.
        if !self.items.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = items::window(ctx, &mut self.items, &mut self.items_window.fold);
        self.items_window.follow_fold(items::WINDOW_TITLE);
        let saved = [
            config.items_window_x,
            config.items_window_y,
            config.items_window_width,
            config.items_window_height,
        ];
        let min = points_to_pixels(ctx, items::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.items_window
                .keep(self.items.open, items::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Items window is", |c| {
                (c.items_window_x, c.items_window_y) = (x, y);
                (c.items_window_width, c.items_window_height) = (w, h);
            });
        }
        if self.items_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(items::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard,
            // but while an item is pasted in.
            self.keyboard_while_typing(window, self.items.typing, |me| &mut me.items.keyboard);
            if !self.items_iconed {
                self.items_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The build optimizer: its window while open (in the panel for a
    /// harness run), and its search, which goes on with the window
    /// closed: started, stopped, and its best so far taken in.
    fn show_optimizer(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.optimizer.configure(&config);
        if let Some(skill) = self.optimizer.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        // Saved at once: a long search running reads it from the file.
        if let Some(on) = self.optimizer.long.take_while_playing() {
            self.change_config("long searches while playing", |c| {
                c.long_search_while_playing = on;
            });
        }
        // What the search said.
        if let Some(run) = &self.optimizer_run {
            let mut done = false;
            while let Ok(event) = run.events.try_recv() {
                done |= matches!(event, crate::pob_calc::OptimizeEvent::Done(_));
                if let crate::pob_calc::OptimizeEvent::Done(Err(e)) = &event {
                    tracing::warn!(error = %e, "the build optimizer");
                }
                self.optimizer.event(event);
            }
            if done {
                self.optimizer_run = None;
            }
        }
        if self.optimizer.take_stop()
            && let Some(run) = &self.optimizer_run
        {
            run.stop();
        }
        if let Some(phase) = self.optimizer.take_skip()
            && let Some(run) = &self.optimizer_run
        {
            run.skip(&phase);
        }
        // The rotation goal is the Skill rotation window's picked rotation.
        self.rotation
            .set_store(crate::rotation::store(&self.paths.cache_dir));
        self.optimizer.rotation = self.pob.path().and_then(|p| self.rotation.picked_for(p));
        if let Some(mut ask) = self.optimizer.take_start() {
            // Bought rares: priced in the unique prices' currency (else the
            // display one), under the same budget, searched for listings of
            // the status the price checks use.
            if ask.currency.is_empty() {
                ask.currency = config.display_currency.clone();
            }
            ask.trade_status = crate::trader::status_of(config.listing_status).to_owned();
            let trade: Option<Box<crate::pob_calc::RareSearch<'static>>> = (ask.rares
                && ask.rares_from == pricer_core::optimize::RareSource::Trade)
                .then(|| {
                    // Each slot's budget comes with its search (the driver
                    // sends it), not with the shop.
                    let shop = self.worker.rare_shop(&config, ask.currency.clone());
                    let search: Box<crate::pob_calc::RareSearch<'static>> =
                        Box::new(move |query: &serde_json::Value, budget| match &shop {
                            Ok(shop) => shop.search(query, budget),
                            Err(e) => Err(crate::pob_calc::RareSearchError {
                                message: e.clone(),
                                again: false,
                            }),
                        });
                    search
                });
            match (
                self.pob.path().map(std::path::Path::to_owned),
                &self.optimizer_run,
            ) {
                (Some(path), None) => {
                    let waker = ctx.clone();
                    let whose = self.optimizer.whose.clone();
                    self.optimizer_run = Some(crate::pob_calc::OptimizeRun::start(
                        self.paths.cache_dir.join("pob-calc"),
                        path.clone(),
                        config.pob_skill.clone(),
                        ask,
                        trade,
                        move || waker.request_repaint(),
                    ));
                    self.optimizer.started(path, whose);
                }
                (None, _) => self.optimizer.failed = Some("no build yet".into()),
                (_, Some(_)) => {}
            }
        }
        // A long search asked for in the window: its own headless process
        // (it runs for days, so it mustn't end with the overlay).
        if let Some(mut ask) = self.optimizer.long.take_start() {
            if ask.currency.is_empty() {
                ask.currency = config.display_currency.clone();
            }
            match self.pob.path().map(std::path::Path::to_owned) {
                Some(build) => {
                    if let Err(e) = start_long_search(&self.paths, &build, &ask) {
                        self.optimizer.long.problem =
                            Some(format!("The long search didn't start: {e:#}"));
                    }
                }
                None => {
                    self.optimizer.long.problem = Some(self.no_build());
                }
            }
        }
        if let Some(preview) = self.optimizer.take_show_tree() {
            self.pob_tree.show(Some(preview));
            self.pob_tree.open = true;
            self.pob_tree_window.fold.open_out();
        }
        if self.optimizer.take_prices_ask() {
            self.worker.unique_prices();
        }
        if let Some(listing) = self.optimizer.take_open_listing() {
            // The Trader's way to a listing's page (one anonymous search
            // narrowed to it); the answer comes back under this name.
            self.worker
                .trader_listing_page(OPTIMIZER_LISTING.to_owned(), listing);
        }
        if let Some(check) = self.optimizer.take_price_check() {
            // Its search is sent at once (a rare's waits for Search by
            // default): "Find similar on trade" asked for it.
            let (x, y) = self.harness.as_ref().map_or_else(win::cursor, Harness::at);
            let anchor = Anchor {
                area: win::work_area_at(x, y),
            };
            match pricer_core::parse(&check.text) {
                Ok(item) => {
                    self.open_site_next = check.open_site;
                    self.worker.check_with(item, anchor, true);
                }
                Err(e) => self.worker.fail(
                    anchor,
                    format!("The optimizer's rare didn't read as an item ({e})."),
                ),
            }
        }
        self.optimizer
            .set_store(self.paths.cache_dir.join("pob-calc").join("optimizer.json"));
        if self.optimizer.long.cache_dir.is_none() {
            self.optimizer.long.cache_dir = Some(self.paths.cache_dir.clone());
        }
        for ask in self.calcs.take_edits() {
            if !self.ask_plan(calcs::CALCS, ask) {
                self.calcs.problem = Some("no build yet".into());
            }
        }
        for ask in self.optimizer.take_edits() {
            if self.ask_plan(optimizer::OPTIMIZER, ask) {
                self.optimizer.editing += 1;
            } else {
                self.optimizer.failed = Some("no build yet".into());
            }
        }
        self.optimizer.build_now = self.pob.path().map(std::path::Path::to_owned);
        if !self.optimizer.open {
            self.optimizer_iconed = false;
            self.optimizer_window = Placed::default();
            if std::mem::take(&mut self.optimizer.keyboard)
                && let Some(game) = self.game
            {
                win::activate(game);
            }
        } else {
            let build = self.pob.current(&crate::pob::place());
            match (build, self.pob.path().map(std::path::Path::to_owned)) {
                (Some(b), Some(path)) => {
                    self.optimizer.problem = None;
                    let (whose, mismatch) = self.whose_build(&b, &path);
                    self.optimizer.whose = Some(whose);
                    self.optimizer.mismatch = mismatch;
                    let now = Some((path, self.pob.saved()));
                    if self.optimizer_build != now {
                        let first = self.optimizer_build.is_none();
                        self.optimizer_build = now;
                        if !first {
                            self.optimizer.build_changed();
                        }
                    }
                    if self.optimizer.wants_info() {
                        self.optimizer.refresh();
                    }
                }
                _ => {
                    self.optimizer.problem = Some(self.no_build());
                }
            }
        }
        let asks = self.optimizer.take_asks();
        if !asks.is_empty() {
            match self.optimizer_build.clone() {
                Some((build, _)) => {
                    for (id, ask) in asks {
                        self.calc.ask(crate::pob_calc::Job {
                            id,
                            calc_dir: self.paths.cache_dir.join("pob-calc"),
                            build: build.clone(),
                            item: None,
                            skill: config.pob_skill.clone(),
                            trader: Some(ask),
                        });
                    }
                }
                None => {
                    for (id, _) in asks {
                        self.optimizer.answered(id, Err("no build yet".into()));
                    }
                }
            }
        }
        // A preview or harness run shows it in the panel.
        if !self.optimizer.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = optimizer::window(
            ctx,
            &mut self.optimizer,
            &mut self.gems,
            &mut self.optimizer_window.fold,
        );
        self.optimizer_window.follow_fold(optimizer::WINDOW_TITLE);
        let saved = [
            config.optimizer_window_x,
            config.optimizer_window_y,
            config.optimizer_window_width,
            config.optimizer_window_height,
        ];
        let min = points_to_pixels(ctx, optimizer::MIN_SIZE);
        if let Some([x, y, w, h]) = self.optimizer_window.keep(
            self.optimizer.open,
            optimizer::WINDOW_TITLE,
            saved,
            hold,
            min,
        ) {
            self.change_config("where the build optimizer is", |c| {
                (c.optimizer_window_x, c.optimizer_window_y) = (x, y);
                (c.optimizer_window_width, c.optimizer_window_height) = (w, h);
            });
        }
        if self.optimizer_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(optimizer::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard,
            // but while a passive is looked for.
            self.keyboard_while_typing(window, self.optimizer.typing, |me| {
                &mut me.optimizer.keyboard
            });
            if !self.optimizer_iconed {
                self.optimizer_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The Build window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on; its
    /// changes go to the build's plan.
    fn show_build(&mut self, ctx: &egui::Context) {
        let config = self.config();
        for change in self.build_win.take_sets() {
            if self.ask_plan(build::BUILD, crate::pob_calc::TraderAsk::SetConfig(change)) {
                self.build_win.setting += 1;
            } else {
                self.build_win.failed = Some("no build yet".into());
            }
        }
        if let Some((site, code)) = self.build_win.take_share() {
            self.worker
                .share_build(config.contact_email.clone(), site, code);
        }
        if let Some(url) = self.build_win.take_open() {
            if let Some(harness) = &mut self.harness {
                harness.opened(url);
            } else if let Err(e) = open::that_detached(&url) {
                tracing::warn!(error = %e, "could not open the browser");
            }
        }
        if !self.build_win.open {
            self.build_win_iconed = false;
            self.build_win_window = Placed::default();
            if std::mem::take(&mut self.build_win.keyboard)
                && let Some(game) = self.game
            {
                win::activate(game);
            }
        } else {
            let build = self.pob.current(&crate::pob::place());
            match (build, self.pob.path().map(std::path::Path::to_owned)) {
                (Some(b), Some(path)) => {
                    self.build_win.problem = None;
                    let (whose, mismatch) = self.whose_build(&b, &path);
                    self.build_win.whose = Some(whose);
                    self.build_win.mismatch = mismatch;
                    let now = Some((path, self.pob.saved()));
                    if self.build_win_build != now {
                        let first = self.build_win_build.is_none();
                        // Another file (not the same one saved again):
                        // what was typed for the old build goes with it.
                        let other = self.build_win_build.as_ref().map(|(p, _)| p)
                            != now.as_ref().map(|(p, _)| p);
                        self.build_win_build = now;
                        if !first {
                            self.build_win.build_changed(other);
                        }
                    }
                    if self.build_win.wants_info() {
                        self.build_win.refresh();
                    }
                }
                _ => {
                    self.build_win.problem = Some(self.no_build());
                }
            }
        }
        let asks = self.build_win.take_asks();
        if !asks.is_empty() {
            match self.build_win_build.clone() {
                Some((build, _)) => {
                    for (id, ask) in asks {
                        self.calc.ask(crate::pob_calc::Job {
                            id,
                            calc_dir: self.paths.cache_dir.join("pob-calc"),
                            build: build.clone(),
                            item: None,
                            skill: config.pob_skill.clone(),
                            trader: Some(ask),
                        });
                    }
                }
                None => {
                    for (id, _) in asks {
                        self.build_win.answered(id, Err("no build yet".into()));
                    }
                }
            }
        }
        // A preview or harness run shows it in the panel.
        if !self.build_win.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = build::window(ctx, &mut self.build_win, &mut self.build_win_window.fold);
        self.build_win_window.follow_fold(build::WINDOW_TITLE);
        let saved = [
            config.build_window_x,
            config.build_window_y,
            config.build_window_width,
            config.build_window_height,
        ];
        let min = points_to_pixels(ctx, build::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.build_win_window
                .keep(self.build_win.open, build::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Items window is", |c| {
                (c.build_window_x, c.build_window_y) = (x, y);
                (c.build_window_width, c.build_window_height) = (w, h);
            });
        }
        if self.build_win_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(build::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard,
            // but while the notes are typed in.
            self.keyboard_while_typing(window, self.build_win.typing, |me| {
                &mut me.build_win.keyboard
            });
            if !self.build_win_iconed {
                self.build_win_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The passive tree window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on; its
    /// changes go to the build's plan.
    fn show_pob_tree(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.pob_tree.configure(&config);
        self.pob_tree.rotations_kept(self.rotation.kept_times());
        if let Some(skill) = self.pob_tree.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        if let Some(rank) = self.pob_tree.take_keep_rank() {
            self.change_config("what Next passives ranks by", |c| {
                c.passives_rank = rank.clone();
            });
        }
        if let Some(name) = self.pob_tree.take_keep_rotation() {
            self.change_config("the skill rotation Next passives ranks by", |c| {
                c.passives_rotation = name.clone();
            });
        }
        for ask in self.pob_tree.take_edits() {
            if self.ask_plan(tree::TREE, ask) {
                self.pob_tree.editing += 1;
            } else {
                self.pob_tree.failed = Some("no build yet".into());
            }
        }
        self.pob_tree.import = tree::Import {
            signed_in: self.importer.account.is_some(),
            busy: self.importer.busy(),
            status: self.importer.status.clone(),
        };
        if self.pob_tree.take_import() {
            self.import_pressed(ctx, &config);
        }
        if !self.pob_tree.open {
            self.pob_tree_iconed = false;
            self.pob_tree_window = Placed::default();
            if std::mem::take(&mut self.pob_tree.keyboard)
                && let Some(game) = self.game
            {
                win::activate(game);
            }
        }
        // Closed too, while Next passives are still being worked out.
        if self.pob_tree.watching() {
            let build = self.pob.current(&crate::pob::place());
            match (build, self.pob.path().map(std::path::Path::to_owned)) {
                (Some(b), Some(path)) => {
                    self.pob_tree.problem = None;
                    let (whose, mismatch) = self.whose_build(&b, &path);
                    self.pob_tree.whose = Some(whose);
                    self.pob_tree.mismatch = mismatch;
                    // By what it says, not when it was saved: the import
                    // writes an unchanged character again every few minutes,
                    // and the passives take PoB a minute or more.
                    let now = Some((path, self.pob.print()));
                    if self.pob_tree_build != now {
                        let first = self.pob_tree_build.is_none();
                        self.pob_tree_build = now;
                        if !first {
                            self.pob_tree.build_changed();
                        }
                    }
                    if self.pob_tree.wants_info() {
                        self.pob_tree.refresh();
                    }
                }
                _ => {
                    self.pob_tree.problem = Some(self.no_build());
                }
            }
        }
        self.pob_tree.note_open();
        let asks = self.pob_tree.take_asks();
        if !asks.is_empty() {
            match self.pob_tree_build.clone() {
                Some((build, _)) => {
                    for (id, ask) in asks {
                        self.calc.ask(crate::pob_calc::Job {
                            id,
                            calc_dir: self.paths.cache_dir.join("pob-calc"),
                            build: build.clone(),
                            item: None,
                            skill: config.pob_skill.clone(),
                            trader: Some(ask),
                        });
                    }
                }
                None => {
                    for (id, _) in asks {
                        self.pob_tree.answered(id, Err("no build yet".into()));
                    }
                }
            }
        }
        // A preview or harness run shows it in the panel.
        if !self.pob_tree.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = tree::window(ctx, &mut self.pob_tree, &mut self.pob_tree_window.fold);
        self.pob_tree_window.follow_fold(tree::WINDOW_TITLE);
        let saved = [
            config.pob_tree_window_x,
            config.pob_tree_window_y,
            config.pob_tree_window_width,
            config.pob_tree_window_height,
        ];
        let min = points_to_pixels(ctx, tree::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.pob_tree_window
                .keep(self.pob_tree.open, tree::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Items window is", |c| {
                (c.pob_tree_window_x, c.pob_tree_window_y) = (x, y);
                (c.pob_tree_window_width, c.pob_tree_window_height) = (w, h);
            });
        }
        if self.pob_tree_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(tree::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard,
            // but while a passive is looked for.
            self.keyboard_while_typing(window, self.pob_tree.typing, |me| {
                &mut me.pob_tree.keyboard
            });
            if !self.pob_tree_iconed {
                self.pob_tree_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The support gems, while the build optimizer shows its Support gems
    /// tab: asked again when the build is saved. Drawn by the optimizer.
    fn show_gems(&mut self) {
        let config = self.config();
        // The Skills window's "Compare supports": the optimizer opens on
        // its Support gems tab, for that group.
        if let Some(group) = self.skills.take_compare() {
            self.optimizer.open = true;
            self.optimizer_window.fold.open_out();
            self.optimizer.page = optimizer::Page::Supports;
            self.gems.set_group(Some(group));
            // A preview or harness run shows one window, in the panel:
            // the optimizer takes the Skills window's place there.
            if let Some(open) = self.open.as_mut()
                && matches!(open.content, Content::Skills)
            {
                open.content = Content::Optimizer;
            }
        }
        self.gems.configure(&config);
        if let Some(rank) = self.gems.take_keep() {
            self.change_config("what Support gems ranks by", |c| {
                c.gems_rank = rank.clone();
            });
        }
        self.gems.open = self.optimizer.open && self.optimizer.page == optimizer::Page::Supports;
        if self.gems.open {
            let build = self.pob.current(&crate::pob::place());
            match (build, self.pob.path().map(std::path::Path::to_owned)) {
                (Some(_), Some(path)) => {
                    self.gems.problem = None;
                    let now = Some((path, self.pob.saved()));
                    if self.gems_build != now {
                        let first = self.gems_build.is_none();
                        self.gems_build = now;
                        if !first {
                            self.gems.build_changed();
                        }
                    }
                    if self.gems.wants_info() {
                        self.gems.refresh();
                    }
                }
                _ => self.gems.problem = Some(self.no_build()),
            }
        }
        let asks = self.gems.take_asks();
        if !asks.is_empty() {
            match self.gems_build.clone() {
                Some((build, _)) => {
                    for (id, ask) in asks {
                        self.calc.ask(crate::pob_calc::Job {
                            id,
                            calc_dir: self.paths.cache_dir.join("pob-calc"),
                            build: build.clone(),
                            item: None,
                            skill: config.pob_skill.clone(),
                            trader: Some(ask),
                        });
                    }
                }
                None => {
                    for (id, _) in asks {
                        self.gems.answered(id, Err("no build yet".into()));
                    }
                }
            }
        }
    }

    /// The Loot filter: kept written on its schedule, open or not; its
    /// window while open.
    fn show_loot_filter(&mut self, ctx: &egui::Context) {
        let config = self.config();
        // "Gear your character can't use" follows the character being
        // played: its class and weapons, from the build the app is on.
        if self.loot_filter.wants_build() {
            let build = self.pob.current(&crate::pob::place());
            // The build's file name names the character (one build per
            // character, the app's rule): its extra weapons are its own.
            let name = self
                .pob
                .path()
                .and_then(|p| p.file_stem())
                .map(|n| n.to_string_lossy().into_owned());
            self.loot_filter
                .follow_build(build.as_deref(), name.as_deref());
        }
        self.loot_filter.tick(ctx, &config, &self.paths.cache_dir);
        // A preview or harness run shows it in the panel.
        if self.preview.is_some() || self.harness.is_some() {
            return;
        }
        if !self.loot_filter.open {
            self.loot_filter_iconed = false;
            self.loot_filter_window = Placed::default();
            return;
        }
        loot_filter::window(
            ctx,
            &mut self.loot_filter,
            &mut self.loot_filter_window.fold,
        );
        self.loot_filter_window
            .follow_fold(loot_filter::WINDOW_TITLE);
        if !self.loot_filter_iconed
            && let Some(window) = win::find(loot_filter::WINDOW_TITLE)
        {
            self.loot_filter_iconed = win::use_exe_icon(window);
        }
    }

    /// The campaign tracker's window, while open.
    fn show_campaign(&mut self, ctx: &egui::Context) {
        if let Some(hide) = self.campaign.take_hide_done() {
            self.change_config("the Campaign window's Hide done", |c| {
                c.campaign_hide_done = hide;
            });
        }
        // A preview or harness run shows the tracker in the panel.
        if self.preview.is_some() || self.harness.is_some() {
            return;
        }
        self.campaign.notice_open();
        if !self.campaign.open {
            self.campaign_iconed = false;
            self.campaign_window = Placed::default();
            return;
        }
        campaign::window(ctx, &mut self.campaign, &mut self.campaign_window.fold);
        self.campaign_window.follow_fold(campaign::WINDOW_TITLE);
        if !self.campaign_iconed
            && let Some(window) = win::find(campaign::WINDOW_TITLE)
        {
            self.campaign_iconed = win::use_exe_icon(window);
        }
    }

    /// The crafting simulator's window, while open; asks for its data the
    /// first time.
    fn show_craft(&mut self, ctx: &egui::Context) {
        if self.craft.wants_data() {
            self.worker.craft_data(&self.config());
        }
        if let Some(arts) = self.craft.wants_art() {
            self.worker.pictures(arts);
        }
        if let Some((n, item)) = self.craft.wants_price() {
            self.worker.craft_price(n, item);
        }
        // A skill picked in the simulator's dropdown: kept, and asked again.
        if let Some(skill) = self.craft.pob.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        // Path of Building's numbers for the item as crafted, after each orb.
        if let Some((id, item)) = self.craft.wants_pob() {
            let config = self.config();
            let build = self.pob.current(&crate::pob::place()).is_some();
            match (build, self.pob.path()) {
                (true, Some(path)) => {
                    self.craft.pob.no_build = false;
                    self.calc.ask(crate::pob_calc::Job {
                        id,
                        calc_dir: self.paths.cache_dir.join("pob-calc"),
                        build: path.to_owned(),
                        item: Some(item),
                        skill: config.pob_skill.clone(),
                        trader: None,
                    });
                }
                _ => {
                    self.craft.pob.no_build = true;
                    self.craft.pob.forget_answer();
                }
            }
        }
        // A preview or harness run shows the simulator in the panel.
        if self.preview.is_some() || self.harness.is_some() {
            return;
        }
        if !self.craft.open {
            self.craft_iconed = false;
            self.craft_window = Placed::default();
            return;
        }
        craft::window(
            ctx,
            &mut self.craft,
            &mut self.icons,
            &mut self.craft_window.fold,
        );
        self.craft_window.follow_fold(craft::WINDOW_TITLE);
        if !self.craft_iconed
            && let Some(window) = win::find(craft::WINDOW_TITLE)
        {
            self.craft_iconed = win::use_exe_icon(window);
        }
    }

    /// The market window, when open; asks for the tab shown when it has no
    /// answer yet.
    fn show_market(&mut self, ctx: &egui::Context) {
        let config = self.config();
        if self.market.favourites != config.market_favourites
            || self.market.alert_pct != config.alert_move_pct
        {
            self.market.favourites = config.market_favourites.clone();
            self.market.alert_pct = config.alert_move_pct;
            self.market.recheck();
        }
        // A league or display currency saved in Settings (or set by a
        // harness step): the boards loaded are of the old one.
        self.market.use_settings(market::BoardsFor::of(&config));
        if let Some(tab) = self.market.wanted() {
            self.worker.market(tab);
        }
        // The Kalguuran gems: the next one due is looked up, and the tab is
        // made again when a price came (no request: its poe.ninja answers
        // are kept an hour).
        if let Some(gem) = self.gem_scan.next(self.market.uses_gems(), &config.league) {
            self.worker
                .price_gem(gem, config.league.clone(), self.gem_scan.pause);
        }
        if let Some(wake) = self.gem_scan.wake() {
            ctx.request_repaint_after(wake);
        }
        if self.market.can_remake_gems()
            && self.gem_scan.take_changed()
            && let Some(tab) = pricer_core::market::tab(pricer_core::kalguuran::KIND)
        {
            self.worker.market(tab);
        }
        self.save_baselines();
        // A preview or harness run shows the Market in the panel.
        if self.preview.is_some() || self.harness.is_some() {
            return;
        }
        // Alerts look again at the favourites' prices every hour: wake up
        // now and then to see whether one is due.
        if config.alert_move_pct > 0 && !config.market_favourites.is_empty() {
            ctx.request_repaint_after(ALERT_WAKE);
        }
        let saved = [
            config.market_window_x,
            config.market_window_y,
            config.market_window_width,
            config.market_window_height,
        ];
        if self.market.open
            && let Some(used) = market::window(
                ctx,
                (saved[0], saved[1]),
                &mut self.market,
                &mut self.icons,
                &mut self.market_window.fold,
            )
        {
            self.market_use(used);
        }
        self.market_window.follow_fold(market::WINDOW_TITLE);
        self.keep_market_place(saved);
        if self.market_window.busy() {
            ctx.request_repaint();
        }
        // The Market's window (on the taskbar) gets the exe's icon at the
        // taskbar's size, once each time it is opened.
        if !self.market.open {
            self.market_iconed = false;
        } else if !self.market_iconed
            && let Some(window) = win::find(market::WINDOW_TITLE)
        {
            self.market_iconed = win::use_exe_icon(window);
        }
        self.save_baselines();
    }

    /// Opens the Market's window where it was last left and saves where
    /// it is moved to and how big it is made ([`Placed::keep`]).
    fn keep_market_place(&mut self, saved: [i32; 4]) {
        if let Some(place) =
            self.market_window
                .keep(self.market.open, market::WINDOW_TITLE, saved, None, (0, 0))
        {
            self.save_market_window_place(place);
        }
    }

    /// Does what a click in the Market asked for.
    fn market_use(&mut self, used: market::MarketUse) {
        match used {
            market::MarketUse::CheckAgain(text) => self.price_text(text),
            market::MarketUse::Clear => {
                self.market.history = Default::default();
                self.save_history();
            }
            market::MarketUse::Seen => self.market.seen(),
            market::MarketUse::Settings => self.open_settings(),
            market::MarketUse::StopLive(id) => {
                self.worker.stop_live(id);
                if let Some(a) = self.market.live.iter_mut().find(|a| a.id == id) {
                    a.stop(None);
                }
            }
            market::MarketUse::RestartLive(id) => self.start_live(id),
            market::MarketUse::RemoveLive(id) => {
                self.worker.stop_live(id);
                self.market.live.retain(|a| a.id != id);
            }
            market::MarketUse::Open(url) => {
                if let Some(harness) = &mut self.harness {
                    harness.opened(url);
                } else if let Err(e) = open::that_detached(&url) {
                    tracing::warn!(error = %e, "could not open the browser");
                }
            }
            market::MarketUse::ToggleFavourite(key) => {
                self.change_config("the market favourites", |c| {
                    if let Some(at) = c.market_favourites.iter().position(|k| *k == key) {
                        c.market_favourites.remove(at);
                    } else {
                        c.market_favourites.push(key.clone());
                    }
                });
            }
        }
    }

    /// Adds a finished check to the recent checks, and saves them.
    fn record(&mut self, id: u64, found: pricer_core::history::Found) {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let Some(entry) = history_entry(self.checked_items.get(id), found, at) else {
            return;
        };
        self.market.history.record(entry);
        self.save_history();
    }

    /// Adds a trade search's answer to the recent checks, unless "Price as
    /// a base" made it (`base::prices_the_item`): that isn't what the item
    /// itself is worth.
    fn record_trade(&mut self, id: u64, q: &TradeQuote) {
        if pricer_core::base::prices_the_item(&q.plan) {
            self.record(id, found_in(q));
        }
    }

    /// "Live alert" in the panel: watch its trade search for new listings.
    fn live_alert(&mut self) {
        let Some(open) = &self.open else { return };
        let Content::Trade { quote, .. } = &open.content else {
            return;
        };
        // No point asking for the session when the alert would be refused.
        if asks_for_session(self.session.is_some(), self.live_refused()) {
            // An open Settings window keeps what was typed in it.
            let config = self.config();
            let cache_dir = self.paths.cache_dir.clone();
            let s = self
                .settings
                .get_or_insert_with(|| settings::Settings::new(&config, false, &cache_dir));
            s.session_status =
                "Live alerts need your POESESSID: paste it below and save it.".into();
            return;
        }
        let title = open
            .item
            .as_ref()
            .map_or_else(|| "a trade search".to_owned(), pricer_core::history::title);
        let existing = self
            .market
            .live
            .iter()
            .find(|a| a.search_id == quote.search_id);
        if let Some(a) = existing {
            if pressed_again(a.running()) == Pressed::Reopen {
                let id = a.id;
                self.start_live(id);
            }
        } else {
            let id = self.next_alert;
            self.next_alert += 1;
            self.market.live.push(market::LiveAlert::new(
                id,
                title,
                quote.search_id.clone(),
                quote.url.clone(),
            ));
            self.start_live(id);
        }
        self.market.open = true;
        self.market_window.fold.open_out();
        self.market.show_tab(market::LIVE);
    }

    /// Opens live alert `id`'s socket, unless too many are open.
    fn start_live(&mut self, id: u64) {
        let running = self
            .market
            .live
            .iter()
            .filter(|a| a.id != id && a.running())
            .count();
        let refusal = live_refusal(running, self.live_refused(), self.session.is_some());
        let session = self.session.clone();
        let Some(a) = self.market.live.iter_mut().find(|a| a.id == id) else {
            return;
        };
        // A run still going (Reopen on one that says it ended) stops first.
        self.worker.stop_live(id);
        if let Some(why) = refusal {
            a.stop(Some(why));
            return;
        }
        let Some(session) = session else {
            return; // `live_refusal` said why already
        };
        let run = a.begin();
        self.worker.live(id, run, a.search_id.clone(), session);
    }

    /// Live alerts are off: the trade site is a stand-in, whose searches
    /// the real site's socket knows nothing of. Only `preview --live` opens
    /// one at the stand-in.
    fn live_refused(&self) -> bool {
        let previewing_live = self.preview.as_ref().is_some_and(|p| p.job().live)
            || self.harness.as_ref().is_some_and(Harness::live);
        crate::check::trade_is_a_stand_in() && !previewing_live
    }

    /// Stops every running live alert, saying why: their sockets were
    /// opened with a session that is now forgotten or replaced.
    fn stop_all_live(&mut self, why: &str) {
        for a in self.market.live.iter_mut().filter(|a| a.running()) {
            self.worker.stop_live(a.id);
            a.stop(Some(why.to_owned()));
        }
    }

    /// Saves the alerts' baselines when they changed.
    fn save_baselines(&mut self) {
        if !std::mem::take(&mut self.market.baselines_changed) || self.paths.user_data_read_only {
            return;
        }
        let path = self.paths.cache_dir.join("alerts.json");
        // Atomically: a crash mid-write mustn't leave a file that reads as empty.
        let written =
            crate::config_file::write_atomically(&path, self.market.baselines.to_json().as_bytes());
        if let Err(e) = written {
            tracing::warn!(error = %e, "could not save the price-move marks");
        }
    }

    fn save_history(&self) {
        if self.paths.user_data_read_only {
            return;
        }
        let path = history_file(&self.paths);
        let written =
            crate::config_file::write_atomically(&path, self.market.history.to_json().as_bytes());
        if let Err(e) = written {
            tracing::warn!(error = %e, "could not save the recent checks");
        }
    }

    /// Keeps where the panel was dragged to, in the config file.
    fn save_panel_position(&mut self, (x, y): (i32, i32)) {
        self.change_config("the panel's place", |c| {
            c.panel_x = x;
            c.panel_y = y;
        });
    }

    fn save_market_window_place(&mut self, [x, y, w, h]: [i32; 4]) {
        self.change_config("the Market window's place", |c| {
            c.market_window_x = x;
            c.market_window_y = y;
            c.market_window_width = w;
            c.market_window_height = h;
        });
    }

    fn save_menu_position(&mut self, x: i32, y: i32) {
        self.change_config("the menu button's place", |c| {
            c.menu_x = x;
            c.menu_y = y;
        });
    }

    /// The favourites moved and live listings not yet seen: the count on
    /// the menu button and its Market row.
    fn market_news(&self) -> usize {
        self.market.moves.len() + self.market.live.iter().map(|a| a.unseen).sum::<usize>()
    }

    /// The menu's rows, as the windows are now.
    fn menu_rows(&self) -> Vec<menu::Row> {
        let config = self.config();
        menu::Entry::ALL
            .into_iter()
            .zip(config.window_hotkeys())
            .map(|(entry, (_, keys))| {
                let (open, enabled, news) = match entry {
                    menu::Entry::Market => (self.market.open, true, self.market_news()),
                    menu::Entry::Campaign => (self.campaign.open, true, 0),
                    menu::Entry::LootFilter => (self.loot_filter.open, true, 0),
                    menu::Entry::Sheet => (self.sheet.open, true, 0),
                    menu::Entry::Calcs => (self.calcs.open, true, 0),
                    menu::Entry::Rotation => (self.rotation.open, true, 0),
                    menu::Entry::PobConfig => (self.pob_config.open, true, 0),
                    menu::Entry::Skills => (self.skills.open, true, 0),
                    menu::Entry::Items => (self.items.open, true, 0),
                    menu::Entry::Tree => (self.pob_tree.open, true, 0),
                    menu::Entry::Build => (self.build_win.open, true, 0),
                    menu::Entry::Optimizer => (self.optimizer.open, true, 0),
                    menu::Entry::Trader => (self.trader.open, true, 0),
                    menu::Entry::Craft => (self.craft.open, true, 0),
                    menu::Entry::Settings => (self.settings.is_some(), true, 0),
                };
                let note = match entry {
                    menu::Entry::Tree => self.pob_tree.menu_note(),
                    _ => None,
                };
                menu::Row {
                    entry,
                    open,
                    enabled,
                    news,
                    keys: keys.trim().to_owned(),
                    note,
                }
            })
            .collect()
    }

    /// Opens the window a menu row names, or closes it when open (the
    /// Settings come to the front instead). A harness run draws the window
    /// in the panel, opened.
    fn menu_pick(&mut self, entry: menu::Entry) {
        self.menu_open = false;
        if self.harness.is_some() {
            let content = match entry {
                menu::Entry::Market => {
                    self.market.open = true;
                    Content::Market
                }
                menu::Entry::Campaign => {
                    self.campaign.open = true;
                    Content::Campaign
                }
                menu::Entry::LootFilter => {
                    self.loot_filter.open = true;
                    Content::LootFilter
                }
                menu::Entry::Trader => {
                    self.trader.open = true;
                    Content::Trader
                }
                menu::Entry::Craft => {
                    self.craft.open = true;
                    Content::Craft
                }
                menu::Entry::Sheet => {
                    self.sheet.open = true;
                    Content::Sheet
                }
                menu::Entry::Calcs => {
                    self.calcs.open = true;
                    Content::Calcs
                }
                menu::Entry::Rotation => {
                    self.rotation.open = true;
                    Content::Rotation
                }
                menu::Entry::PobConfig => {
                    self.pob_config.open = true;
                    Content::PobConfig
                }
                menu::Entry::Skills => {
                    self.skills.open = true;
                    Content::Skills
                }
                menu::Entry::Items => {
                    self.items.open = true;
                    Content::Items
                }
                menu::Entry::Tree => {
                    self.pob_tree.open = true;
                    Content::Tree
                }
                menu::Entry::Build => {
                    self.build_win.open = true;
                    Content::Build
                }
                menu::Entry::Optimizer => {
                    self.optimizer.open = true;
                    Content::Optimizer
                }
                menu::Entry::Settings => {
                    self.open_settings();
                    Content::Settings
                }
            };
            if let Some(open) = self.open.as_mut() {
                open.content = content;
            }
            return;
        }
        match entry {
            menu::Entry::Market => self.market.open = !self.market.open,
            menu::Entry::Campaign => self.campaign.open = !self.campaign.open,
            menu::Entry::LootFilter => self.loot_filter.open = !self.loot_filter.open,
            menu::Entry::Trader => self.trader.open = !self.trader.open,
            menu::Entry::Craft => self.craft.open = !self.craft.open,
            menu::Entry::Sheet => self.sheet.open = !self.sheet.open,
            menu::Entry::Calcs => self.calcs.open = !self.calcs.open,
            menu::Entry::Rotation => self.rotation.open = !self.rotation.open,
            menu::Entry::PobConfig => self.pob_config.open = !self.pob_config.open,
            menu::Entry::Skills => self.skills.open = !self.skills.open,
            menu::Entry::Items => self.items.open = !self.items.open,
            menu::Entry::Tree => self.pob_tree.open = !self.pob_tree.open,
            menu::Entry::Build => self.build_win.open = !self.build_win.open,
            menu::Entry::Optimizer => self.optimizer.open = !self.optimizer.open,
            menu::Entry::Settings => self.open_settings(),
        }
    }

    /// The menu button (unless turned off, and only while the game or one
    /// of our windows is in front) and, while open, its list of windows.
    fn show_menu(&mut self, ctx: &egui::Context) {
        // A preview or harness run draws the list in the panel.
        if self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let config = self.config();
        let shown = config.menu_button && self.shared.game_in_front.load(Ordering::Relaxed);
        let at = (config.menu_x, config.menu_y);
        let news = self.market_news();
        let used = self
            .menu_button
            .show(ctx, shown, &menu::MENU_BUTTON, at, self.menu_open, news);
        if used.clicked {
            self.menu_open = !self.menu_open;
        }
        if let Some((x, y)) = used.dropped {
            self.menu_open = false;
            self.save_menu_position(x, y);
        }
        if !shown || self.menu_button.grab.is_some() {
            self.menu_open = false;
        }
        if !self.menu_open {
            self.menu_pressed = false;
            return;
        }
        let rows = self.menu_rows();
        if let Some(entry) = menu::list(ctx, at, &rows) {
            self.menu_pick(entry);
            return;
        }
        // A press anywhere else (the game, another window) closes it: the
        // list never has the keyboard, so egui can't tell it lost focus.
        let pressed = win::primary_button_down();
        if pressed && !self.menu_pressed {
            let rects: Vec<_> = [self.menu_button.window, win::find(menu::LIST_TITLE)]
                .into_iter()
                .flatten()
                .filter_map(|w| {
                    let (x, y) = win::window_at(w)?;
                    let (width, height) = win::window_size(w)?;
                    Some((x, y, width, height))
                })
                .collect();
            if menu::outside(win::cursor(), &rects) {
                self.menu_open = false;
            }
        }
        self.menu_pressed = pressed;
        if self.menu_open {
            if let Some(list) = win::find(menu::LIST_TITLE) {
                win::set_styles(list, true);
            }
            ctx.request_repaint_after(MENU_LOOK_EVERY);
        }
    }

    /// Changes the config (`what` names it, for the log) and saves it; an
    /// open Settings window gets the change too.
    fn change_config(&mut self, what: &str, change: impl Fn(&mut Config)) {
        let before = self.config();
        let mut config = before.clone();
        change(&mut config);
        let intended = config.clone();
        // Over the file as it is: a key edited by hand meanwhile stays.
        // (Not at all in a preview or harness run on the user's own config.)
        if !self.paths.config_read_only {
            match crate::config_file::save_merged(&self.paths.config_file, &before, &config) {
                Ok(saved) => config = saved,
                Err(e) => tracing::warn!(error = %e, "could not save {what}"),
            }
        }
        if let Some(settings) = &mut self.settings {
            change(&mut settings.config);
        }
        crate::pob_calc::set_patches_off(&config.pob_patches_off);
        *self.shared.config.lock().unwrap() = config.clone();
        if brings_hand_edits(&intended, &config) {
            // The file had keys edited by hand (a league, say): the worker's
            // pricer is made again with them, as a Save does. Audit: only
            // the app's copy took them, so the Market asked for the new
            // league's boards but the pricer answered for the old one, its
            // answers were dropped as another league's, and the tabs spun
            // for ever.
            self.worker.reload(&config);
            self.market.pricer_rebuilt();
        }
    }

    /// Sets the fonts and loads the tooltip art for `game_look`, from what
    /// `game_ui` extracted (or egui's own, when off or not there).
    fn refresh_look(&mut self, ctx: &egui::Context) {
        let on = self.config().game_look;
        let fonts = look::set_fonts(ctx, &self.paths.cache_dir, on);
        self.look = look::load(ctx, &self.paths.cache_dir, on);
        look::set_art(ctx, self.look.as_ref());
        tracing::debug!(on, fonts, art = self.look.is_some(), "game look");
    }

    /// Opens the Settings (from the tray, or the Market's gear), or brings
    /// them to the front when they are open already (behind the game).
    fn open_settings(&mut self) {
        if self.settings.is_none() {
            let config = self.config();
            self.settings = Some(settings::Settings::new(
                &config,
                self.session.is_some(),
                &self.paths.cache_dir,
            ));
        } else {
            self.settings_to_front = true;
            self.settings_window.fold.open_out();
        }
        // A harness run draws the Settings in the panel.
        if self.harness.is_some()
            && let Some(open) = self.open.as_mut()
        {
            open.content = Content::Settings;
        }
    }

    fn show_settings(&mut self, ctx: &egui::Context) {
        let Some(mut settings) = self.settings.take() else {
            self.settings_to_front = false;
            self.settings_window = Placed::default();
            return;
        };
        if std::mem::take(&mut self.settings_to_front) && self.harness.is_none() {
            ctx.send_viewport_cmd_to(
                egui::ViewportId::from_hash_of(settings::VIEWPORT),
                egui::ViewportCommand::Focus,
            );
        }
        // A harness run draws the Settings in the panel.
        let outcome = if self.harness.is_some() {
            self.settings_clicked
                .take()
                .unwrap_or(settings::Outcome::Open)
        } else {
            let outcome = settings::show(
                ctx,
                &mut settings,
                &self.paths,
                &hotkeys_status(&self.hotkey_status, &self.window_hotkey_status),
                &mut self.settings_window.fold,
            );
            self.settings_window.follow_fold(settings::WINDOW_TITLE);
            outcome
        };
        match outcome {
            settings::Outcome::ForgetSession
                if self.harness.as_ref().is_some_and(Harness::live) =>
            {
                self.session = None;
                self.login.kill();
                self.stop_all_live("stopped: the session was forgotten");
                settings.session_saved = false;
                settings.session_status = "Forgotten for this harness run.".into();
                self.settings = Some(settings);
            }
            // Any other harness run never stores or deletes a session.
            settings::Outcome::SaveSession(_)
            | settings::Outcome::LogIn
            | settings::Outcome::ForgetSession
                if self.harness.as_ref().is_some_and(|h| !h.live()) =>
            {
                settings.session_status = "Not in a harness run.".into();
                self.settings = Some(settings);
            }
            // A scripted run never signs in to GGG or writes a build.
            settings::Outcome::PobSignIn
            | settings::Outcome::PobSignOut
            | settings::Outcome::PobImportNow(_)
                if self.harness.is_some() =>
            {
                self.importer.status = "Not in a harness run.".into();
                self.settings = Some(settings);
            }
            settings::Outcome::PobSignIn => {
                let waker = ctx.clone();
                self.importer.sign_in(
                    self.config().contact_email,
                    self.paths.cache_dir.clone(),
                    move || waker.request_repaint(),
                );
                self.settings = Some(settings);
            }
            settings::Outcome::PobSignOut => {
                self.importer.sign_out(&self.paths.cache_dir);
                self.settings = Some(settings);
            }
            settings::Outcome::PobImportNow(config) => {
                let req = self.import_request(&config);
                let waker = ctx.clone();
                self.importer.import(req, move || waker.request_repaint());
                self.settings = Some(settings);
            }
            settings::Outcome::Open => self.settings = Some(settings),
            settings::Outcome::Closed => {}
            settings::Outcome::Saved(config) => {
                let old_hotkey = self.config().hotkey;
                let hotkey_changed = config.hotkey != old_hotkey;
                // A hotkey that can't be used isn't saved: the old one stays,
                // in the app and in the file.
                if hotkey_changed && self.hotkeys.is_some() && !self.register_hotkey(&config.hotkey)
                {
                    settings.status = format!("Not saved. {}", self.hotkey_status);
                } else {
                    // Over the file as it is: a key edited by hand meanwhile, and
                    // not changed here, stays.
                    let before = self.config();
                    let saved = if self.paths.config_read_only {
                        // A preview or harness run on the user's own config.
                        Ok((*config).clone())
                    } else {
                        crate::config_file::save_merged(&self.paths.config_file, &before, &config)
                    };
                    match saved {
                        Err(e) => {
                            settings.status = format!("Could not save: {e:#}");
                            if hotkey_changed {
                                self.register_hotkey(&old_hotkey);
                            }
                        }
                        Ok(saved) => {
                            // A hotkey edited by hand in the file meanwhile
                            // (and not here) is the one saved: register it,
                            // so the status says what is really in place.
                            // And one not in place (another program held it
                            // when the app started) is tried again: Save is
                            // the user's way to retry it. (Audit: an
                            // unchanged hotkey was never registered again,
                            // so the app stayed without one until restarted.)
                            if retries_hotkey(
                                saved.hotkey != config.hotkey,
                                self.hotkey.is_some(),
                                self.hotkeys.is_some(),
                            ) {
                                self.register_hotkey(&saved.hotkey);
                            }
                            let look_changed = saved.game_look != before.game_look;
                            *self.shared.config.lock().unwrap() = saved.clone();
                            self.worker.reload(&saved);
                            // The email just given is what the first copy
                            // of PoB waited for: a new user would otherwise
                            // sit for minutes until the next look.
                            if self.harness.is_none()
                                && saved.contact().is_some()
                                && crate::pob_calc::not_fetched(&self.paths.cache_dir)
                            {
                                self.worker.first_pob_copy(saved.contact_email.clone());
                            }
                            self.market.pricer_rebuilt();
                            self.craft.settings_changed();
                            if look_changed {
                                self.refresh_look(ctx);
                            }
                            settings.config = saved;
                            settings.status = format!("Saved. {}", self.hotkey_status);
                        }
                    }
                }
                self.settings = Some(settings);
            }
            settings::Outcome::Price(text) => {
                self.price_text(text);
                self.settings = Some(settings);
            }
            settings::Outcome::SaveSession(text) => {
                // Put back first: keeping it marks it saved there.
                self.settings = Some(settings);
                let status = match pricer_net::live::Session::new(&text) {
                    None => "That doesn't look like a POESESSID (letters and digits).".into(),
                    Some(s) => self.keep_session(s).unwrap_or_else(|e| e),
                };
                if let Some(settings) = &mut self.settings {
                    settings.session_status = status;
                }
            }
            settings::Outcome::LogIn => {
                self.settings = Some(settings);
                self.open_login(ctx);
            }
            settings::Outcome::PobUpdateNow => {
                settings.update_note =
                    Some(("Looking for newer build calculations...".to_owned(), None));
                self.worker.pob_update_now(self.config().contact_email);
                self.settings = Some(settings);
            }
            settings::Outcome::PobGoBack => {
                let note = match crate::pob_copy::go_back(&self.paths.cache_dir) {
                    Ok(Some((from, to))) => {
                        format!("Back to build calculations {to} (from {from}).")
                    }
                    Ok(None) => "There's no earlier version to go back to.".to_owned(),
                    Err(e) => format!("Couldn't go back: {e:#}"),
                };
                settings.pob_copy = settings::pob_copy_line(&self.paths.cache_dir);
                settings.update_note = Some((note, None));
                self.settings = Some(settings);
            }
            settings::Outcome::CheckForUpdates => {
                settings.update_offer = None;
                settings.update_note = Some(("Checking for updates...".to_owned(), None));
                self.worker.check_update(self.config().contact_email);
                self.settings = Some(settings);
            }
            settings::Outcome::UpdateNow(release) => {
                if let Some(exe) = &self.exe {
                    settings.update_note =
                        Some((format!("Downloading version {}...", release.tag_name), None));
                    self.worker
                        .install_update(self.config().contact_email, *release, exe.clone());
                }
                self.settings = Some(settings);
            }
            settings::Outcome::OpenUrl(url) => {
                if let Some(harness) = &mut self.harness {
                    harness.opened(url);
                } else if let Err(e) = open::that_detached(&url) {
                    tracing::warn!(error = %e, "could not open the browser");
                }
                self.settings = Some(settings);
            }
            settings::Outcome::ForgetSession => {
                // Forgotten for this run whatever happens to the file.
                self.session = None;
                self.login.kill();
                self.stop_all_live("stopped: the session was forgotten");
                let path = session::file(&self.paths.cache_dir);
                settings.session_status = match session::forget(&path) {
                    Ok(()) => {
                        settings.session_saved = false;
                        settings.session_unreadable = None;
                        // The login window's browser remembers the login
                        // too: forgetting one without the other would leave
                        // a way straight back in.
                        match login::forget_profile(&self.paths.cache_dir) {
                            Ok(()) => "Forgotten; live alerts using it are stopped.".into(),
                            Err(e) => format!(
                                "Forgotten, but the login window's own files couldn't be \
                                 deleted ({e}): press Forget again in a moment."
                            ),
                        }
                    }
                    Err(e) => format!(
                        "Forgotten until the app restarts, and live alerts using it \
                         are stopped, but {} couldn't be deleted: {e}",
                        path.display()
                    ),
                };
                self.settings = Some(settings);
            }
        }
    }
}

/// The most the Settings drawn in the panel (a harness run) take, in points.
const SETTINGS_HEIGHT: f32 = 680.0;
/// The crafting simulator drawn in the panel (harness and preview runs
/// only): tall enough for the item, the orbs, omens and essences and the
/// history without scrolling, on any monitor the harness uses (the side
/// one is 2048 points tall).
const CRAFT_PANEL_HEIGHT: f32 = 1500.0;

/// The price hotkey's status, and the window hotkeys' problems if any.
fn hotkeys_status(price: &str, windows: &str) -> String {
    if windows.is_empty() {
        price.to_owned()
    } else {
        format!("{price}\nWindow hotkeys: {windows}")
    }
}

/// How often an open menu looks for a press outside it.
const MENU_LOOK_EVERY: Duration = Duration::from_millis(80);

/// A floating button over the game (the menu's): its window, once found (to keep it from taking the keyboard from the game),
/// and its drag.
#[derive(Default)]
struct Floating {
    window: Option<Window>,
    grab: Option<win::Grab>,
}

/// What a floating button was used for this frame.
#[derive(Default)]
struct FloatingUse {
    clicked: bool,
    /// Let go after a drag here, in unscaled points (as the config keeps it).
    dropped: Option<(i32, i32)>,
}

impl Floating {
    /// Draws the button `which` at `at` when `shown`; while it is dragged it
    /// follows the cursor.
    fn show(
        &mut self,
        ctx: &egui::Context,
        shown: bool,
        which: &menu::Floating,
        at: (i32, i32),
        open: bool,
        alerts: usize,
    ) -> FloatingUse {
        let mut out = FloatingUse::default();
        if !shown {
            // Not drawn this frame, so egui closes its window: find the
            // new one when it is back.
            self.window = None;
            self.grab = None;
            return out;
        }
        let used = menu::button(ctx, which, at, open, alerts);
        out.clicked = used.clicked;
        if self.window.is_none() {
            self.window = win::find(which.title);
        }
        if used.drag_started
            && let Some(button) = self.window
        {
            self.grab = win::Grab::start(button, which.title);
        }
        match self.grab.as_ref().map(win::Grab::follow) {
            None => {}
            Some(win::Grabbed::Moving(_)) => ctx.request_repaint(),
            Some(win::Grabbed::Dropped((x, y))) => {
                self.grab = None;
                let points = |v: i32| (v as f32 / used.ppp.max(0.1)).round() as i32;
                out.dropped = Some((points(x), points(y)));
            }
        }
        if let Some(button) = self.window {
            win::set_styles(button, true);
        }
        out
    }
}

/// How often the foreground window is looked at, for the floating buttons.
const FRONT_EVERY: Duration = Duration::from_millis(250);

/// Watches which window is in front and wakes the UI when the game (or one
/// of ours) comes to the front or leaves it, so the menu button follows.
/// Frames are drawn only on a change, not each look.
fn spawn_front_thread(shared: Arc<Shared>, ctx: egui::Context) {
    let spawned = std::thread::Builder::new()
        .name("front".into())
        .spawn(move || {
            loop {
                let title = shared.config.lock().unwrap().window_title.clone();
                let in_front = win::game_or_ours_in_front(&title);
                if shared.game_in_front.swap(in_front, Ordering::Relaxed) != in_front {
                    ctx.request_repaint();
                }
                std::thread::sleep(FRONT_EVERY);
            }
        });
    if let Err(e) = spawned {
        tracing::error!(error = %e, "could not watch the foreground window; the menu button stays hidden");
    }
}

const CLIPBOARD_EVERY: Duration = Duration::from_millis(150);

/// Prices item text the game puts on the clipboard by itself (the trade
/// market's copy button, or Ctrl+C over an item) while it's the foreground
/// window. Nothing is sent to the game: the clipboard is only read, when
/// its sequence number moves, and never written.
fn spawn_clipboard_thread(shared: Arc<Shared>, worker: Arc<Worker>) {
    let spawned = std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            loop {
                std::thread::sleep(CLIPBOARD_EVERY);
                if !shared.clip.changed() {
                    continue;
                }
                let (enabled, title) = {
                    let config = shared.config.lock().unwrap();
                    (config.price_copied_items, config.window_title.clone())
                };
                if !enabled {
                    continue;
                }
                let Some((game, front)) = win::foreground() else {
                    continue;
                };
                if front != title {
                    continue;
                }
                // The game may still hold the clipboard open: a few tries.
                let mut text = None;
                for _ in 0..5 {
                    text = clipboard_text();
                    if text.is_some() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                let Some(text) = text else { continue };
                let anchor = Anchor {
                    area: win::work_area_of(game),
                };
                match copied_item(&text) {
                    None => {}
                    Some(Ok(item)) => {
                        tracing::info!(name = %item.name, "copied in the game");
                        worker.check(item, anchor);
                    }
                    Some(Err(e)) => {
                        worker.fail(anchor, format!("Couldn't read the copied text: {e}"))
                    }
                }
            }
        });
    if let Err(e) = spawned {
        tracing::error!(error = %e, "could not watch the clipboard; items copied in the game aren't priced");
    }
}

/// The item in text the game copied: `None` when it isn't an item's text
/// at all (a chat line, a name), which is left alone.
fn copied_item(text: &str) -> Option<Result<ParsedItem, pricer_core::ParseError>> {
    match pricer_core::parse(text) {
        Err(pricer_core::ParseError::NotAnItem) => None,
        other => Some(other),
    }
}

/// The hotkey thread: copy the item, then hand it to the worker.
fn spawn_hotkey_thread(shared: Arc<Shared>, worker: Arc<Worker>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("hotkey".into())
        .spawn(move || {
            for event in GlobalHotKeyEvent::receiver().iter() {
                // A window's hotkey: the UI opens or closes it.
                let window = shared
                    .window_keys
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|(id, _)| *id == event.id())
                    .map(|(_, entry)| *entry);
                if let Some(entry) = window {
                    if event.state() == HotKeyState::Pressed {
                        shared.window_pressed.lock().unwrap().push(entry);
                        ctx.request_repaint();
                    }
                    continue;
                }
                if event.id() != shared.hotkey_id.load(Ordering::Relaxed) || event.state() != HotKeyState::Pressed {
                    continue;
                }
                let config = shared.config.lock().unwrap().clone();
                let started = Instant::now();
                // What the copy does to the clipboard (the game's copy, then
                // what was there put back) isn't a copy of the game's own.
                let own = shared.clip.own_writes();
                let result = capture::capture(&config.window_title, capture::main_key_vk(&config.hotkey), config.restore_clipboard);
                drop(own);
                match result {
                    Ok(captured) => {
                        let anchor = Anchor { area: win::work_area_of(captured.game) };
                        match pricer_core::parse(&captured.text) {
                            Ok(item) => {
                                tracing::info!(elapsed = ?started.elapsed(), name = %item.name, "captured");
                                worker.check(item, anchor);
                            }
                            Err(e) => worker.fail(anchor, format!("Couldn't read the copied text: {e}")),
                        }
                    }
                    Err(capture::CaptureError::NotTheGame(title)) => {
                        tracing::info!(foreground = %title, "hotkey ignored: the game isn't the foreground window");
                    }
                    Err(e) => {
                        tracing::info!(error = %e, "hotkey: nothing priced");
                        let (x, y) = win::cursor();
                        worker.fail(Anchor { area: win::work_area_at(x, y) }, e.to_string());
                    }
                }
            }
        })
        .expect("a thread can start");
}

fn tray(ctx: &egui::Context) -> (MenuIds, Option<TrayIcon>, Receiver<MenuEvent>) {
    let price_clipboard = MenuItem::new("Price the clipboard", true, None);
    let market = MenuItem::new("Market at a glance", true, None);
    let campaign = MenuItem::new("Campaign tracker", true, None);
    let trader = MenuItem::new("Trade for items (PoB)", true, None);
    let sheet = MenuItem::new("Character (PoB)", true, None);
    let calcs = MenuItem::new("Calcs (PoB)", true, None);
    let rotation = MenuItem::new("Skill rotation (PoB)", true, None);
    let pob_config = MenuItem::new("Configuration (PoB)", true, None);
    let skills = MenuItem::new("Skills (PoB)", true, None);
    let items = MenuItem::new("Items (PoB)", true, None);
    let pob_tree = MenuItem::new("Passive tree and next passives (PoB)", true, None);
    let build_win = MenuItem::new("Build: notes, code, share (PoB)", true, None);
    let optimizer = MenuItem::new("Build optimizer and support gems (PoB)", true, None);
    let settings = MenuItem::new("Settings...", true, None);
    let reload = MenuItem::new("Reload data", true, None);
    let logs = MenuItem::new("Open logs folder", true, None);
    let update = MenuItem::new("Check for updates", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    let separator = PredefinedMenuItem::separator();
    if let Err(e) = menu.append_items(&[
        &price_clipboard,
        &market,
        &campaign,
        &sheet,
        &calcs,
        &rotation,
        &pob_config,
        &skills,
        &items,
        &pob_tree,
        &build_win,
        &optimizer,
        &trader,
        &settings,
        &reload,
        &logs,
        &update,
        &separator,
        &quit,
    ]) {
        tracing::error!(error = %e, "tray menu");
    }
    let ids = MenuIds {
        price_clipboard: price_clipboard.id().clone(),
        market: market.id().clone(),
        campaign: campaign.id().clone(),
        trader: trader.id().clone(),
        sheet: sheet.id().clone(),
        calcs: calcs.id().clone(),
        rotation: rotation.id().clone(),
        pob_config: pob_config.id().clone(),
        skills: skills.id().clone(),
        items: items.id().clone(),
        pob_tree: pob_tree.id().clone(),
        build_win: build_win.id().clone(),
        optimizer: optimizer.id().clone(),
        settings: settings.id().clone(),
        reload: reload.id().clone(),
        logs: logs.id().clone(),
        update: update.id().clone(),
        quit: quit.id().clone(),
    };
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let waker = ctx.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        let _ = tx.lock().unwrap().send(event);
        waker.request_repaint();
    })));
    // The exe's own icon at the tray's size for this screen (sharp at any
    // scaling); the 32 px picture only if that can't be loaded.
    let icon = tray_icon::Icon::from_resource(1, None)
        .or_else(|_| tray_icon::Icon::from_rgba(icon_rgba(32), 32, 32))
        .ok();
    let mut builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(format!("poe2-pricer {}", pricer_net::VERSION));
    if let Some(icon) = icon {
        builder = builder.with_icon(icon);
    }
    let tray = builder
        .build()
        .inspect_err(|e| tracing::error!(error = %e, "no tray icon"))
        .ok();
    (ids, tray, rx)
}

/// The app's icon at 32 px for the tray and the windows, as RGBA: the
/// exe's own icon (assets/, drawn by scripts/draw_icon.py) at that size.
fn icon_rgba(size: u32) -> Vec<u8> {
    let (at, rgba) = textures::png_rgba(include_bytes!("../../assets/icon-32.png"))
        .expect("the icon in assets/ is an 8-bit RGBA PNG");
    assert_eq!(at, [size; 2], "assets/icon-32.png");
    rgba
}

fn clipboard_text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

/// What an installed update's restart waits for, if anything: the panel,
/// any window the menu lists (the Settings and the Market among them), a
/// live alert running, an optimizer search, an import. Until the 2026-12-18
/// audit (finding 8) only the panel, Settings and Market were looked at,
/// so a restart closed a PoB window mid-edit and killed an optimizer
/// search, a craft session, the Trader or an import.
fn restart_waits_for(
    windows: &[menu::Row],
    panel: bool,
    live: bool,
    optimizing: bool,
    importing: bool,
    passives: bool,
) -> Option<&'static str> {
    if panel {
        return Some("the panel");
    }
    if let Some(row) = windows.iter().find(|r| r.open) {
        return Some(row.entry.label());
    }
    [
        (live, "a live alert"),
        (optimizing, "an optimizer search"),
        (importing, "an import"),
        (passives, "the next passives"),
    ]
    .into_iter()
    .find_map(|(busy, what)| busy.then_some(what))
}

/// Starts `poe2-pricer optimize --long` on `build` with the window's
/// set-up `ask` (written beside the long search's state for the program
/// to read), headless and detached from the overlay: closing the overlay,
/// or an update restarting it, doesn't end it. Its output goes to a log
/// file beside its state.
fn start_long_search(
    paths: &crate::paths::Paths,
    build: &std::path::Path,
    ask: &pricer_core::optimize::OptimizeRequest,
) -> anyhow::Result<()> {
    use anyhow::Context;
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    let state = crate::long_search::state_path(&paths.cache_dir, build, ask);
    let dir = state.parent().context("no folder for the long search")?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let ask_file = state.with_extension("ask.json");
    std::fs::write(&ask_file, serde_json::to_string_pretty(ask)?)
        .with_context(|| format!("writing {}", ask_file.display()))?;
    let log = std::fs::File::create(state.with_extension("log"))
        .context("creating the long search's log")?;
    // Windows hands a new process every handle of ours marked inheritable,
    // whatever its own stdio: the overlay's stdout and stderr (a pipe, when
    // something such as harness_mock.py reads them) went to the long search
    // too, and whoever waited for that pipe to close waited on a search
    // that runs for days (found on Ches's PC). The overlay needs no child
    // to inherit them: its helpers get pipes of their own.
    keep_our_stdio_to_ourselves();
    let exe = long_search_exe(&paths.cache_dir)?;
    std::process::Command::new(exe)
        .arg("--config")
        .arg(&paths.config_file)
        .arg("--cache-dir")
        .arg(&paths.cache_dir)
        .arg("optimize")
        .arg("--file")
        .arg(build)
        .arg("--long")
        .arg("--ask-file")
        .arg(&ask_file)
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS | BELOW_NORMAL_PRIORITY_CLASS)
        .spawn()
        .context("starting poe2-pricer optimize --long")?;
    LONG_STARTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(state);
    Ok(())
}

/// The program a long search runs from: a copy of this one, kept in the
/// long searches' folder (`bin/poe2-pricer-<version>.exe`), not the
/// overlay's own file. Ches (2026-12-19): an update stopped his
/// optimizer, and a long search must run on through the overlay's
/// self-updates and restarts. The overlay's own exe is renamed and
/// replaced by an update (and its old file deleted at the next one), and
/// the search starts helpers from its own program again every 12 hours
/// and when the build changes; its own copy is never touched by an
/// update. Copies of other versions are deleted when nothing runs them
/// (Windows refuses to delete a running program, which keeps those).
fn long_search_exe(cache_dir: &std::path::Path) -> anyhow::Result<std::path::PathBuf> {
    use anyhow::Context;
    let ours = std::env::current_exe().context("finding poe2-pricer")?;
    let bin = crate::long_search::dir(cache_dir).join("bin");
    std::fs::create_dir_all(&bin).with_context(|| format!("creating {}", bin.display()))?;
    let name = format!("poe2-pricer-{}.exe", env!("CARGO_PKG_VERSION"));
    let copy = bin.join(&name);
    if let Ok(list) = std::fs::read_dir(&bin) {
        for entry in list.flatten() {
            if entry.file_name().to_string_lossy() != name {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    // The same size as ours: copied whole (a copy cut short by a crash
    // would be the wrong size and is made again).
    let same = |a: &std::path::Path, b: &std::path::Path| matches!((std::fs::metadata(a), std::fs::metadata(b)), (Ok(x), Ok(y)) if x.len() == y.len());
    if !same(&ours, &copy) {
        // Written beside, then renamed in: never a half-written program
        // under the name a search starts.
        let part = bin.join(format!("{name}.part"));
        std::fs::copy(&ours, &part)
            .with_context(|| format!("copying poe2-pricer to {}", part.display()))?;
        if let Err(e) = std::fs::rename(&part, &copy) {
            // A copy of this version running already (same name, can't be
            // replaced): it's the same program, use it.
            let _ = std::fs::remove_file(&part);
            if !copy.exists() {
                return Err(e).with_context(|| format!("putting {} in place", copy.display()));
            }
        }
    }
    Ok(copy)
}

/// The long searches this run of the app started (their state files),
/// for the harness to stop when its script ends.
static LONG_STARTED: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Asks every long search this run started to stop (the harness, at the
/// end of a script: a test's search mustn't outlive it).
fn stop_long_searches_started() {
    let started = std::mem::take(
        &mut *LONG_STARTED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    for state in started {
        if let Err(e) = crate::long_search::ask_stop(&state) {
            tracing::warn!(error = format!("{e:#}"), "asking a long search to stop");
        }
    }
}

/// Marks this process's standard handles not to be inherited (see
/// start_long_search).
fn keep_our_stdio_to_ourselves() {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{
        HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation,
    };
    for raw in [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ] {
        if raw.is_null() {
            continue;
        }
        // SAFETY: a handle of this process's own (or a stale value, which
        // the call refuses); only its inherit flag is changed.
        let _ =
            unsafe { SetHandleInformation(HANDLE(raw), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Audit (2026-12-18), finding 8: an update restarted the app under
    /// any window but the panel, Settings and Market.
    #[test]
    fn an_update_waits_for_every_window_and_background_work() {
        let rows = |open: Option<menu::Entry>| {
            menu::Entry::ALL
                .into_iter()
                .map(|entry| menu::Row {
                    entry,
                    open: Some(entry) == open,
                    enabled: true,
                    news: 0,
                    keys: String::new(),
                    note: None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            restart_waits_for(&rows(None), false, false, false, false, false),
            None
        );
        for entry in menu::Entry::ALL {
            assert_eq!(
                restart_waits_for(&rows(Some(entry)), false, false, false, false, false),
                Some(entry.label())
            );
        }
        assert!(restart_waits_for(&rows(None), true, false, false, false, false).is_some());
        assert!(restart_waits_for(&rows(None), false, true, false, false, false).is_some());
        assert!(restart_waits_for(&rows(None), false, false, true, false, false).is_some());
        assert!(restart_waits_for(&rows(None), false, false, false, true, false).is_some());
        assert!(restart_waits_for(&rows(None), false, false, false, false, true).is_some());
    }

    /// Ches's side monitors are at 150% and 125%.
    #[test]
    fn a_folded_window_goes_by_its_own_monitors_scale() {
        assert_eq!(in_pixels([340.0, 32.0], 1.5), (510, 48));
        assert_eq!(in_pixels([340.0, 32.0], 1.25), (425, 40));
        assert_eq!(rescaled((1200, 1000), 1.5, 1.5), (1200, 1000));
        assert_eq!(rescaled((1200, 960), 1.5, 1.25), (1000, 800));
        assert_eq!(rescaled((1200, 1000), 0.0, 1.25), (1200, 1000));
    }

    fn item(name: &str) -> ParsedItem {
        let path = format!("{}/../../fixtures/items/{name}", env!("CARGO_MANIFEST_DIR"));
        pricer_core::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn only_an_items_text_copied_in_the_game_is_priced() {
        assert!(copied_item("hello from chat").is_none());
        assert!(copied_item("").is_none());
        let rare = std::fs::read_to_string(format!(
            "{}/../../fixtures/items/ee2_rare_item.txt",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        assert!(matches!(copied_item(&rare), Some(Ok(_))));
        assert!(
            matches!(copied_item("Item Class: Bows\n"), Some(Err(_))),
            "an item's text that can't be read says so"
        );
    }

    #[test]
    fn the_tray_icon_is_the_exes_icon_at_32_px() {
        let rgba = icon_rgba(32);
        assert_eq!(rgba.len(), 32 * 32 * 4);
        assert_eq!(rgba[3], 0, "a transparent corner");
        assert_eq!(rgba[(16 * 32 + 10) * 4 + 3], 255, "an opaque coin");
    }

    #[test]
    fn live_alerts_are_refused_in_order_and_ask_for_a_session_only_if_useful() {
        assert_eq!(live_refusal(0, false, true), None);
        let full = live_refusal(LIVE_MOST, true, false).unwrap();
        assert!(full.contains("at most"), "too many comes first: {full}");
        let stand_in = live_refusal(0, true, false).unwrap();
        assert!(stand_in.contains("stand-in"), "then a stand-in: {stand_in}");
        let none = live_refusal(LIVE_MOST - 1, false, false).unwrap();
        assert!(none.contains("POESESSID"), "then no session: {none}");

        assert!(asks_for_session(false, false));
        assert!(!asks_for_session(false, true), "refused anyway: don't ask");
        assert!(!asks_for_session(true, false));
    }

    #[test]
    fn a_league_edited_by_hand_reaches_the_pricer_with_the_next_change() {
        let before = Config::default();
        let mut intended = before.clone();
        intended.market_favourites.push("currency:divine".into());
        assert!(!brings_hand_edits(&intended, &intended.clone()));
        let mut saved = intended.clone();
        saved.league = "Hardcore".into();
        assert!(brings_hand_edits(&intended, &saved));
    }

    #[test]
    fn a_save_tries_a_hotkey_not_in_place_again() {
        assert!(
            retries_hotkey(false, false, true),
            "none in place: tried again"
        );
        assert!(retries_hotkey(true, true, true), "edited by hand: that one");
        assert!(!retries_hotkey(false, true, true), "in place: left alone");
        assert!(
            !retries_hotkey(false, false, false),
            "no global hotkeys at all"
        );
    }

    #[test]
    fn the_game_gets_the_keyboard_back_only_from_the_app() {
        let (ours, game, other) = (win::Window(1), win::Window(2), win::Window(3));
        assert_eq!(
            hand_keyboard(true, ours, Some(game), Some(game)),
            Some(ours)
        );
        assert_eq!(
            hand_keyboard(false, ours, Some(game), Some(ours)),
            Some(game)
        );
        // Focus left the box for another program: it stays in front.
        assert_eq!(hand_keyboard(false, ours, Some(game), Some(other)), None);
        assert_eq!(hand_keyboard(false, ours, None, Some(ours)), None);
    }

    #[test]
    fn the_tooltips_room_goes_once_the_pointer_leaves_the_panel() {
        let panel = egui::Rect::from_min_size(egui::pos2(0.0, 100.0), egui::vec2(300.0, 200.0));
        assert!(keeps_room(None, panel, true), "a tooltip drawn keeps it");
        assert!(keeps_room(Some(egui::pos2(10.0, 150.0)), panel, false));
        // Over the empty room above the panel, no tooltip: it goes, and
        // with it the strip that caught the game's clicks.
        assert!(!keeps_room(Some(egui::pos2(10.0, 50.0)), panel, false));
        assert!(!keeps_room(None, panel, false));
    }

    #[test]
    fn tooltip_room_settles_while_the_pointer_stays() {
        let area = win::Area {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        // An 800-pixel panel at y 240 reaches the screen's bottom.
        let (panel, y) = (800, 240);
        assert_eq!(tooltip_room(None, panel, y, area, None), (0, 800));
        // A low row's tooltip needs 950: 800 fit below, 150 go above.
        let low = tooltip_room(Some(950), panel, y, area, None);
        assert_eq!(low, (150, 950));
        // Next frame egui still has the old pointer, now over a row higher
        // up, whose tooltip needs less (or none): the room stays as it was,
        // so the window doesn't swing back.
        assert_eq!(tooltip_room(Some(700), panel, y, area, Some(low)), low);
        assert_eq!(tooltip_room(None, panel, y, area, Some(low)), low);
        // It only grows, and never past the screen's top.
        assert_eq!(
            tooltip_room(Some(5000), panel, y, area, Some(low)),
            (240, 1040)
        );
        // A kept room stays on the screen if the panel moved down since.
        assert_eq!(
            tooltip_room(None, panel, 100, area, Some((240, 1040))),
            (100, 900)
        );
        // With the pointer gone, it is the panel again.
        assert_eq!(tooltip_room(None, panel, y, area, None), (0, 800));
        // Room below grows down first, without moving the window's top.
        assert_eq!(tooltip_room(Some(500), 300, 100, area, None), (0, 500));
    }

    #[test]
    fn live_alert_again_shows_a_running_alert_and_reopens_an_ended_one() {
        assert_eq!(pressed_again(true), Pressed::Show);
        assert_eq!(pressed_again(false), Pressed::Reopen);
    }

    #[test]
    fn only_a_different_session_stops_running_alerts() {
        let a = pricer_net::live::Session::new("aaa111").unwrap();
        let b = pricer_net::live::Session::new("bbb222").unwrap();
        assert!(!replaces(Some(&a), &a), "saved again: alerts go on");
        assert!(replaces(Some(&a), &b));
        assert!(replaces(None, &a));
    }

    #[test]
    fn an_answer_is_kept_under_its_own_item_if_it_can_be_checked_again() {
        let found = pricer_core::history::Found::Trade {
            fast: None,
            fair: None,
            at_least: false,
            lowest: None,
            total: 0,
        };
        let wand = item("ee2_rare_item.txt");
        let entry = history_entry(Some(&wand), found.clone(), 42).unwrap();
        assert_eq!(entry.text, wand.copied);
        assert_eq!(entry.at, 42);
        assert!(
            history_entry(None, found.clone(), 42).is_none(),
            "not among the latest"
        );
        let mut typed = wand.clone();
        typed.copied.clear();
        assert!(
            history_entry(Some(&typed), found, 42).is_none(),
            "nothing to check again"
        );
    }

    #[test]
    fn a_late_answer_finds_its_own_item_among_the_latest() {
        let wand = item("ee2_rare_item.txt");
        let ring = item("ee2_magic_item.txt");
        let mut c = CheckedItems::default();
        c.started(1, wand.clone());
        c.started(2, ring.clone());
        // Check 1's answer comes after check 2 opened its panel.
        assert_eq!(c.get(1), Some(&wand));
        assert_eq!(c.get(2), Some(&ring));
        assert_eq!(c.get(3), None, "never started");
        for id in 3..3 + CHECKED_KEPT as u64 {
            c.started(id, ring.clone());
        }
        assert_eq!(c.get(1), None, "the oldest go");
        assert_eq!(c.0.len(), CHECKED_KEPT);
        assert!(c.get(2 + CHECKED_KEPT as u64).is_some());
    }

    fn ninja_quote() -> Box<pricer_net::pricer::NinjaQuote> {
        let money = pricer_core::price::Money {
            amount: 3.0,
            currency: "exalted".to_owned(),
        };
        Box::new(pricer_net::pricer::NinjaQuote {
            league: "Standard".to_owned(),
            overview: "UniqueWeapons",
            price: pricer_core::price::NinjaPrice {
                name: "The Eternal Spark".to_owned(),
                value: 3.0,
                volume: None,
                listing_count: Some(2),
                variant: None,
                trend: None,
            },
            each: money,
            stack_size: 1,
            stack: None,
            volume: None,
            age: Duration::from_secs(60),
        })
    }

    /// A Search that fails or is refused keeps the filters as edited (and
    /// Search) and says why, with its countdown; it doesn't put a one-line
    /// error in their place. Sixth audit, finding 1.
    #[test]
    fn a_failed_search_keeps_the_filters_and_says_why() {
        let wand = item("ee2_rare_item.txt");
        let options = pricer_core::query::QueryOptions::from_config(&Config::default(), None);
        let mut plan = pricer_core::query::build(&wand, &options);
        assert!(!plan.stats.is_empty());
        // The user's edit before pressing Search.
        plan.stats[0].enabled = !plan.stats[0].enabled;
        let edited = plan.clone();
        let mut content = Content::Planned {
            plan: Box::new(plan),
            searching: true,
            failed: None,
        };
        let refused = NetError::RateLimited {
            retry_in: Duration::from_secs(30),
        };
        searched(&mut content, Err(refused));
        let Content::Planned {
            plan,
            searching,
            failed,
        } = &content
        else {
            panic!("the filters were replaced by an error");
        };
        assert_eq!(**plan, edited, "the edit stays");
        assert!(!searching, "Search can be pressed again");
        let failed = failed.as_ref().expect("the refusal is said");
        assert!(failed.text().starts_with("Rate limited, try again in"));
        assert!(failed.counting() && !failed.blocked);

        // A penalty after that: the site's own block, counted down too.
        let blocked = NetError::Penalized {
            service: "trade site",
            retry_in: Duration::from_secs(60),
        };
        searched(&mut content, Err(blocked));
        let Content::Planned { failed, .. } = &content else {
            panic!("replaced");
        };
        assert!(failed.as_ref().is_some_and(|f| f.blocked));

        // "Search exact rolls" on a unique: poe.ninja's price stays.
        let mut content = Content::Ninja {
            quote: ninja_quote(),
            bulk: Bulk::NotAsked,
            min_stock: 0,
            searching: true,
            failed: None,
        };
        let challenged = NetError::Challenged {
            service: "trade site",
        };
        searched(&mut content, Err(challenged));
        let Content::Ninja {
            searching, failed, ..
        } = &content
        else {
            panic!("poe.ninja's price was replaced by an error");
        };
        assert!(!searching);
        assert!(
            failed
                .as_ref()
                .is_some_and(|f| f.text().contains("challenge page") && !f.counting())
        );

        // With nothing to keep, the error is the panel.
        let mut content = Content::Pricing;
        searched(&mut content, Err(NetError::NoContact));
        assert!(matches!(content, Content::Error(_)));
    }
}

/// Points (`[w, h]`) as whole pixels at the UI's scale.
fn points_to_pixels(ctx: &egui::Context, size: [f32; 2]) -> (i32, i32) {
    in_pixels(size, ctx.pixels_per_point())
}

/// `size` points in pixels, at `ppp` pixels a point.
fn in_pixels([w, h]: [f32; 2], ppp: f32) -> (i32, i32) {
    ((w * ppp).round() as i32, (h * ppp).round() as i32)
}

/// A size in pixels on a monitor of `was` pixels a point, on one of `now`:
/// as many points (as Windows does for a window dragged between them).
fn rescaled((w, h): (i32, i32), was: f32, now: f32) -> (i32, i32) {
    if was <= 0.0 || now <= 0.0 {
        return (w, h);
    }
    in_pixels([w as f32 / was, h as f32 / was], now)
}

/// A window of its own that opens where it was last left, at the size it
/// was last given, and (for one the app moves itself, which never takes
/// the keyboard) follows a drag on its bar or edges.
#[derive(Default)]
struct Placed {
    window: Option<Window>,
    grab: Option<win::Grab>,
    /// Folded up to its title bar: its size whole, to open out to, and
    /// the pixels a point it had then.
    whole: Option<((i32, i32), f32)>,
    /// Whether it is folded, as its title bar has it.
    fold: title_bar::Fold,
    /// Just put at its saved place: that place and size, held until then.
    settling: Option<([i32; 4], Instant)>,
}

/// How long a window just opened is held to its saved size. Opened on a
/// monitor of another scale than the main one, it is resized a moment
/// later, by winit, to as many points as it had where it was made: on
/// Ches's PC (150% and 125%) one saved at 1000x900 on the side monitor
/// came up at 833x750, which was then saved, so that it shrank at each
/// opening.
const SETTLE: Duration = Duration::from_millis(500);

impl Placed {
    /// Folds the window (titled `title`) to its bar, or opens it out to
    /// what it was, where its bar's arrow changed that. Called each frame
    /// after the window is drawn, and before [`Placed::keep`], which goes
    /// on saving the size it has whole. (A window whose place isn't kept
    /// calls this alone, so it is found by its title here too.)
    fn follow_fold(&mut self, title: &str) {
        let (size, ppp) = (self.fold.size(), self.fold.ppp());
        if size.is_some() == self.whole.is_some() {
            return;
        }
        let Some(window) = self.window.or_else(|| win::find(title)) else {
            return;
        };
        let (Some(at), Some(now)) = (win::window_at(window), win::window_size(window)) else {
            return;
        };
        let to = match (size, self.whole) {
            (Some(bar), None) => {
                self.whole = Some((now, ppp));
                in_pixels(bar, ppp)
            }
            (None, Some((whole, was))) => {
                self.whole = None;
                rescaled(whole, was, ppp)
            }
            _ => return,
        };
        self.settling = None;
        // A bar left at the screen's bottom opens out up the screen, and
        // one taken to a smaller monitor no bigger than that: it would
        // spill onto the next one, the game's perhaps.
        let (to, (x, y)) = match win::work_area_of(window) {
            Some(area) => {
                let to = (
                    to.0.min(area.right - area.left),
                    to.1.min(area.bottom - area.top),
                );
                (to, win::keep_inside(at, to, area))
            }
            None => (to, at),
        };
        win::place(window, x, y, to.0, to.1);
    }

    /// Each frame, after the window is drawn: placed where it was left
    /// (kept on the screen nearest it) when it is first found, a drag the
    /// bar or an edge began (`hold`) followed, and where it is and how big,
    /// to save, once the mouse button is let go (so a drag is saved once,
    /// and not while it is minimized or maximized). `saved` is x, y,
    /// width, height in pixels; a width or height of 0 keeps the window's
    /// own size. `min` is the least size a resize leaves, in pixels.
    fn keep(
        &mut self,
        open: bool,
        title: &str,
        saved: [i32; 4],
        hold: Option<title_bar::Hold>,
        min: (i32, i32),
    ) -> Option<[i32; 4]> {
        if !open {
            *self = Self::default();
            return None;
        }
        let Some(window) = self.window else {
            let window = win::find(title)?;
            self.window = Some(window);
            let [x, y, w, h] = saved;
            let mut size = if w > 0 && h > 0 {
                (w, h)
            } else {
                win::window_size(window).unwrap_or((540, 620))
            };
            // A size saved before the window's least size grew.
            size = (size.0.max(min.0), size.1.max(min.1));
            let area = win::work_area_at(x, y).or_else(|| win::work_area_of(window));
            let at = match area {
                Some(area) => {
                    size.0 = size.0.min(area.right - area.left);
                    size.1 = size.1.min(area.bottom - area.top);
                    win::keep_inside((x, y), size, area)
                }
                None => (x, y),
            };
            win::place(window, at.0, at.1, size.0, size.1);
            self.settling = Some(([at.0, at.1, size.0, size.1], Instant::now() + SETTLE));
            return None;
        };
        if let Some(([x, y, w, h], until)) = self.settling {
            // A drag begun ends it: the window is the user's to size.
            if hold.is_none() && Instant::now() < until && win::is_restored(window) {
                if win::window_size(window) != Some((w, h)) {
                    win::place(window, x, y, w, h);
                }
                return None;
            }
            self.settling = None;
        }
        match hold {
            Some(title_bar::Hold::Move) => self.grab = win::Grab::start(window, title),
            Some(title_bar::Hold::Resize(edges)) => {
                self.grab = win::Grab::start_resize(window, edges, min, title);
            }
            None => {}
        }
        if let Some(grab) = &self.grab
            && let win::Grabbed::Dropped(_) = grab.follow()
        {
            self.grab = None;
        }
        let size = match self.whole {
            Some((whole, _)) => Some(whole),
            None => win::window_size(window),
        };
        if let (Some((x, y)), Some((w, h))) = (win::window_at(window), size)
            && [x, y, w, h] != saved
            && win::is_restored(window)
            && !win::primary_button_down()
        {
            return Some([x, y, w, h]);
        }
        None
    }

    /// A drag is being followed, or the window just opened settles: the
    /// app should draw again soon.
    fn busy(&self) -> bool {
        self.grab.is_some() || self.settling.is_some()
    }
}
