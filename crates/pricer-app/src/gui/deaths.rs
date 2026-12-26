//! The death journal's window, and the note that asks for a picture of the
//! game's Death Summary after a death.
//!
//! The deaths come from the log's reader, the Road to 100's (`road.rs`
//! beside this): one reading of the log serves both ([`Teller`]). A death
//! is written down at once. What did it stands only in the game's Death
//! Summary, which the player has to open; the note says so, and a key (or
//! its button) takes the picture. It asks once a death, and goes when the
//! picture is taken, when it is closed, or when the player leaves the area.
//!
//! The Road to 100 has a word to say after a death too (its omen reminder).
//! That word goes into this note while there is one, so that a death never
//! brings up two.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::client_log::LogTime;
use pricer_core::death::{Damage, Death, Journal, Key, Recap};
use pricer_core::road;

use super::panel::{BAD, MUTED, PRICE};
use super::win::{self, Area};
use crate::recap::{Picture, Problem};

pub const WINDOW_TITLE: &str = "Death journal";
/// The note's window. Never shown (it has no title bar): it is how the
/// window is found.
pub const NOTE_TITLE: &str = "poe2-pricer: you died";

/// The least size, in points.
pub const MIN_SIZE: [f32; 2] = [340.0, 260.0];
/// How wide the note is, in points. Its height is what its words take.
const NOTE_WIDTH: f32 = 400.0;

/// How long what was read stays on screen.
const DONE_FOR: Duration = Duration::from_secs(12);

/// Deaths listed until "Show older" is pressed.
const LISTED: usize = 50;

/// A picture kept with no summary cut out of it (Windows couldn't read it)
/// is the whole screen: made this wide at most.
const WHOLE_WIDTH: f32 = 1400.0;

/// How far the picture of a death has got.
enum Step {
    /// The player has yet to open the summary and press the key.
    Waiting,
    Reading,
    /// It didn't work; the key can be pressed again.
    Problem(String),
    Done(Recap, Instant),
}

/// The note after a death.
struct Note {
    death: Key,
    place: String,
    step: Step,
    /// The omen's reminder, said here instead of in a note of its own.
    omen: Option<String>,
}

#[derive(Default)]
struct Known {
    journal: Journal,
    /// The log's history is in the journal.
    ready: bool,
    /// The game's log isn't found (nothing new will come).
    no_log: bool,
    note: Option<Note>,
    /// Whether to ask for pictures, as the config has it.
    ask: bool,
}

/// Where the picture comes from.
#[derive(Debug, Clone)]
pub enum Source {
    /// This part of the screen: the game's window.
    Screen(Area),
    /// A PNG in its place, for a harness run.
    File(PathBuf),
}

/// The log reader's end: tells the journal of deaths.
#[derive(Clone)]
pub struct Teller {
    known: Arc<Mutex<Known>>,
    ctx: egui::Context,
    cache_dir: PathBuf,
    save: bool,
}

impl Teller {
    /// Whether the log's older deaths are still to be read into it.
    pub fn wants_history(&self) -> bool {
        !self.known.lock().unwrap().ready
    }

    /// Whether the game's log was found.
    pub fn log_found(&self, found: bool) {
        self.known.lock().unwrap().no_log = !found;
    }

    /// Deaths from before the app was looking: kept, and nothing asked.
    pub fn history(&self, deaths: Vec<Death>) {
        self.keep(deaths);
        self.known.lock().unwrap().ready = true;
    }

    /// What the log told just now: deaths, and whether the player has left
    /// the last one's area.
    pub fn tell(&self, deaths: Vec<Death>, moved_on: bool) {
        let last = deaths.last().map(|d| (d.key(), d.place().to_owned()));
        if !deaths.is_empty() {
            self.keep(deaths);
        }
        let mut k = self.known.lock().unwrap();
        // What was read stays its time out: it asks for nothing.
        let asks = |n: &Note| !matches!(n.step, Step::Done(..) | Step::Reading);
        if moved_on && k.note.as_ref().is_some_and(asks) {
            k.note = None;
            self.ctx.request_repaint();
        }
        if let Some((death, place)) = last
            && !moved_on
            && k.ask
        {
            k.note = Some(Note {
                death,
                place,
                step: Step::Waiting,
                omen: None,
            });
            self.ctx.request_repaint();
        }
    }

    fn keep(&self, deaths: Vec<Death>) {
        let mut k = self.known.lock().unwrap();
        let mut new = false;
        for death in deaths {
            new |= k.journal.add(death);
        }
        if new {
            self.write(&k.journal);
        }
    }

    fn write(&self, journal: &Journal) {
        if !self.save {
            return;
        }
        if let Err(e) = crate::deaths::save(&self.cache_dir, journal) {
            tracing::warn!(
                error = format!("{e:#}"),
                "the death journal couldn't be kept"
            );
        }
    }

    /// Takes the picture, reads it and puts it on the death `key`.
    fn take(&self, key: &Key, source: &Source) {
        let step = match self.taken(key, source) {
            Ok(recap) => Step::Done(recap, Instant::now()),
            Err(problem) => Step::Problem(problem),
        };
        let mut k = self.known.lock().unwrap();
        // Another death's note by now isn't this one's to change.
        if let Some(note) = k.note.as_mut().filter(|n| n.death == *key) {
            note.step = step;
        }
        drop(k);
        self.ctx.request_repaint();
    }

    fn taken(&self, key: &Key, source: &Source) -> Result<Recap, String> {
        let screen = match source {
            Source::Screen(a) => {
                crate::recap::screen(a.left, a.top, a.right - a.left, a.bottom - a.top)
                    .ok_or("Windows gave no picture of the screen.")?
            }
            Source::File(path) => {
                let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                let ([width, height], rgba) = super::textures::png_rgba(&bytes)?;
                Picture {
                    width,
                    height,
                    rgba,
                }
            }
        };
        let started = Instant::now();
        let read = crate::recap::read(&screen);
        tracing::info!(
            elapsed = ?started.elapsed(),
            sure = read.as_ref().ok().map(|(r, _)| r.sure),
            problem = ?read.as_ref().err(),
            "the death summary"
        );
        match read {
            Ok((recap, cut)) => {
                self.put(key, Some(recap.clone()), &cut);
                Ok(recap)
            }
            Err(Problem::NoReader) => {
                // The picture is worth keeping even so.
                let by = (WHOLE_WIDTH / screen.width as f32).min(1.0);
                self.put(key, None, &screen.scaled(by));
                Err(format!(
                    "The picture is kept, but not read. {}",
                    Problem::NoReader
                ))
            }
            Err(problem) => Err(problem.to_string()),
        }
    }

    fn put(&self, key: &Key, recap: Option<Recap>, picture: &Picture) {
        // Not written on a run that must leave the user's files alone.
        let file = if self.save {
            crate::deaths::save_picture(&self.cache_dir, key, picture)
                .inspect_err(|e| tracing::warn!(error = format!("{e:#}"), "no picture kept"))
                .ok()
        } else {
            None
        };
        let mut k = self.known.lock().unwrap();
        k.journal.read(key, recap, file);
        self.write(&k.journal);
    }
}

pub struct DeathWindow {
    pub open: bool,
    tell: Teller,
    /// The character picked in the window; none: who died last.
    character: Option<String>,
    older: bool,
    /// The picture of the death opened last: one at a time, they are big.
    picture: Option<(String, Option<egui::TextureHandle>)>,
    /// "Ask for a picture" as ticked in the window, to keep in the config.
    keep_ask: Option<bool>,
    /// The key in place for the picture, when one could be.
    pub key: Option<String>,
    /// The game's window when the note came up: the note goes on its
    /// screen.
    on: Option<Area>,
    /// A harness run's picture, in place of the screen.
    pub picture_from: Option<PathBuf>,
}

impl DeathWindow {
    /// `save`: whether to keep the journal (not on a run on the user's own
    /// cache that must not write it).
    pub fn new(ctx: &egui::Context, cache_dir: &Path, save: bool, ask: bool) -> DeathWindow {
        let journal = crate::deaths::load(cache_dir);
        DeathWindow {
            open: false,
            tell: Teller {
                known: Arc::new(Mutex::new(Known {
                    ready: journal.is_some(),
                    journal: journal.unwrap_or_default(),
                    note: None,
                    no_log: false,
                    ask,
                })),
                ctx: ctx.clone(),
                cache_dir: cache_dir.to_owned(),
                save,
            },
            character: None,
            older: false,
            picture: None,
            keep_ask: None,
            key: None,
            on: None,
            picture_from: None,
        }
    }

    pub fn teller(&self) -> Teller {
        self.tell.clone()
    }

    pub fn set_ask(&mut self, ask: bool) {
        let mut k = self.tell.known.lock().unwrap();
        k.ask = ask;
        if !ask {
            k.note = None;
        }
    }

    pub fn take_ask(&mut self) -> Option<bool> {
        self.keep_ask.take()
    }

    /// There is a note on screen.
    pub fn noting(&self) -> bool {
        self.tell.known.lock().unwrap().note.is_some()
    }

    /// The note waits for a picture: the key is wanted.
    pub fn wants_picture(&self) -> bool {
        self.tell
            .known
            .lock()
            .unwrap()
            .note
            .as_ref()
            .is_some_and(|n| matches!(n.step, Step::Waiting | Step::Problem(_)))
    }

    /// Whether the note has room for the omen's reminder: one a death.
    pub fn wants_omen(&self) -> bool {
        self.tell
            .known
            .lock()
            .unwrap()
            .note
            .as_ref()
            .is_some_and(|n| n.omen.is_none())
    }

    pub fn say_omen(&mut self, words: String) {
        if let Some(note) = &mut self.tell.known.lock().unwrap().note {
            note.omen = Some(words);
        }
    }

    /// Takes the picture now (the key or the button was pressed): of the
    /// game's window, only with the game in front, so no other program's
    /// window is ever pictured.
    pub fn take_picture(&mut self, game_title: &str) {
        let source = match &self.picture_from {
            Some(file) => Some(Source::File(file.clone())),
            None => win::foreground()
                .filter(|(_, title)| title == game_title)
                .and_then(|(game, _)| win::area_of(game))
                .map(Source::Screen),
        };
        let mut k = self.tell.known.lock().unwrap();
        let Some(note) = &mut k.note else { return };
        // Pressed twice: one picture is being read already.
        if !matches!(note.step, Step::Waiting | Step::Problem(_)) {
            return;
        }
        let Some(source) = source else {
            note.step = Step::Problem("Click into the game first, then press it again.".into());
            return;
        };
        note.step = Step::Reading;
        let key = note.death.clone();
        drop(k);
        let tell = self.tell.clone();
        let spawned = std::thread::Builder::new()
            .name("death summary".into())
            .spawn(move || tell.take(&key, &source));
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "no picture taken");
        }
    }

    /// Called every frame: what was read goes from the screen in its time.
    fn tick(&mut self, ctx: &egui::Context) {
        let mut k = self.tell.known.lock().unwrap();
        if let Some(Note {
            step: Step::Done(_, at),
            ..
        }) = &k.note
        {
            match DONE_FOR.checked_sub(at.elapsed()) {
                Some(left) => ctx.request_repaint_after(left),
                None => k.note = None,
            }
        }
    }

    /// The log is read.
    pub fn settled(&self) -> bool {
        let k = self.tell.known.lock().unwrap();
        (k.ready || k.no_log)
            && !k
                .note
                .as_ref()
                .is_some_and(|n| matches!(n.step, Step::Reading))
    }

    pub fn state(&self) -> serde_json::Value {
        let k = self.tell.known.lock().unwrap();
        let name = self.showing(&k.journal);
        serde_json::json!({
            "open": self.open,
            "ready": k.ready,
            "ask": k.ask,
            "key": self.key,
            "character": name,
            "deaths": name.as_deref().map(|n| k.journal.of(n).collect::<Vec<_>>()),
            "pattern": name.as_deref().and_then(|n| k.journal.pattern(n)),
            "note": k.note.as_ref().map(|n| serde_json::json!({
                "place": n.place,
                "omen": n.omen,
                "step": match &n.step {
                    Step::Waiting => "waiting",
                    Step::Reading => "reading",
                    Step::Problem(_) => "problem",
                    Step::Done(..) => "done",
                },
            })),
        })
    }

    /// Whose deaths the window lists: the one picked, else who died last.
    fn showing(&self, journal: &Journal) -> Option<String> {
        self.character
            .clone()
            .or_else(|| journal.characters().first().map(|n| (*n).to_owned()))
    }
}

/// What a press in the note asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Picture,
    Close,
    Journal,
}

/// A kind of damage's colour, as the game has them.
fn colour(kind: Damage) -> Color32 {
    match kind {
        Damage::Physical => Color32::from_rgb(200, 190, 165),
        Damage::Fire => Color32::from_rgb(226, 92, 62),
        Damage::Cold => Color32::from_rgb(98, 160, 232),
        Damage::Lightning => Color32::from_rgb(226, 200, 70),
        Damage::Chaos => Color32::from_rgb(208, 80, 160),
    }
}

/// `46%` of the damage. By the kinds' own sum: the total may be misread.
fn share(recap: &Recap, amount: u32) -> f32 {
    let all: u32 = recap.damage.iter().sum();
    amount as f32 / all.max(1) as f32
}

fn percent(share: f32) -> String {
    format!("{:.0}%", share * 100.0)
}

/// `7301` as `7,301`.
fn thousands(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `7,301 damage in 8.6 seconds, 5 hits`.
fn sum_line(recap: &Recap) -> String {
    let mut text = format!("{} damage", thousands(recap.total));
    if let Some(s) = recap.seconds {
        text.push_str(&format!(" in {s} seconds"));
    }
    match recap.hits {
        Some(1) => text.push_str(", 1 hit"),
        Some(n) => text.push_str(&format!(", {n} hits")),
        None => {}
    }
    text
}

/// `Dec 26, 10:06`, and the year when it isn't this one's.
fn when(t: &LogTime) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS[usize::from(t.month.clamp(1, 12)) - 1];
    format!("{month} {}, {:02}:{:02}", t.day, t.hour, t.minute)
}

/// The note's words and buttons.
pub fn note(ui: &mut Ui, d: &mut DeathWindow) -> Option<Press> {
    d.tick(ui.ctx());
    let k = d.tell.known.lock().unwrap();
    let n = k.note.as_ref()?;
    let mut press = None;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("You died in {}", n.place))
                .strong()
                .size(16.0)
                .color(PRICE),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .small_button("x")
                .on_hover_text("No picture this time. The death stays in the journal.")
                .clicked()
            {
                press = Some(Press::Close);
            }
        });
    });
    let mut picture = |ui: &mut Ui| {
        let label = match &d.key {
            Some(key) => format!("Take picture ({key})"),
            None => "Take picture".to_owned(),
        };
        if ui.button(label).clicked() {
            press = Some(Press::Picture);
        }
    };
    match &n.step {
        Step::Waiting => {
            let text = match &d.key {
                Some(key) => format!(
                    "Open the death summary (the small chart button by Resurrect), then press {key}."
                ),
                None => "Open the death summary (the small chart button by Resurrect), then press the button here.".into(),
            };
            ui.add(egui::Label::new(text).wrap());
            picture(ui);
        }
        Step::Problem(problem) => {
            ui.add(egui::Label::new(RichText::new(problem).color(BAD)).wrap());
            picture(ui);
        }
        Step::Reading => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading the picture...");
            });
        }
        Step::Done(recap, _) => {
            ui.label(sum_line(recap));
            ui.horizontal_wrapped(|ui| kinds(ui, recap));
            unsure(ui, recap);
            if ui.button("Open the journal").clicked() {
                press = Some(Press::Journal);
            }
        }
    }
    if let Some(omen) = &n.omen {
        super::look::separator(ui);
        ui.add(egui::Label::new(omen).wrap());
    }
    press
}

/// `Fire 46%  Lightning 42%  Physical 12%`.
fn kinds(ui: &mut Ui, recap: &Recap) {
    for (kind, amount) in recap.kinds() {
        ui.label(
            RichText::new(format!("{} {}", kind.name(), percent(share(recap, amount))))
                .color(colour(kind)),
        );
    }
}

fn unsure(ui: &mut Ui, recap: &Recap) {
    if !recap.sure {
        ui.add(
            egui::Label::new(
                RichText::new("The numbers don't add up, so one may be misread: see the picture.")
                    .small()
                    .color(MUTED),
            )
            .wrap(),
        );
    }
}

/// The note in its own small window at the top of the game's screen, where
/// it is clear of the summary in the middle; what was pressed in it.
pub fn note_window(ctx: &egui::Context, d: &mut DeathWindow, game_title: &str) -> Option<Press> {
    if d.on.is_none() {
        let game = win::foreground().filter(|(_, title)| title == game_title);
        d.on = game
            .and_then(|(game, _)| win::work_area_of(game))
            .or_else(|| {
                let (x, y) = win::cursor();
                win::work_area_at(x, y)
            });
    }
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(NOTE_TITLE)
        .with_always_on_top()
        .with_taskbar(false)
        // The game keeps the keyboard, and stays in front for the picture.
        .with_active(false)
        .with_resizable(false)
        .with_inner_size([NOTE_WIDTH, 120.0]);
    let (press, size, ppp) = ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("you died"),
        builder,
        |ui, _class| {
            let shown = egui::Frame::central_panel(ui.style())
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.set_width(NOTE_WIDTH - 24.0);
                    note(ui, d)
                });
            let height = shown.response.rect.height();
            (
                shown.inner,
                [NOTE_WIDTH, height.ceil()],
                ui.ctx().pixels_per_point(),
            )
        },
    );
    if let (Some(window), Some(on)) = (win::find(NOTE_TITLE), d.on) {
        win::set_styles(window, true);
        let (w, h) = super::placed::in_pixels(size, ppp);
        let at = (on.left + (on.right - on.left - w) / 2, on.top + 8);
        if win::window_size(window) != Some((w, h)) || win::window_at(window) != Some(at) {
            win::place(window, at.0, at.1, w, h);
        }
    }
    press
}

impl DeathWindow {
    /// The note is closed, or gone by itself.
    pub fn close_note(&mut self) {
        self.tell.known.lock().unwrap().note = None;
        self.on = None;
    }

    /// No note is up: the next one finds its screen again.
    pub fn no_note(&mut self) {
        self.on = None;
    }
}

/// The window, while open. Closing it sets `d.open` false.
pub fn window(
    ctx: &egui::Context,
    d: &mut DeathWindow,
    fold: &mut super::title_bar::Fold,
) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard.
        .with_active(false)
        .with_inner_size([460.0, 560.0])
        .with_min_inner_size(fold.least(MIN_SIZE));
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("deaths"),
            builder,
            |ui, _class| {
                let bar = super::title_bar::show(ui, WINDOW_TITLE, fold);
                if bar.closed {
                    d.open = false;
                    return;
                }
                if bar.folded {
                    return;
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    super::look::across(ui, |ui| contents(ui, d, f32::INFINITY))
                });
                super::title_bar::resize_edges(ui);
            },
        )
    });
    hold
}

/// The window's contents: in its window, or in the panel for a harness
/// run, at most `height` tall.
pub fn contents(ui: &mut Ui, d: &mut DeathWindow, height: f32) {
    let known = Arc::clone(&d.tell.known);
    let mut k = known.lock().unwrap();
    let mut ask = k.ask;
    if ui
        .checkbox(&mut ask, "After a death, ask for a picture of the death summary")
        .on_hover_text(
            "The game's log tells when and where you died, but not what did it. That is in the game's death summary, which only you can open: a note then says which key takes a picture of it, and the app reads the numbers off that. The key is in the Settings.",
        )
        .changed()
    {
        k.ask = ask;
        if !ask {
            k.note = None;
        }
        d.keep_ask = Some(ask);
    }
    let k = &*k;
    if k.no_log {
        let text = "No Path of Exile 2 log found: set the game folder in Settings.";
        ui.add(egui::Label::new(RichText::new(text).color(BAD)).wrap());
    } else if !k.ready {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Reading the game's log...");
        });
        return;
    }
    let Some(name) = d.showing(&k.journal) else {
        if k.no_log {
            return;
        }
        ui.label("No deaths in the game's log yet. Keep it up!");
        return;
    };
    let characters = k.journal.characters();
    if characters.len() > 1 {
        egui::ComboBox::from_id_salt("whose deaths")
            .selected_text(&name)
            .show_ui(ui, |ui| {
                for c in characters {
                    if ui.selectable_label(c == name, c).clicked() {
                        d.character = Some(c.to_owned());
                        d.older = false;
                    }
                }
            });
    } else {
        ui.label(RichText::new(&name).strong());
    }
    let deaths: Vec<&Death> = k.journal.of(&name).collect();
    pattern(ui, &k.journal, &name, deaths.len());
    super::look::separator(ui);
    egui::ScrollArea::vertical()
        .id_salt("deaths")
        .max_height(height)
        .show(ui, |ui| {
            let listed = if d.older { deaths.len() } else { LISTED };
            for death in deaths.iter().take(listed) {
                row(ui, death, &d.tell.cache_dir, &mut d.picture);
            }
            if deaths.len() > listed
                && ui
                    .button(format!("Show {} older", deaths.len() - listed))
                    .clicked()
            {
                d.older = true;
            }
        });
}

/// How many deaths, and what the latest have in common.
fn pattern(ui: &mut Ui, journal: &Journal, name: &str, deaths: usize) {
    let s = if deaths == 1 { "death" } else { "deaths" };
    ui.label(
        RichText::new(format!("{deaths} {s}"))
            .size(20.0)
            .color(PRICE),
    );
    let Some(p) = journal.pattern(name) else {
        ui.add(
            egui::Label::new(
                RichText::new("What kills you most shows here once a death summary was read.")
                    .color(MUTED),
            )
            .wrap(),
        );
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(match p.of {
            1 => "The worst of the one summary read:".to_owned(),
            n => format!("The worst of your last {n} summaries:"),
        });
        for (kind, n) in &p.worst {
            let text = match p.of {
                1 => kind.name().to_owned(),
                _ => format!("{} {n}x", kind.name()),
            };
            ui.label(RichText::new(text).strong().color(colour(*kind)));
        }
    })
    .response
    .on_hover_text("Which kind of damage took the most in each death");
}

/// One death: a line, and all that is known of it when opened.
fn row(
    ui: &mut Ui,
    d: &Death,
    cache_dir: &Path,
    shown: &mut Option<(String, Option<egui::TextureHandle>)>,
) {
    let mut title = format!("{}  {}", when(&d.when), d.place());
    if d.area_level > 0 {
        title.push_str(&format!(" ({})", d.area_level));
    }
    // The kind that did the most, in its colour: what a glance is for.
    let worst = d.recap.as_ref().and_then(|r| {
        let (kind, amount) = *r.kinds().first()?;
        Some((kind, percent(share(r, amount))))
    });
    let mut job = egui::text::LayoutJob::default();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut add = |text: &str, color| {
        job.append(
            text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                ..Default::default()
            },
        );
    };
    add(&title, ui.visuals().text_color());
    if let Some((kind, percent)) = worst {
        add(&format!("  {} {percent}", kind.name()), colour(kind));
    }
    egui::CollapsingHeader::new(job)
        .id_salt((&d.when.to_string(), &d.character))
        .show(ui, |ui| {
            if let Some(level) = d.level {
                let cost = match (d.lost, d.omen) {
                    (0, _) => String::new(),
                    (_, false) => format!(", cost {}% of the level", road::DEATH_PERCENT),
                    (_, true) => format!(
                        ", cost {}% of the level: an {} saved the rest",
                        road::DEATH_PERCENT * road::OMEN_LEAVES,
                        road::OMEN
                    ),
                };
                ui.add(egui::Label::new(format!("At level {level}{cost}")).wrap());
            }
            match &d.recap {
                Some(recap) => summary(ui, recap),
                None if d.picture.is_none() => {
                    ui.label(RichText::new("No picture of the summary was taken.").color(MUTED));
                }
                None => {}
            }
            if let Some(file) = &d.picture {
                picture(ui, cache_dir, file, shown);
            }
        });
}

/// The summary as read: each kind of damage with its share as a bar.
fn summary(ui: &mut Ui, recap: &Recap) {
    ui.label(sum_line(recap));
    egui::Grid::new("damage taken")
        .num_columns(3)
        .show(ui, |ui| {
            for (kind, amount) in recap.kinds() {
                ui.label(RichText::new(kind.name()).color(colour(kind)));
                ui.label(thousands(amount));
                let part = share(recap, amount);
                ui.add(
                    egui::ProgressBar::new(part)
                        .desired_width(160.0)
                        .fill(colour(kind).gamma_multiply(0.7))
                        .text(percent(part)),
                );
                ui.end_row();
            }
        });
    if !recap.attackers.is_empty() {
        ui.add(egui::Label::new(format!("Attackers: {}", recap.attackers.join(", "))).wrap());
    }
    unsure(ui, recap);
}

fn picture(
    ui: &mut Ui,
    cache_dir: &Path,
    file: &str,
    shown: &mut Option<(String, Option<egui::TextureHandle>)>,
) {
    // Only one is held, so two deaths opened at once show a button for
    // the other instead of loading both over again every frame.
    if shown.as_ref().is_some_and(|(name, _)| name != file)
        && !ui.button("Show the picture").clicked()
    {
        return;
    }
    if shown.as_ref().is_none_or(|(name, _)| name != file) {
        let texture = std::fs::read(crate::deaths::folder(cache_dir).join(file))
            .ok()
            .and_then(|bytes| super::textures::decode_png(&bytes).ok())
            .map(|image| {
                ui.ctx()
                    .load_texture("death summary", image, egui::TextureOptions::LINEAR)
            });
        *shown = Some((file.to_owned(), texture));
    }
    match shown {
        Some((_, Some(texture))) => {
            ui.add(egui::Image::new(&*texture).max_width(ui.available_width()));
        }
        _ => {
            ui.label(RichText::new("Its picture is no longer kept.").color(MUTED));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn teller(ask: bool) -> (DeathWindow, Teller, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let d = DeathWindow::new(&ctx, dir.path(), true, ask);
        let t = d.teller();
        (d, t, dir)
    }

    fn death(second: u8) -> Death {
        Death {
            when: LogTime {
                year: 2026,
                month: 12,
                day: 26,
                hour: 10,
                minute: 6,
                second,
            },
            character: "Hero".into(),
            level: Some(92),
            area: "MapOasis".into(),
            area_name: Some("Oasis".into()),
            area_level: 79,
            omen: false,
            lost: 1,
            recap: None,
            picture: None,
        }
    }

    #[test]
    fn a_death_asks_until_the_area_is_left() {
        let (d, t, dir) = teller(true);
        assert!(t.wants_history());
        t.history(vec![death(1)]);
        assert!(!d.noting(), "old deaths ask nothing");
        t.tell(vec![death(2)], false);
        assert!(d.wants_picture());
        t.tell(Vec::new(), false);
        assert!(d.wants_picture(), "it stays");
        t.tell(Vec::new(), true);
        assert!(!d.noting());
        // Died and left between two looks at the log.
        t.tell(vec![death(3)], true);
        assert!(!d.noting());
        assert_eq!(crate::deaths::load(dir.path()).unwrap().deaths.len(), 3);
    }

    #[test]
    fn asked_not_to_it_only_writes_down() {
        let (d, t, dir) = teller(false);
        t.tell(vec![death(2)], false);
        assert!(!d.noting());
        assert_eq!(crate::deaths::load(dir.path()).unwrap().deaths.len(), 1);
    }

    #[test]
    fn the_omens_word_goes_in_the_note_once() {
        let (mut d, t, _dir) = teller(true);
        assert!(!d.wants_omen());
        t.tell(vec![death(2)], false);
        assert!(d.wants_omen());
        d.say_omen("Your omen was used up.".into());
        assert!(!d.wants_omen());
        assert_eq!(d.state()["note"]["omen"], "Your omen was used up.");
    }

    #[test]
    fn the_words() {
        let recap = Recap {
            total: 7301,
            seconds: Some(8.6),
            damage: [846, 3381, 0, 3074, 0],
            hits: Some(5),
            attackers: Vec::new(),
            sure: true,
        };
        assert_eq!(sum_line(&recap), "7,301 damage in 8.6 seconds, 5 hits");
        assert_eq!(percent(share(&recap, 3381)), "46%");
        assert_eq!(when(&death(2).when), "Dec 26, 10:06");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(thousands(999), "999");
    }
}
