//! The Loot filter window: NeverSink's filter with price rules on top
//! (`pricer_core::loot_filter`, ported from MrW Overlay), set up here and
//! kept up to date while the overlay runs (`crate::loot_filter` does each
//! update).
//!
//! Every change is saved at once (`loot_filter.json` beside the config)
//! and, while the filter is on, written to the game's folder a moment
//! later, so the player never has to press anything for a change to reach
//! the file. The game reads the file again only when told to: with
//! "Reload in game" on (Ches's choice, 2026-12-19, as MrW Overlay does), a
//! thread here follows the game's log and types `/reloaditemfilter` into
//! the chat once the next loading screen ends
//! (`pricer_core::loot_filter::reload` decides when, `capture::
//! send_chat_line` types it). That is the one input besides the price
//! check's copy the app sends the game (CLAUDE.md, rule 1).
//!
//! Drawn with the game's look like the other windows: its own title bar
//! with the game's close button, the game's header bars over each section,
//! its separators and font; and each look the filter gives a drop is shown
//! as the game would draw that drop's label.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::Config;
use pricer_core::loot_filter::class_gear;
use pricer_core::loot_filter::prices::{CurrencyPrice, currency_kinds};
use pricer_core::loot_filter::reload::{self, Reload, Step};
use pricer_core::loot_filter::settings::{
    Cheap, Choice, Group, GroupMode, MAX_GROUPS, MAX_RARE_TIER, MAX_SUPPORT_GEM_LEVEL,
    MAX_UNCUT_GEM_LEVEL, MAX_UPDATE_HOURS, MAX_WAYSTONE_TIER, MIN_UPDATE_HOURS, STRICTNESS, Slider,
    Unit,
};
use pricer_core::loot_filter::styles::{self, Style};
use pricer_core::loot_filter::{Settings, utc_text};

use super::look;
use super::panel::{BAD, MUTED, PRICE};
use crate::clip_watch::ClipWatch;
use crate::loot_filter::{self as lf, Written};

pub const WINDOW_TITLE: &str = "Loot filter";

/// How long after the last change the filter is written: long enough that
/// dragging a value or typing a name writes once, short enough to feel
/// immediate.
const WRITE_AFTER_CHANGE: Duration = Duration::from_secs(2);
/// After a failed update, how long before the next try: a filter that
/// couldn't be written is worth another go in minutes, not hours (MrW backs
/// off the same way), and poe.ninja's answers are kept an hour anyway.
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(10 * 60);

/// How often the game's log is looked at for a loading screen.
const LOG_POLL: Duration = Duration::from_secs(1);
/// How often the character's build is looked at for its class and weapons
/// (while "gear your character can't use" follows it): a change of
/// character or weapon is rare, and reading the build is cheap but not free.
const FOLLOW_EVERY: Duration = Duration::from_secs(5);

/// How long after a loading screen the reload is typed: until the game
/// takes keys again (MrW's wait).
const RELOAD_SETTLE: Duration = Duration::from_secs(1);

/// What the log follower needs from the config, kept current by `tick`
/// (the Settings can change the game folder and the window's title).
#[derive(Default, Clone)]
struct Follow {
    game_dir: String,
    window_title: String,
}

/// The reload, shared between the window, the update and the log follower.
#[derive(Default)]
struct ReloadState {
    reload: Reload,
    follow: Follow,
    /// The last reload's outcome, for the window.
    last: Option<(SystemTime, Result<(), String>)>,
}

/// Our own slow scan of exceptional bases (`crate::exceptional_scan`),
/// shared with its thread.
#[derive(Default)]
struct Scan {
    running: bool,
    progress: Option<crate::exceptional_scan::Progress>,
    /// A finished sweep wants the filter written again with its prices.
    rewrite: bool,
}

/// What the background update knows, shared with the window.
#[derive(Default)]
struct Run {
    running: bool,
    /// The last update's outcome.
    last: Option<Result<Written, String>>,
    /// When the last update started.
    started: Option<Instant>,
}

pub struct LootFilter {
    pub open: bool,
    pub settings: Settings,
    /// As last saved: a change is noticed by comparing.
    saved: Settings,
    settings_file: PathBuf,
    /// Whether the settings may be saved (not on a harness or preview run
    /// on the player's own config).
    may_save: bool,
    /// Whether the filter may be written. A harness or preview run writes
    /// only to the folder `lf::DIR_VAR` names, never the player's game
    /// folder.
    may_write: bool,
    run: Arc<Mutex<Run>>,
    /// A change waits to be written until then.
    write_at: Option<Instant>,
    /// The text boxes adding an entry: the always-show list, the chance
    /// bases, then each group's (by index).
    adding: Vec<String>,
    /// The in-game reload (see the module's comment).
    reload: Arc<Mutex<ReloadState>>,
    /// Told when the reload writes the clipboard, so the item it puts back
    /// isn't priced as a new copy.
    clip: Arc<ClipWatch>,
    /// Whether the game may be sent the reload: never on a harness or
    /// preview run, which must send the game nothing.
    may_reload: bool,
    /// The log follower runs (started once, when first needed).
    following: bool,
    /// Our own exceptional-base scan, and how to stop it.
    scan: Arc<Mutex<Scan>>,
    scan_stop: Arc<std::sync::atomic::AtomicBool>,
    /// Whether our scan may run: never on a harness or preview run (it
    /// would spend real trade quota for hours).
    may_scan: bool,
    /// When the character's build was last looked at (see
    /// [`FOLLOW_EVERY`]).
    followed_at: Option<Instant>,
}

impl LootFilter {
    /// `config_file`: the config's path (the settings sit beside it).
    /// `scripted`: a harness or preview run.
    pub fn new(
        config_file: &std::path::Path,
        may_save: bool,
        scripted: bool,
        clip: Arc<ClipWatch>,
    ) -> Self {
        let settings_file = lf::settings_path(config_file);
        let settings = lf::load_settings(&settings_file);
        let may_write = !scripted || std::env::var_os(lf::DIR_VAR).is_some_and(|v| !v.is_empty());
        Self {
            open: false,
            saved: settings.clone(),
            settings,
            settings_file,
            may_save,
            may_write,
            run: Arc::default(),
            write_at: None,
            adding: Vec::new(),
            reload: Arc::default(),
            clip,
            may_reload: !scripted,
            following: false,
            scan: Arc::default(),
            scan_stop: Arc::default(),
            may_scan: !scripted,
            followed_at: None,
        }
    }

    /// Whether the character's build is due a look: only while "gear your
    /// character can't use" is on and follows the character, every
    /// [`FOLLOW_EVERY`].
    pub fn wants_build(&mut self) -> bool {
        let s = &self.settings;
        if !(s.hide_off_class && s.follow_character) {
            return false;
        }
        let now = Instant::now();
        if self.followed_at.is_some_and(|at| now < at + FOLLOW_EVERY) {
            return false;
        }
        self.followed_at = Some(now);
        true
    }

    /// Takes the class and weapons from the character's build. A change is
    /// saved and the filter written again by `tick`, like a change made in
    /// the window. No build (none saved yet) keeps what was last read.
    /// `name` is the build's name (its file's), which tells characters
    /// apart: each keeps its own extra weapons.
    pub fn follow_build(&mut self, build: Option<&pricer_core::pob::Build>, name: Option<&str>) {
        let Some(build) = build else {
            return;
        };
        if let Some(name) = name
            && name != self.settings.character
        {
            self.settings.switch_character(name);
        }
        if let Some(class) = build.class.as_deref().filter(|c| !c.trim().is_empty())
            && self.settings.class != class
        {
            self.settings.class = class.to_owned();
        }
        let weapons = class_gear::build_weapons(build);
        if self.settings.build_weapons != weapons {
            self.settings.build_weapons = weapons;
        }
    }

    /// Nothing to wait for: no update running.
    pub fn settled(&self) -> bool {
        !self.run.lock().unwrap().running
    }

    /// Called every frame, open or not: keeps the settings saved and the
    /// filter written on its schedule.
    pub fn tick(&mut self, ctx: &egui::Context, config: &Config, cache_dir: &std::path::Path) {
        if self.settings != self.saved {
            // The names stay as typed in their boxes; the tidy copy is saved.
            let clean = self.settings.normalize_while_typing();
            if self.may_save
                && let Err(e) = lf::save_settings(&self.settings_file, &clean)
            {
                tracing::warn!(error = %e, "the loot filter's settings weren't saved");
            }
            self.saved = self.settings.clone();
            if self.settings.enabled {
                self.write_at = Some(Instant::now() + WRITE_AFTER_CHANGE);
            }
        }
        {
            let mut r = self.reload.lock().unwrap();
            if !self.settings.reload_in_game || !self.settings.enabled {
                r.reload.cancel();
            }
            r.follow = Follow {
                game_dir: config.game_dir.clone(),
                window_title: config.window_title.clone(),
            };
        }
        if self.settings.enabled
            && self.settings.reload_in_game
            && self.may_reload
            && !std::mem::replace(&mut self.following, true)
        {
            let reload = Arc::clone(&self.reload);
            let clip = Arc::clone(&self.clip);
            let ctx = ctx.clone();
            if let Err(e) = std::thread::Builder::new()
                .name("loot filter reload".into())
                .spawn(move || follow_log(&reload, &clip, &ctx))
            {
                tracing::warn!(error = %e, "the loot filter's reload didn't start");
            }
        }
        if !self.settings.enabled || !self.may_write {
            self.write_at = None;
            self.scan_stop
                .store(true, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        self.tick_scan(ctx, config, cache_dir);
        let now = Instant::now();
        let due = {
            let run = self.run.lock().unwrap();
            if run.running {
                None
            } else {
                let next = match (&run.last, run.started) {
                    (_, None) => now,
                    (Some(Ok(_)), Some(at)) => {
                        at + Duration::from_secs(u64::from(self.settings.update_hours) * 3600)
                    }
                    (_, Some(at)) => at + RETRY_AFTER_FAILURE,
                };
                Some(self.write_at.map_or(next, |w| w.min(next)))
            }
        };
        match due {
            Some(at) if at <= now => {
                self.write_at = None;
                self.start(ctx, config, cache_dir);
            }
            // Wake up for it (the overlay doesn't redraw by itself while
            // idle); at most a minute away, to stay cheap.
            Some(at) => ctx.request_repaint_after((at - now).min(Duration::from_secs(60))),
            None => {}
        }
    }

    /// Starts our own exceptional-base sweep after an update said it is due
    /// (MrW's published prices aren't current), and writes the filter
    /// again once a sweep finishes.
    fn tick_scan(&mut self, ctx: &egui::Context, config: &Config, cache_dir: &std::path::Path) {
        if std::mem::take(&mut self.scan.lock().unwrap().rewrite) {
            self.write_now();
        }
        let due = matches!(
            &self.run.lock().unwrap().last,
            Some(Ok(w)) if w.scan_due
        );
        if !due || !self.may_scan {
            return;
        }
        {
            let mut scan = self.scan.lock().unwrap();
            // One sweep per update that asked: a finished or stopped one
            // waits for the next update to say it's due again.
            if scan.running || scan.progress.is_some() {
                return;
            }
            scan.running = true;
        }
        let Some(neversink) = lf::kept_neversink(cache_dir, &self.settings) else {
            self.scan.lock().unwrap().running = false;
            return;
        };
        self.scan_stop
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let (scan, stop, ctx) = (
            Arc::clone(&self.scan),
            Arc::clone(&self.scan_stop),
            ctx.clone(),
        );
        let (config, cache_dir) = (config.clone(), cache_dir.to_path_buf());
        let spawned = std::thread::Builder::new()
            .name("exceptional scan".into())
            .spawn(move || {
                let report = |p: &crate::exceptional_scan::Progress| {
                    scan.lock().unwrap().progress = Some(p.clone());
                    ctx.request_repaint();
                };
                let outcome =
                    crate::exceptional_scan::sweep(&config, &cache_dir, &neversink, &stop, report);
                let mut s = scan.lock().unwrap();
                s.running = false;
                match outcome {
                    Ok(p) => {
                        s.rewrite = p.finished;
                        s.progress = Some(p);
                    }
                    Err(e) => {
                        tracing::warn!(error = format!("{e:#}"), "the exceptional scan stopped");
                        let mut p = s.progress.clone().unwrap_or_default();
                        p.error = Some(format!("{e:#}"));
                        s.progress = Some(p);
                    }
                }
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "the exceptional scan didn't start");
            self.scan.lock().unwrap().running = false;
        }
    }

    /// Starts an update on a thread of its own.
    fn start(&mut self, ctx: &egui::Context, config: &Config, cache_dir: &std::path::Path) {
        {
            let mut run = self.run.lock().unwrap();
            if run.running {
                return;
            }
            run.running = true;
            run.started = Some(Instant::now());
        }
        // A new update may ask for a sweep again (a stopped one resumes).
        {
            let mut scan = self.scan.lock().unwrap();
            if !scan.running {
                scan.progress = None;
            }
        }
        let run = Arc::clone(&self.run);
        let reload = Arc::clone(&self.reload);
        let (config, cache_dir, settings, ctx) = (
            config.clone(),
            cache_dir.to_path_buf(),
            // Tidy, though a name may be half typed.
            self.settings.clone().normalize_while_typing(),
            ctx.clone(),
        );
        let spawned = std::thread::Builder::new()
            .name("loot filter".into())
            .spawn(move || {
                let outcome =
                    lf::update(&config, &cache_dir, &settings, None).map_err(|e| format!("{e:#}"));
                match &outcome {
                    Ok(w) => tracing::info!(path = %w.path.display(), "{}", w.summary()),
                    Err(e) => tracing::warn!(error = %e, "the loot filter wasn't written"),
                }
                if outcome.is_ok() && settings.reload_in_game {
                    reload.lock().unwrap().reload.written();
                }
                let mut r = run.lock().unwrap();
                r.running = false;
                r.last = Some(outcome);
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            let mut r = self.run.lock().unwrap();
            r.running = false;
            r.last = Some(Err(format!("couldn't start the update: {e}")));
        }
    }

    /// "Write now": an update at once, whatever the schedule.
    fn write_now(&mut self) {
        self.write_at = Some(Instant::now());
        // The schedule's own next run comes from this one.
        let mut run = self.run.lock().unwrap();
        if !run.running {
            run.started = None;
        }
    }

    pub fn state(&self) -> serde_json::Value {
        let run = self.run.lock().unwrap();
        let last = match &run.last {
            None => serde_json::Value::Null,
            Some(Ok(w)) => serde_json::json!({
                "ok": true,
                "path": w.path.display().to_string(),
                "summary": w.summary(),
                "notes": w.notes(),
                "valuable_currency": w.stats.valuable_currency,
                "cheap_currency": w.stats.cheap_currency,
                "hidden_currency": w.stats.hidden_currency,
                "shown_currency": w.stats.shown_currency,
                "listed_currency": w.currency.len(),
            }),
            Some(Err(e)) => serde_json::json!({ "ok": false, "error": e }),
        };
        let reload = self.reload.lock().unwrap();
        let scan = self.scan.lock().unwrap();
        let (source, exceptional_prices) = match &run.last {
            Some(Ok(w)) => (
                serde_json::to_value(w.exceptional_source).unwrap_or_default(),
                w.exceptional_prices,
            ),
            _ => (serde_json::Value::Null, 0),
        };
        serde_json::json!({
            "exceptional": {
                "source": source,
                "prices": exceptional_prices,
                "may_scan": self.may_scan,
                "scan_running": scan.running,
                "scan": serde_json::to_value(&scan.progress).unwrap_or_default(),
            },
            "open": self.open,
            "settings": serde_json::to_value(&self.settings).unwrap_or_default(),
            "running": run.running,
            "may_write": self.may_write,
            "last": last,
            "may_reload": self.may_reload,
            "reload_pending": reload.reload.pending(),
        })
    }
}

/// The log follower: reads the lines the game adds to `Client.txt` every
/// [`LOG_POLL`] and types the reload after a loading screen when one is
/// due. Only the new lines are read (from the end of the file as it was
/// at start), and nothing of them is kept.
fn follow_log(state: &Mutex<ReloadState>, clip: &ClipWatch, ctx: &egui::Context) {
    let mut path: Option<PathBuf> = None;
    let mut offset = 0u64;
    loop {
        std::thread::sleep(LOG_POLL);
        let follow = state.lock().unwrap().follow.clone();
        let Some(log) = crate::campaign::find_log(&follow.game_dir) else {
            continue;
        };
        let Ok(len) = std::fs::metadata(&log).map(|m| m.len()) else {
            continue;
        };
        // A new log (another install) starts at its end; a shorter one
        // was started over (the game cleared it) and is read from the top.
        if path.as_ref() != Some(&log) {
            path = Some(log.clone());
            offset = len;
            continue;
        }
        if len < offset {
            offset = 0;
        }
        if len == offset {
            continue;
        }
        let Some((lines, read)) = read_lines(&log, offset, len) else {
            continue;
        };
        offset += read;
        for line in lines.lines() {
            if state.lock().unwrap().reload.line(line) != Step::Send {
                continue;
            }
            std::thread::sleep(RELOAD_SETTLE);
            // Switched off while waiting: nothing is typed into the game
            // with the setting off (CLAUDE.md, rule 1).
            if !state.lock().unwrap().reload.pending() {
                break;
            }
            let sent = super::capture::send_chat_line(&follow.window_title, reload::COMMAND, clip)
                .map_err(|e| e.to_string());
            match &sent {
                Ok(()) => tracing::info!("the game was told to reload the loot filter"),
                // Kept pending: the next loading screen tries again.
                Err(e) => tracing::info!(error = %e, "the loot filter's reload wasn't sent"),
            }
            let mut s = state.lock().unwrap();
            if sent.is_ok() {
                s.reload.sent();
            }
            s.last = Some((SystemTime::now(), sent));
            ctx.request_repaint();
            // One try per batch of lines: the rest were written before it.
            break;
        }
    }
}

/// The whole lines between `from` and `to` (a line still being written is
/// left for the next look), and how many bytes they take.
fn read_lines(log: &std::path::Path, from: u64, to: u64) -> Option<(String, u64)> {
    use std::io::{Read, Seek, SeekFrom};
    // At most a megabyte a look: a log that grew more than that in a
    // second is skipped ahead (no loading screen is that busy).
    let start = from.max(to.saturating_sub(1 << 20));
    let mut file = std::fs::File::open(log).ok()?;
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::with_capacity((to - start) as usize);
    file.take(to - start).read_to_end(&mut bytes).ok()?;
    let whole = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    bytes.truncate(whole);
    Some((
        String::from_utf8_lossy(&bytes).into_owned(),
        whole as u64 + (start - from),
    ))
}

/// The window, while open.
pub fn window(ctx: &egui::Context, lf: &mut LootFilter, fold: &mut super::title_bar::Fold) {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        .with_inner_size([560.0, 760.0])
        .with_min_inner_size(fold.least([420.0, 320.0]));
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("loot filter"),
        builder,
        |ui, _class| {
            let bar = super::title_bar::show(ui, WINDOW_TITLE, fold);
            if bar.closed {
                lf.open = false;
                return;
            }
            if bar.folded {
                return;
            }
            egui::CentralPanel::default().show(ui, |ui| {
                look::across(ui, |ui| contents(ui, lf, f32::INFINITY))
            });
            super::title_bar::resize_edges(ui);
        },
    );
}

/// The window's contents (in its window, or in the panel for a harness
/// run), at most `height` tall.
pub fn contents(ui: &mut Ui, lf: &mut LootFilter, height: f32) {
    egui::ScrollArea::vertical()
        .id_salt("loot filter")
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            status(ui, lf);
            look::heading(ui, "Prices");
            prices(ui, &mut lf.settings);
            look::heading(ui, "Currency");
            currency(ui, lf);
            look::heading(ui, "Drops");
            drops(ui, &mut lf.settings);
            look::heading(ui, "Your character's gear");
            class_gear_ui(ui, &mut lf.settings);
            look::heading(ui, "Your groups");
            groups(ui, lf);
            look::heading(ui, "Lists");
            lists(ui, lf);
            look::separator(ui);
            ui.label(
                RichText::new(
                    "Built on NeverSink's filter (MIT, github.com/NeverSinkDev). The price \
                     rules are ported from MrW Overlay (MIT, github.com/kadircelebi/mrw-overlay-poe2). \
                     Prices from poe.ninja; valuable bases' from the scan MrW's servers publish.",
                )
                .small()
                .color(MUTED),
            );
        });
}

fn status(ui: &mut Ui, lf: &mut LootFilter) {
    look::heading(ui, "Filter");
    ui.checkbox(
        &mut lf.settings.enabled,
        "Write the filter, and keep its prices up to date while the app runs",
    );
    ui.horizontal(|ui| {
        ui.label("File");
        ui.add(egui::TextEdit::singleline(&mut lf.settings.filter_name).desired_width(160.0))
            .on_hover_text(
                "Its name in the game's filter list (Documents\\My Games\\Path of Exile 2)",
            );
        ui.label(RichText::new(".filter").color(MUTED));
    });
    ui.horizontal(|ui| {
        ui.label("NeverSink's level");
        egui::ComboBox::from_id_salt("strictness")
            .selected_text(STRICTNESS[usize::from(lf.settings.strictness)])
            .show_ui(ui, |ui| {
                for (i, name) in STRICTNESS.iter().enumerate() {
                    ui.selectable_value(&mut lf.settings.strictness, i as u8, *name);
                }
            })
            .response
            .on_hover_text("How much NeverSink's own rules hide: softer shows more of everything");
    });
    ui.horizontal(|ui| {
        ui.label("Update every");
        ui.add(
            egui::Slider::new(
                &mut lf.settings.update_hours,
                MIN_UPDATE_HOURS..=MAX_UPDATE_HOURS,
            )
            .suffix(" h"),
        );
    });

    let run = lf.run.lock().unwrap();
    let running = run.running;
    let last = run.last.clone();
    drop(run);
    ui.horizontal(|ui| {
        let can = lf.settings.enabled && lf.may_write && !running;
        if ui
            .add_enabled(can, egui::Button::new("Write now"))
            .on_hover_text("Fetch the prices and write the filter now")
            .on_disabled_hover_text(if !lf.may_write {
                "This run doesn't write the game's filter"
            } else if running {
                "Writing..."
            } else {
                "Tick \"Write the filter\" first"
            })
            .clicked()
        {
            lf.write_now();
        }
        if running {
            ui.spinner();
            ui.label("Writing...");
        }
    });
    match &last {
        Some(Ok(w)) => {
            let ago = SystemTime::now()
                .duration_since(w.at)
                .map(pricer_core::price::age_text)
                .unwrap_or_default();
            ui.label(RichText::new(format!("Written {} ({ago} ago)", utc_text(w.at))).color(PRICE));
            ui.label(
                RichText::new(w.path.display().to_string())
                    .small()
                    .color(MUTED),
            );
            ui.label(RichText::new(w.summary()).small());
            exceptional_line(ui, w, &lf.scan.lock().unwrap());
            for note in w.notes() {
                ui.label(RichText::new(note).small().color(BAD));
            }
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Not written: {e}"));
        }
        None if !lf.may_write => {
            ui.label(RichText::new("This run doesn't write the game's filter.").color(MUTED));
        }
        None => {}
    }
    ui.checkbox(
        &mut lf.settings.reload_in_game,
        "Reload it in the game after the next loading screen",
    )
    .on_hover_text(
        "After an update, types /reloaditemfilter into the game's chat once a loading \
         screen ends, while the game is in front, so the new prices are used at once",
    );
    let r = lf.reload.lock().unwrap();
    if lf.settings.reload_in_game && r.reload.pending() {
        ui.label(RichText::new("Reloads in the game after the next loading screen.").small());
    }
    if let Some((at, outcome)) = &r.last {
        let ago = SystemTime::now()
            .duration_since(*at)
            .map(pricer_core::price::age_text)
            .unwrap_or_default();
        match outcome {
            Ok(()) => ui.label(RichText::new(format!("Reloaded in the game {ago} ago")).small()),
            Err(e) => ui.label(
                RichText::new(format!(
                    "Not reloaded ({e}): tried again at the next loading screen"
                ))
                .small()
                .color(BAD),
            ),
        };
    }
    drop(r);
    ui.label(
        RichText::new(format!(
            "In the game: Options > Game > Item Filter, pick \"{}\" once.{}",
            lf.settings.filter_name,
            if lf.settings.reload_in_game {
                ""
            } else {
                " After an update, pick it again for the game to read the new prices."
            }
        ))
        .small()
        .color(MUTED),
    );
}

/// Where the exceptional bases' prices come from, and our own scan's
/// progress while it runs.
fn exceptional_line(ui: &mut Ui, w: &Written, scan: &Scan) {
    use crate::exceptional_scan::Source;
    let text = match w.exceptional_source {
        Source::Shared => format!(
            "Valuable bases (extra sockets, 21%+ quality): {} prices from MrW's published scan, \
             no trade searches of ours.",
            w.exceptional_prices
        ),
        Source::Own => format!(
            "Valuable bases: {} prices from our own weekly scan, with MrW's last ones for \
             what it hasn't priced (MrW's published scan isn't current).",
            w.exceptional_prices
        ),
        Source::None => {
            "Valuable bases: no prices yet, so they are shown, never hidden.".to_owned()
        }
    };
    ui.label(RichText::new(text).small());
    if let Some(p) = &scan.progress {
        let line = if scan.running {
            format!(
                "Scanning bases on trade: {} of {} (one search a minute, in the background)",
                p.done, p.total
            )
        } else if p.finished {
            format!(
                "Our scan priced {} bases; the filter is written again with them.",
                p.done
            )
        } else {
            format!(
                "Our scan stopped at {} of {}: it carries on at the next update.",
                p.done, p.total
            )
        };
        ui.label(RichText::new(line).small().color(MUTED));
        if let Some(e) = &p.error {
            ui.label(
                RichText::new(format!("Last scan error: {e}"))
                    .small()
                    .color(BAD),
            );
        }
    }
}

fn unit_combo(ui: &mut Ui, id: &str, unit: &mut Unit) {
    egui::ComboBox::from_id_salt(id)
        .width(60.0)
        .selected_text(unit.short())
        .show_ui(ui, |ui| {
            for u in Unit::ALL {
                ui.selectable_value(unit, u, u.short());
            }
        });
}

fn prices(ui: &mut Ui, s: &mut Settings) {
    ui.horizontal(|ui| {
        ui.label("Worth at least");
        ui.add_enabled(
            !s.threshold_off,
            egui::DragValue::new(&mut s.min_value)
                .range(0.0..=100_000.0)
                .speed(0.5),
        );
        ui.add_enabled_ui(!s.threshold_off, |ui| {
            unit_combo(ui, "min unit", &mut s.unit)
        });
        ui.checkbox(&mut s.threshold_off, "Off");
    })
    .response
    .on_hover_text(
        "Drops worth this or more by poe.ninja (currency, stackables, unidentified uniques by \
         their dearest unique) get a strong highlight",
    );
    ui.horizontal(|ui| {
        ui.label("Cheaper drops");
        for c in Cheap::ALL {
            ui.radio_value(&mut s.cheap, c, c.label());
        }
    });
    ui.horizontal_wrapped(|ui| {
        sample(ui, "Divine Orb", &styles::DIVINE);
        sample(
            ui,
            "Perfect Exalted Orb",
            &styles::currency_looks("currency").0,
        );
        sample(
            ui,
            "Orb of Annulment",
            &styles::currency_looks("currency").1,
        );
        sample(ui, "Heavy Belt", &styles::UNIQUE);
        if s.cheap == Cheap::Dim {
            sample(ui, "Regal Orb", &styles::DIM);
        }
    });
}

/// A price in exalted, short.
fn ex_text(v: f64) -> String {
    if v >= 100.0 {
        format!("{v:.0} ex")
    } else if v >= 1.0 {
        format!("{v:.1} ex")
    } else {
        format!("{v:.2} ex")
    }
}

/// The Currency section: each kind (currency orbs, essences, omens...)
/// shown, hidden or left to its price, and opened, each of its currencies
/// on its own (Ches asked for both on 2026-12-20). The single currencies
/// come from the last write's prices, so they show once the filter has
/// been written; the kinds are always there.
fn currency(ui: &mut Ui, lf: &mut LootFilter) {
    ui.label(
        RichText::new(
            "Show or hide every currency of a kind, or open a kind to choose single ones. \
             \"By price\" leaves it to the threshold above; a single currency's choice beats \
             its kind's (\"Default\" follows its kind).",
        )
        .small()
        .color(MUTED),
    );
    let listed: Vec<CurrencyPrice> = match &lf.run.lock().unwrap().last {
        Some(Ok(w)) => w.currency.clone(),
        _ => Vec::new(),
    };
    let s = &mut lf.settings;
    for kind in currency_kinds() {
        let theme = styles::category_theme(kind);
        let mut items: Vec<&CurrencyPrice> = listed.iter().filter(|c| c.category == kind).collect();
        items.sort_by(|a, b| b.value_ex.total_cmp(&a.value_ex));
        let id = ui.make_persistent_id(("currency kind", kind));
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
            .show_header(ui, |ui| {
                let current = s.currency_kinds.get(kind).copied().unwrap_or_default();
                for c in Choice::ALL {
                    if ui.selectable_label(current == c, c.kind_label()).clicked() {
                        // "By price" is the default: kept out of the file.
                        if c == Choice::Price {
                            s.currency_kinds.remove(kind);
                        } else {
                            s.currency_kinds.insert(kind.to_owned(), c);
                        }
                    }
                }
                let name = RichText::new(theme.name).color(color(theme.text).unwrap_or(PRICE));
                ui.label(name);
                if !items.is_empty() {
                    ui.label(
                        RichText::new(format!("({})", items.len()))
                            .small()
                            .color(MUTED),
                    );
                }
            })
            .body(|ui| {
                if items.is_empty() {
                    ui.label(
                        RichText::new(
                            "Its currencies are listed here once the filter has been written.",
                        )
                        .small()
                        .color(MUTED),
                    );
                }
                for c in items {
                    ui.horizontal(|ui| {
                        let current = s.currency_items.get(&c.name).copied().unwrap_or_default();
                        for choice in Choice::ALL {
                            if ui
                                .selectable_label(current == choice, choice.item_label())
                                .clicked()
                            {
                                if choice == Choice::Price {
                                    s.currency_items.remove(&c.name);
                                } else {
                                    s.currency_items.insert(c.name.clone(), choice);
                                }
                            }
                        }
                        ui.label(&c.name);
                        ui.label(RichText::new(ex_text(c.value_ex)).small().color(MUTED));
                    });
                }
            });
    }
    ui.horizontal(|ui| {
        ui.checkbox(&mut s.hide_gold, "Hide gold")
            .on_hover_text("Gold has no poe.ninja price, so it isn't among the kinds above");
        let changed = s.currency_kinds.len() + s.currency_items.len();
        if changed > 0
            && ui
                .small_button("All back to by price")
                .on_hover_text(format!("Forget the {changed} choice(s) made here"))
                .clicked()
        {
            s.currency_kinds.clear();
            s.currency_items.clear();
        }
    });
}

/// "Hide white and blue gear your character can't use" (`class_gear`):
/// the switch, the class (followed from the character's build, or picked)
/// and the weapon classes kept.
fn class_gear_ui(ui: &mut Ui, s: &mut Settings) {
    ui.checkbox(
        &mut s.hide_off_class,
        "Hide white and blue gear your character can't use",
    )
    .on_hover_text(
        "Normal and magic armour of a defence your class doesn't use (a Warrior keeps armour \
         bases, a Shadow evasion and energy shield ones), and weapons you don't wield. Rares, uniques \
         and valuable bases are never hidden by it",
    );
    ui.add_enabled_ui(s.hide_off_class, |ui| {
        ui.checkbox(
            &mut s.follow_character,
            "Follow the character you're playing (once imported)",
        );
        ui.horizontal(|ui| {
            ui.label("Class");
            if s.follow_character {
                let shown = if s.class.is_empty() {
                    "not known yet: import your character (Settings)".to_owned()
                } else {
                    s.class.clone()
                };
                ui.label(RichText::new(shown).color(PRICE));
            } else {
                egui::ComboBox::from_id_salt("class")
                    .selected_text(if s.class.is_empty() {
                        "Pick one"
                    } else {
                        s.class.as_str()
                    })
                    .show_ui(ui, |ui| {
                        for c in class_gear::classes() {
                            ui.selectable_value(&mut s.class, c.to_owned(), c);
                        }
                    });
            }
        });
        if let Some(attrs) = class_gear::class_attributes(&s.class) {
            let kept: Vec<&str> = attrs
                .iter()
                .map(|a| match a {
                    class_gear::Attr::Str => "armour",
                    class_gear::Attr::Dex => "evasion",
                    class_gear::Attr::Int => "energy shield",
                })
                .collect();
            ui.label(
                RichText::new(format!(
                    "Armour kept: {} bases (and hybrids of them); the rest hidden.",
                    kept.join(" and ")
                ))
                .small()
                .color(MUTED),
            );
        }
        ui.label(if s.character.is_empty() {
            "Weapons you use (the rest hidden)".to_owned()
        } else {
            format!(
                "Weapons {} uses (the rest hidden; each character keeps its own)",
                s.character
            )
        });
        ui.horizontal_wrapped(|ui| {
            for w in class_gear::weapon_classes() {
                let in_build = s.build_weapons.iter().any(|b| b == w);
                let kept = in_build || s.keep_weapons.iter().any(|k| k == w);
                if in_build && s.follow_character {
                    // From the build: it goes when the build drops it.
                    ui.add_enabled(false, egui::Button::selectable(true, w))
                        .on_disabled_hover_text("In your build");
                } else if ui.selectable_label(kept, w).clicked() {
                    if kept {
                        s.keep_weapons.retain(|k| k != w);
                        s.build_weapons.retain(|k| k != w);
                    } else {
                        s.keep_weapons.push(w.to_owned());
                    }
                }
            }
        });
        if s.build_weapons.is_empty() && s.keep_weapons.is_empty() {
            ui.label(
                RichText::new("No weapons known yet: none are hidden until one is.")
                    .small()
                    .color(MUTED),
            );
        }
    });
}

/// A slider's choices: Off (NeverSink decides), Hide, then 1..=max.
/// Hovering the label says `hint` (empty: nothing), for what a choice does
/// beyond its words.
fn slider_combo(
    ui: &mut Ui,
    label: &str,
    hint: &str,
    id: &str,
    value: &mut Slider,
    max: u8,
    word: &str,
) {
    ui.horizontal(|ui| {
        let name = ui.label(label);
        if !hint.is_empty() {
            name.on_hover_text(hint);
        }
        let text = |v: Slider| match v {
            Slider::Off => "Off (NeverSink decides)".to_owned(),
            Slider::Hide => "Hide all".to_owned(),
            Slider::From(n) => format!("{word} {n} and up"),
        };
        egui::ComboBox::from_id_salt(id)
            .selected_text(text(*value))
            .show_ui(ui, |ui| {
                for v in [Slider::Off, Slider::Hide]
                    .into_iter()
                    .chain((1..=max).rev().map(Slider::From))
                {
                    ui.selectable_value(value, v, text(v));
                }
            });
    });
}

fn drops(ui: &mut Ui, s: &mut Settings) {
    slider_combo(
        ui,
        "Unidentified rares",
        "Lower tiers are hidden, in the campaign too. Still shown: extra sockets, 21%+ quality, \
         and anything your groups or lists show. Identified rares are left to NeverSink.",
        "rare tier",
        &mut s.rare_tier,
        MAX_RARE_TIER,
        "Tier",
    );
    slider_combo(
        ui,
        "Rare jewels",
        "",
        "jewel tier",
        &mut s.rare_jewel_tier,
        MAX_RARE_TIER,
        "Tier",
    );
    slider_combo(
        ui,
        "Waystones",
        "",
        "waystone tier",
        &mut s.waystone_tier,
        MAX_WAYSTONE_TIER,
        "Tier",
    );
    slider_combo(
        ui,
        "Uncut skill and spirit gems",
        "",
        "gem level",
        &mut s.uncut_gem_level,
        MAX_UNCUT_GEM_LEVEL,
        "Level",
    );
    slider_combo(
        ui,
        "Uncut support gems",
        "",
        "support level",
        &mut s.uncut_support_level,
        MAX_SUPPORT_GEM_LEVEL,
        "Level",
    );
    ui.horizontal(|ui| {
        ui.label("Gear with quality");
        ui.add(egui::Slider::new(&mut s.quality, 0..=30).suffix("%"))
            .on_hover_text("0: off");
    });
    ui.checkbox(&mut s.pinnacle_keys, "Show pinnacle keys");
    ui.checkbox(
        &mut s.show_exotics,
        "Keep NeverSink's exotic gear above every hide",
    )
    .on_hover_text("Valuable bases (Lament Amulet...) and identified items with valuable mods");
    ui.checkbox(
        &mut s.hide_other_gear,
        "Hide every other normal, magic and rare equipment",
    )
    .on_hover_text(
        "A strict end-game filter: gear none of the rules above shows is hidden \
             (exceptional bases, with extra sockets or quality, are still shown)",
    );
    ui.horizontal_wrapped(|ui| {
        if s.rare_tier != Slider::Off {
            sample(ui, "Gold Ring", &styles::RARE);
        }
        if s.waystone_tier != Slider::Off {
            sample(ui, "Waystone (Tier 15)", &styles::WAYSTONE);
        }
        if s.uncut_gem_level != Slider::Off || s.uncut_support_level != Slider::Off {
            sample(ui, "Uncut Skill Gem", &styles::UNCUT_GEM);
        }
        if s.pinnacle_keys {
            sample(ui, "Simulacrum", &styles::PINNACLE);
        }
    });
}

fn groups(ui: &mut Ui, lf: &mut LootFilter) {
    ui.label(
        RichText::new(
            "Show or hide items by name (a base, a unique, or \"Base|nonunique\", \
             \"Splinter|x15\" for stacks of 15), or give everything worth more a look of \
             its own.",
        )
        .small()
        .color(MUTED),
    );
    lf.adding
        .resize(2 + lf.settings.groups.len(), String::new());
    let mut remove = None;
    for (i, g) in lf.settings.groups.iter_mut().enumerate() {
        ui.push_id(("group", i), |ui| {
            look::separator(ui);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut g.name).desired_width(150.0));
                egui::ComboBox::from_id_salt("mode")
                    .selected_text(g.mode.label())
                    .show_ui(ui, |ui| {
                        for m in GroupMode::ALL {
                            ui.selectable_value(&mut g.mode, m, m.label());
                        }
                    });
                if ui.small_button("Remove").clicked() {
                    remove = Some(i);
                }
            });
            match g.mode {
                GroupMode::Value => {
                    ui.horizontal(|ui| {
                        ui.label("Worth at least");
                        ui.add(
                            egui::DragValue::new(&mut g.threshold)
                                .range(0.0..=100_000.0)
                                .speed(0.1),
                        );
                        unit_combo(ui, "unit", &mut g.unit);
                        sample(ui, "Worth it", &styles::GROUP);
                    });
                }
                mode => {
                    if mode == GroupMode::Show {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut g.always, "Beats the price looks");
                            sample(ui, "Shown", &styles::GROUP);
                        });
                    }
                    item_list(ui, &mut g.items, &mut lf.adding[2 + i]);
                }
            }
        });
    }
    if let Some(i) = remove {
        lf.settings.groups.remove(i);
        lf.adding.truncate(2);
    }
    if lf.settings.groups.len() < MAX_GROUPS && ui.button("Add a group").clicked() {
        lf.settings.groups.push(Group {
            name: format!("Group {}", lf.settings.groups.len() + 1),
            ..Group::default()
        });
    }
}

fn lists(ui: &mut Ui, lf: &mut LootFilter) {
    lf.adding
        .resize(2 + lf.settings.groups.len(), String::new());
    ui.label("Always show (plainly, never hidden)");
    let (always, rest) = lf.adding.split_at_mut(1);
    item_list(ui, &mut lf.settings.always_show, &mut always[0]);
    look::separator(ui);
    ui.label("Chance bases (normal ones shown, for an Orb of Chance)");
    item_list(ui, &mut lf.settings.chance_bases, &mut rest[0]);
}

/// A list of names: each with a button to take it off, and a box to add one.
fn item_list(ui: &mut Ui, items: &mut Vec<String>, adding: &mut String) {
    let mut remove = None;
    ui.horizontal_wrapped(|ui| {
        for (i, item) in items.iter().enumerate() {
            if ui
                .small_button(format!("{item}  \u{d7}"))
                .on_hover_text("Take it off")
                .clicked()
            {
                remove = Some(i);
            }
        }
    });
    if let Some(i) = remove {
        items.remove(i);
    }
    ui.horizontal(|ui| {
        let edit = ui.add(
            egui::TextEdit::singleline(adding)
                .hint_text("Add an item by name")
                .desired_width(220.0),
        );
        let entered = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (ui.button("Add").clicked() || entered) && !adding.trim().is_empty() {
            items.push(std::mem::take(adding).trim().to_owned());
        }
    });
}

/// A filter colour "R G B [A]" as egui's.
fn color(text: &str) -> Option<Color32> {
    let v: Vec<u8> = text
        .split_whitespace()
        .filter_map(|p| p.parse().ok())
        .collect();
    match v.as_slice() {
        [r, g, b] => Some(Color32::from_rgb(*r, *g, *b)),
        [r, g, b, a] => Some(Color32::from_rgba_unmultiplied(*r, *g, *b, *a)),
        _ => None,
    }
}

/// `name` as the game draws a drop's label in `look`: its background,
/// border and text colour, in the game's font, sized by its font size.
fn sample(ui: &mut Ui, name: &str, look: &Style) {
    let text = color(look.text).unwrap_or(Color32::WHITE);
    let fill = color(look.bg).unwrap_or(Color32::from_black_alpha(200));
    let border = color(look.border).unwrap_or(Color32::TRANSPARENT);
    // The game's sizes run 18..45; drawn at a third, as a label on the
    // ground reads at a glance.
    let size = f32::from(look.font.max(styles::MIN_FONT)) / 3.0;
    let galley = ui.painter().layout_no_wrap(
        name.to_owned(),
        egui::FontId::new(size, look::small_caps()),
        text,
    );
    let pad = egui::vec2(6.0, 3.0);
    let (rect, response) = ui.allocate_exact_size(galley.size() + pad * 2.0, egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, fill);
    if border.a() > 0 {
        painter.rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(1.5, border),
            egui::StrokeKind::Inside,
        );
    }
    painter.galley(rect.min + pad, galley, text);
    let mut tip = Vec::new();
    if !look.beam.is_empty() {
        tip.push(format!("{} beam", look.beam));
    }
    if !look.icon.is_empty() {
        tip.push(format!("minimap icon ({})", look.icon));
    }
    if !look.sound.is_empty() {
        tip.push(format!("alert sound {}", look.sound));
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name));
    if !tip.is_empty() {
        response.on_hover_text(tip.join(", "));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_colours_read() {
        assert_eq!(color("255 0 10"), Some(Color32::from_rgb(255, 0, 10)));
        assert_eq!(color("0 0 0 0"), Some(Color32::TRANSPARENT));
        assert_eq!(color("nope"), None);
    }
}
