//! The upgrade watch in the overlay (`pricer_core::upgrade_watch` says what
//! it is): when a look is started, the strip at the top of the Trader's
//! window that sets it up and lists what it found, and the note over the
//! game when it finds something.
//!
//! It has no window of its own: the Trader's already holds everything it
//! goes by (the search weights, the rotation, "Must have"), and Ches wants
//! features to share windows (2026-12-26).
//!
//! **The note keeps out of the way.** It comes up only in a town or a
//! hideout, since buying means travelling to the seller: in a map it could
//! only distract from the fight. It never takes the place of a price panel
//! or the note after a death, goes by itself, and what it told stays in the
//! strip and in the count on the menu.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText, Ui};
use pricer_core::Config;
use pricer_core::history::ago;
use pricer_core::price::Money;
use pricer_core::trader::SearchOptions;
use pricer_core::upgrade_watch::{Budget, CURRENCIES, Find, LOOKS_AN_HOUR, Watch};

use super::panel::{BAD, MUTED, PRICE, RISING};
use super::trader::{RARE, UNIQUE};
use super::win::Area;
use crate::upgrade_watch::{Ask, Held, Looked, keep, kept, look, unix_now};

/// The note's window. Never shown (it has no title bar): it is how the
/// window is found.
const NOTE_TITLE: &str = "poe2-pricer: an upgrade";
/// How wide the note is, in points.
const NOTE_WIDTH: f32 = 420.0;
/// How long the note stays when nobody points at it.
const NOTE_FOR: Duration = Duration::from_secs(45);
/// A find held back this long (seconds: a long map) isn't put on screen any
/// more, as it has likely sold. It is still in the strip, and counted.
const NOTE_WITHIN: u64 = 30 * 60;
/// The least pause after a look the trade site's limits had no room for.
const BUSY_WAIT: Duration = Duration::from_secs(60);
/// The pause after one the PC had no memory for.
const MEMORY_WAIT: Duration = Duration::from_secs(5 * 60);
/// How often the watch looks whether something is due. The overlay draws
/// nothing by itself while it is idle.
const TICK: Duration = Duration::from_secs(5);
/// The finds' list, at most this tall: the slots below are the window's
/// first use.
const LIST_HEIGHT: f32 = 190.0;

/// What the strip sets, as the config keeps it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings {
    pub on: bool,
    pub budget: String,
    pub least: u32,
    pub skip: Vec<String>,
}

impl Settings {
    fn of(config: &Config) -> Settings {
        Settings {
            on: config.upgrade_watch,
            budget: config.upgrade_budget.clone(),
            least: config.upgrade_least,
            skip: config.upgrade_skip.clone(),
        }
    }

    pub fn put_in(&self, config: &mut Config) {
        config.upgrade_watch = self.on;
        config.upgrade_budget.clone_from(&self.budget);
        config.upgrade_least = self.least;
        config.upgrade_skip.clone_from(&self.skip);
    }
}

/// The note on screen.
struct Note {
    /// The finds it tells of (listing ids), best first.
    ids: Vec<String>,
    until: Instant,
}

/// What a press in the note asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Close,
    /// "Open Trade for items".
    Open,
}

/// A look's end: the build it was for, its watch, and what came of it.
type Answer = (PathBuf, Watch, Result<Looked, Held>);

pub struct Upgrades {
    watch: Watch,
    /// The build `watch` is of.
    build: Option<PathBuf>,
    settings: Settings,
    /// The strip changed the settings, and the pointer is still down (a
    /// number being dragged): they go to the config once it is let go.
    edited: bool,
    changed: bool,
    /// When the look now going on began (unix seconds).
    looking: Option<u64>,
    answers: (Sender<Answer>, Receiver<Answer>),
    not_before: Option<Instant>,
    /// Why the last look came to nothing.
    held: Option<Held>,
    /// The slot last looked at.
    last_slot: Option<String>,
    game_open: bool,
    /// Whether looks may be started: not by a harness or preview run on the
    /// real site (it would spend the user's quota).
    may_look: bool,
    /// The trade site is a stand-in: no pace to keep.
    stand_in: bool,
    cache_dir: PathBuf,
    /// Whether to keep the watch on disk (not on a run on the user's own
    /// cache that must not write it).
    save: bool,
    show_slots: bool,
    /// Finds not told of on screen yet, best first.
    waiting: Vec<String>,
    note: Option<Note>,
    /// The screen the note is on.
    on: Option<Area>,
    press: Option<Press>,
}

impl Upgrades {
    pub fn new(cache_dir: &Path, scripted: bool, save: bool) -> Upgrades {
        let stand_in = crate::check::trade_is_a_stand_in();
        Upgrades {
            watch: Watch::default(),
            build: None,
            settings: Settings::default(),
            edited: false,
            changed: false,
            looking: None,
            answers: channel(),
            not_before: None,
            held: None,
            last_slot: None,
            game_open: false,
            may_look: !scripted || stand_in,
            stand_in,
            cache_dir: cache_dir.to_owned(),
            save,
            show_slots: false,
            waiting: Vec::new(),
            note: None,
            on: None,
            press: None,
        }
    }

    /// The strip's changes since the last call, for the config.
    pub fn take_changed(&mut self) -> Option<Settings> {
        std::mem::take(&mut self.changed).then(|| self.settings.clone())
    }

    /// Follows the config, unless the strip has a change on its way to it.
    pub fn use_settings(&mut self, config: &Config) {
        let now = Settings::of(config);
        if self.edited || self.changed || self.settings == now {
            return;
        }
        // Another budget, or switched on again: what held the last look up
        // may be over (signed in meanwhile), so it is tried now.
        self.not_before = None;
        self.held = None;
        if !now.on {
            self.waiting.clear();
            self.note = None;
        }
        self.settings = now;
    }

    pub fn wanted(&self) -> bool {
        self.settings.on
    }

    /// The build in use, and the rotation picked in the Trader's window
    /// (`rotation`, which starts as the one kept for the build).
    pub fn follow(&mut self, build: Option<&Path>, rotation: &mut Option<String>) {
        if self.build.as_deref() != build {
            self.watch = build.map(|b| kept(&self.cache_dir, b)).unwrap_or_default();
            self.build = build.map(Path::to_owned);
            self.waiting.clear();
            self.note = None;
            self.held = None;
            self.not_before = None;
            self.last_slot = None;
            rotation.clone_from(&self.watch.rotation);
        }
        match &rotation {
            // The Trader forgets its pick when the build changes.
            None => rotation.clone_from(&self.watch.rotation),
            Some(_) if *rotation != self.watch.rotation => {
                self.watch.rotation.clone_from(rotation);
                self.keep();
            }
            Some(_) => {}
        }
    }

    fn keep(&self) {
        let Some(build) = self.build.as_ref().filter(|_| self.save) else {
            return;
        };
        if let Err(e) = keep(&self.cache_dir, build, &self.watch) {
            tracing::warn!(error = format!("{e:#}"), "the upgrades couldn't be kept");
        }
    }

    /// Whether a look is due. `game_open` is asked only when all else says
    /// yes: it looks through every window on the desktop.
    pub fn due(&mut self, game_open: impl FnOnce() -> bool) -> bool {
        if !self.may_look
            || !self.settings.on
            || self.looking.is_some()
            || self.build.is_none()
            || Budget::parse(&self.settings.budget).is_none()
            || self.not_before.is_some_and(|at| Instant::now() < at)
            || (!self.stand_in && self.watch.due_in(unix_now()) > 0)
        {
            return false;
        }
        self.game_open = game_open();
        self.game_open
    }

    /// Starts a look on a thread of its own, with a copy of the watch.
    pub fn start(
        &mut self,
        ctx: &egui::Context,
        config: &Config,
        options: SearchOptions,
        shop: Result<crate::optimize::RareShop, String>,
    ) {
        let Some(build) = self.build.clone() else {
            return;
        };
        let Some(ask) = Ask::new(config, build.clone(), options) else {
            return;
        };
        let shop = match shop {
            Ok(shop) => shop,
            Err(why) => return self.hold(Held::Failed(why)),
        };
        let mut watch = self.watch.clone();
        let (answer, ctx) = (self.answers.0.clone(), ctx.clone());
        self.looking = Some(unix_now());
        let spawned = std::thread::Builder::new()
            .name("upgrades".into())
            .spawn(move || {
                // A panic would leave "Looking..." up for ever.
                let looked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    look(&ask, &shop, &mut watch)
                }))
                .unwrap_or_else(|_| Err(Held::Failed("it broke off (see the log)".into())));
                let _ = answer.send((build, watch, looked));
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            self.looking = None;
            self.hold(Held::Failed(e.to_string()));
        }
    }

    fn hold(&mut self, why: Held) {
        let wait = match &why {
            Held::Busy(wait) => (*wait).max(BUSY_WAIT),
            Held::Memory => MEMORY_WAIT,
            // Not the pace's business where nothing was sent, but asking
            // again any sooner wouldn't help either.
            Held::SignIn(_) | Held::Failed(_) => {
                Duration::from_secs(pricer_core::upgrade_watch::EVERY)
            }
        };
        tracing::info!(?why, ?wait, "no look for upgrades");
        self.not_before = Some(Instant::now() + wait);
        self.held = Some(why);
    }

    /// Takes in a look that ended.
    pub fn take_answer(&mut self) {
        let Ok((build, mut watch, looked)) = self.answers.1.try_recv() else {
            return;
        };
        let started = self.looking.take().unwrap_or_else(unix_now);
        // The character changed meanwhile: not this one's.
        if self.build.as_ref() != Some(&build) {
            return;
        }
        watch.follow(&self.watch, started);
        self.watch = watch;
        match looked {
            Ok(looked) => {
                tracing::info!(
                    slot = looked.slot.as_deref(),
                    found = looked.found.len(),
                    refused = looked.refused.len(),
                    "looked for upgrades"
                );
                self.held = None;
                self.watch.last = Some(started);
                // Nothing left to look for: with no pace to keep, it would
                // ask for ever.
                self.not_before =
                    (self.stand_in && looked.slot.is_none()).then(|| Instant::now() + BUSY_WAIT);
                if looked.slot.is_some() {
                    self.last_slot = looked.slot;
                }
                let ids = looked.found.iter().map(|f| f.listing.id.clone());
                self.waiting.splice(0..0, ids);
            }
            Err(why) => {
                if matches!(why, Held::Failed(_)) {
                    self.watch.last = Some(started);
                }
                self.hold(why);
            }
        }
        self.keep();
    }

    /// When to wake up next; `None` while switched off.
    pub fn wake(&self) -> Option<Duration> {
        (self.may_look && self.settings.on).then_some(TICK)
    }

    /// The finds not seen in the strip yet: the menu's count.
    pub fn unseen(&self) -> usize {
        if self.settings.on {
            self.watch.unseen()
        } else {
            0
        }
    }

    fn find(&self, id: &str) -> Option<&Find> {
        self.watch.finds.iter().find(|f| f.listing.id == id)
    }

    /// Whether the note is on screen, bringing it up when there is news and
    /// `free` (a town, and nothing else in the way).
    pub fn noting(&mut self, free: bool) -> bool {
        let now = unix_now();
        let fresh: Vec<String> = self
            .waiting
            .iter()
            .filter(|id| {
                self.find(id)
                    .is_some_and(|f| !f.seen && now.saturating_sub(f.at) < NOTE_WITHIN)
            })
            .cloned()
            .collect();
        self.waiting = fresh;
        let gone = self.note.as_ref().is_some_and(|n| {
            n.until <= Instant::now() || !n.ids.iter().any(|id| self.find(id).is_some())
        });
        if gone {
            self.note = None;
        }
        if self.note.is_none() && free && !self.waiting.is_empty() {
            self.note = Some(Note {
                ids: std::mem::take(&mut self.waiting),
                until: Instant::now() + NOTE_FOR,
            });
        }
        if self.note.is_none() {
            self.on = None;
        }
        self.note.is_some()
    }

    pub fn has_note(&self) -> bool {
        self.note.is_some()
    }

    pub fn close_note(&mut self) {
        self.note = None;
        self.on = None;
    }

    pub fn pressed(&mut self, press: Option<Press>) {
        self.press = press.or(self.press);
    }

    pub fn take_press(&mut self) -> Option<Press> {
        self.press.take()
    }

    /// The strip is on screen: what it lists is seen, and needs no note.
    fn seen(&mut self) {
        self.waiting.clear();
        if self.watch.unseen() > 0 {
            self.watch.see_all();
            self.keep();
        }
    }

    /// How it stands, in a line; whether that is trouble.
    fn status(&self) -> (String, bool) {
        let next = || {
            let pace = self.watch.due_in(unix_now());
            let held = self.not_before.map_or(0, |at| {
                at.saturating_duration_since(Instant::now()).as_secs()
            });
            match pace.max(held) {
                0..60 => "The next look is within a minute.".to_owned(),
                s => format!("The next look is in {} min.", s.div_ceil(60)),
            }
        };
        if Budget::parse(&self.settings.budget).is_none() {
            return (
                "Set the most you'd pay for one item to start.".into(),
                false,
            );
        }
        if self.looking.is_some() {
            return ("Looking for upgrades now...".into(), false);
        }
        match &self.held {
            Some(Held::Busy(_)) => {
                return (
                    format!(
                        "Waiting: price checks come first at the trade site. {}",
                        next()
                    ),
                    false,
                );
            }
            Some(Held::Memory) => {
                return (
                    format!(
                        "Waiting: your PC has too little memory free for Path of Building. {}",
                        next()
                    ),
                    false,
                );
            }
            Some(Held::SignIn(why)) => return (why.clone(), true),
            Some(Held::Failed(why)) => {
                return (
                    format!(
                        "The last look failed: {}. {}",
                        why.trim_end_matches('.'),
                        next()
                    ),
                    true,
                );
            }
            None => {}
        }
        let last = match (&self.last_slot, self.watch.last) {
            (Some(slot), Some(at)) => {
                format!(
                    "Last looked at {slot}, {}. ",
                    ago(unix_now().saturating_sub(at))
                )
            }
            _ => String::new(),
        };
        let next = if self.game_open || self.watch.due_in(unix_now()) > 0 {
            next()
        } else {
            "It looks while the game is open.".to_owned()
        };
        (format!("{last}{next}"), false)
    }

    /// For the harness's `state` dump.
    pub fn state(&self) -> serde_json::Value {
        serde_json::json!({
            "on": self.settings.on,
            "looking": self.looking.is_some(),
            "held": self.held.as_ref().map(|h| format!("{h:?}")),
            "last_slot": self.last_slot,
            "rotation": self.watch.rotation,
            "waiting": self.waiting.len(),
            "unseen": self.unseen(),
            "note": self.note.as_ref().map(|n| n.ids.len()),
            "finds": self.watch.finds.iter().map(|f| serde_json::json!({
                "id": f.listing.id,
                "slot": f.slot,
                "title": f.title,
                "price": f.price().map(|p| p.to_string()),
                "changes": f.changes(),
                "score": f.score,
                "seen": f.seen,
            })).collect::<Vec<_>>(),
        })
    }
}

/// The strip at the top of the Trader's window. `slots`: the window's rows
/// (slot, label). `weighs`: what its search weights weigh, in words.
pub fn strip(ui: &mut Ui, u: &mut Upgrades, slots: &[(String, String)], weighs: &str) {
    let mut now = u.settings.clone();
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut now.on, "Tell me about upgrades")
            .on_hover_text(format!(
                "While the game is open, looks at the trade site about {LOOKS_AN_HOUR} times \
                 an hour, one slot at a time, for an item that makes this character better. \
                 Each one is tried on in a copy of your build first. A note comes up in town \
                 or your hideout when there is one, and you decide whether to travel."
            ));
        // Only then: switched off, it is one box and no more.
        if !now.on {
            return;
        }
        budget(ui, &mut now.budget);
        ui.label("Better by");
        ui.add(
            egui::DragValue::new(&mut now.least)
                .range(1..=100)
                .speed(0.1)
                .suffix("%")
                .update_while_editing(false),
        )
        .on_hover_text("The least an item must gain, all your search weights taken together");
        let skipped = slots.iter().filter(|(s, _)| now.skip.contains(s)).count();
        let label = match skipped {
            0 => "Slots...".to_owned(),
            n => format!("Slots ({n} left out)..."),
        };
        ui.toggle_value(&mut u.show_slots, label);
    });
    if now.on && u.show_slots {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(RichText::new("Look for upgrades in").color(MUTED));
            ui.horizontal_wrapped(|ui| {
                for (slot, label) in slots {
                    let mut wanted = !now.skip.contains(slot);
                    if ui.checkbox(&mut wanted, label).changed() {
                        now.skip.retain(|s| s != slot);
                        if !wanted {
                            now.skip.push(slot.clone());
                        }
                    }
                }
            });
        });
    }
    if now != u.settings {
        u.settings = now;
        u.edited = true;
    }
    // A number being dragged changes on every frame, and each change would
    // write the config file.
    if u.edited && !ui.input(|i| i.pointer.any_down()) {
        u.edited = false;
        u.changed = true;
    }
    if !u.settings.on {
        return;
    }
    let (status, trouble) = u.status();
    let colour = if trouble { BAD } else { MUTED };
    ui.add(egui::Label::new(RichText::new(status).color(colour)).wrap());
    if !weighs.is_empty() {
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "Better means: {weighs}. Change it in \"Search weights\"."
                ))
                .color(MUTED),
            )
            .wrap(),
        );
    }
    u.seen();
    let mut away = None;
    egui::ScrollArea::vertical()
        .id_salt("upgrades")
        .max_height(LIST_HEIGHT)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for f in &u.watch.finds {
                ui.add_space(4.0);
                if row(ui, f) {
                    away = Some(f.listing.id.clone());
                }
            }
        });
    super::travel::note(ui, u.watch.finds.iter().map(|f| f.listing.id.as_str()));
    if let Some(id) = away {
        u.watch.dismiss(&id, unix_now());
        u.keep();
    }
}

/// "Up to 3 divine": the most to pay for one item, as the config's text.
fn budget(ui: &mut Ui, text: &mut String) {
    let set = Budget::parse(text).map(|b| b.0);
    // The currency picked before a number is typed has nowhere to go in the
    // config: it is kept with the window until then.
    let id = ui.make_persistent_id("upgrade-currency");
    let mut currency = set.as_ref().map_or_else(
        || {
            ui.data(|d| d.get_temp::<String>(id))
                .unwrap_or_else(|| "divine".into())
        },
        |m| m.currency.clone(),
    );
    let mut amount = set.as_ref().map_or(0.0, |m| m.amount);
    ui.label("Up to");
    let typed = ui
        .add(
            egui::DragValue::new(&mut amount)
                .range(0.0..=100_000.0)
                .speed(0.1)
                .max_decimals(1)
                .update_while_editing(false),
        )
        .on_hover_text("The most to pay for one item: click to type it");
    let before = currency.clone();
    egui::ComboBox::from_id_salt("upgrade-budget")
        .selected_text(&currency)
        .width(80.0)
        .show_ui(ui, |ui| {
            for c in CURRENCIES {
                ui.selectable_value(&mut currency, c.to_owned(), c);
            }
        });
    if before != currency {
        ui.data_mut(|d| d.insert_temp(id, currency.clone()));
    }
    if typed.changed() || before != currency {
        *text = if amount > 0.0 {
            Budget(Money { amount, currency }).text()
        } else {
            String::new()
        };
    }
}

fn title(f: &Find) -> RichText {
    let colour = if f.listing.item.rarity.as_deref() == Some("Unique") {
        UNIQUE
    } else {
        RARE
    };
    RichText::new(&f.title).strong().color(colour)
}

/// Each weighted stat that changes, gains and losses in their colours.
fn changes(ui: &mut Ui, f: &Find) {
    ui.horizontal_wrapped(|ui| {
        for d in f.details.iter().filter(|d| d.change.abs() >= 0.05) {
            let colour = if d.change > 0.0 { RISING } else { BAD };
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    pricer_core::trader::score_text(d.change),
                    d.label
                ))
                .color(colour),
            );
        }
    });
}

fn notes(ui: &mut Ui, f: &Find) {
    for n in &f.notes {
        ui.add(egui::Label::new(RichText::new(n).color(PRICE)).wrap());
    }
}

/// One find in the strip; whether it was put away.
fn row(ui: &mut Ui, f: &Find) -> bool {
    let mut away = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(&f.label).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            away = ui.small_button("x").on_hover_text("Not this one").clicked();
            super::travel::button(ui, &f.listing, "Travel to hideout");
            ui.label(
                RichText::new(ago(unix_now().saturating_sub(f.at)))
                    .small()
                    .color(MUTED),
            );
            if let Some(p) = f.price() {
                ui.label(RichText::new(p.to_string()).strong().color(PRICE));
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(
                    egui::Label::new(title(f))
                        .truncate()
                        .sense(egui::Sense::hover()),
                )
                .on_hover_ui(|ui| super::trader::tooltip(ui, &f.as_found()));
            });
        });
    });
    changes(ui, f);
    notes(ui, f);
    away
}

/// The note's words and buttons: the best of what was found.
pub fn note(ui: &mut Ui, u: &mut Upgrades) -> Option<Press> {
    let n = u.note.as_ref()?;
    let ids: Vec<&String> = n.ids.iter().filter(|id| u.find(id).is_some()).collect();
    let f = u.find(ids.first()?)?;
    let mut press = None;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("Upgrade for your {}", f.label))
                .strong()
                .size(16.0)
                .color(PRICE),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .small_button("x")
                .on_hover_text("It stays listed in Trade for items")
                .clicked()
            {
                press = Some(Press::Close);
            }
        });
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(title(f));
        if let Some(p) = f.price() {
            ui.label(RichText::new(format!("for {p}")).strong().color(PRICE));
        }
    });
    changes(ui, f);
    notes(ui, f);
    let found = ago(unix_now().saturating_sub(f.at));
    let more = match ids.len() - 1 {
        0 => String::new(),
        1 => ", and 1 more".to_owned(),
        n => format!(", and {n} more"),
    };
    ui.label(RichText::new(format!("Found {found}{more}")).color(MUTED));
    ui.horizontal(|ui| {
        super::travel::button(ui, &f.listing, "Travel to hideout");
        if ui.small_button("Open Trade for items").clicked() {
            press = Some(Press::Open);
        }
    });
    super::travel::note(ui, [f.listing.id.as_str()]);
    // Not away under the pointer.
    let pointed = ui.ctx().input(|i| i.pointer.has_pointer());
    let ctx = ui.ctx().clone();
    if let Some(n) = &mut u.note {
        if pointed {
            n.until = n.until.max(Instant::now() + Duration::from_secs(5));
        }
        ctx.request_repaint_after(n.until.saturating_duration_since(Instant::now()));
    }
    press
}

/// The note in its own small window at the top of the game's screen.
pub fn note_window(ctx: &egui::Context, u: &mut Upgrades, game_title: &str) -> Option<Press> {
    let mut on = u.on;
    let press = super::placed::top_note(ctx, NOTE_TITLE, NOTE_WIDTH, &mut on, game_title, |ui| {
        note(ui, u)
    });
    u.on = on;
    press
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upgrades() -> Upgrades {
        let mut u = Upgrades::new(Path::new("none"), true, false);
        u.settings.on = true;
        u
    }

    fn found(u: &mut Upgrades, id: &str, at: u64) {
        let f = Find {
            slot: "Ring 1".into(),
            label: "Ring 1".into(),
            worn: None,
            listing: serde_json::from_value(serde_json::json!({"id": id})).unwrap(),
            title: id.into(),
            score: 6.0,
            details: Vec::new(),
            lines: Vec::new(),
            notes: Vec::new(),
            text: String::new(),
            at,
            seen: false,
        };
        u.watch.add(f);
        u.waiting.push(id.into());
    }

    #[test]
    fn the_note_waits_until_it_is_in_nobodys_way() {
        let mut u = upgrades();
        found(&mut u, "a", unix_now());
        assert!(!u.noting(false));
        assert!(u.noting(true));
        // Up, it stays: walking out of town doesn't snatch it away.
        assert!(u.noting(false));
        u.close_note();
        assert!(!u.noting(true), "told once");
        assert_eq!(u.unseen(), 1, "still counted on the menu");
    }

    #[test]
    fn a_find_seen_in_the_window_or_too_old_brings_up_no_note() {
        let mut u = upgrades();
        found(&mut u, "a", unix_now());
        u.seen();
        assert!(!u.noting(true));
        assert_eq!(u.unseen(), 0);
        found(&mut u, "b", unix_now() - NOTE_WITHIN);
        assert!(!u.noting(true));
        assert_eq!(u.unseen(), 1);
    }

    #[test]
    fn a_change_in_the_strip_isnt_undone_before_the_config_has_it() {
        let mut u = upgrades();
        let mut config = Config {
            upgrade_watch: true,
            ..Config::default()
        };
        u.use_settings(&config);
        u.settings.budget = "3 divine".into();
        u.edited = true;
        u.use_settings(&config);
        assert_eq!(u.settings.budget, "3 divine");
        assert!(u.take_changed().is_none(), "the pointer is still down");
        (u.edited, u.changed) = (false, true);
        u.take_changed().unwrap().put_in(&mut config);
        u.use_settings(&config);
        assert_eq!(config.upgrade_budget, "3 divine");
        assert_eq!(u.settings, Settings::of(&config));
    }

    /// What went wrong is told, and the next look isn't started at once.
    #[test]
    fn a_look_without_room_waits_and_says_so() {
        let mut u = upgrades();
        u.may_look = true;
        u.stand_in = false;
        u.build = Some("a.xml".into());
        u.settings.budget = "3 divine".into();
        assert!(!u.due(|| false), "the game is closed");
        assert!(u.due(|| true));
        u.hold(Held::Busy(Duration::from_secs(5)));
        assert!(!u.due(|| true));
        let (status, trouble) = u.status();
        assert!(status.contains("price checks come first"), "{status}");
        assert!(!trouble);
        // Switched off and on: tried again now.
        let mut config = Config::default();
        u.use_settings(&config);
        config.upgrade_watch = true;
        config.upgrade_budget = "3 divine".into();
        u.use_settings(&config);
        assert!(u.due(|| true));
    }

    #[test]
    fn the_rotation_picked_is_the_builds() {
        let mut u = upgrades();
        let mut picked = Some("Mapping".to_owned());
        // Another build: what was picked for the last one isn't its own.
        u.follow(Some(Path::new("a.xml")), &mut picked);
        assert_eq!(picked, None);
        picked = Some("Bossing".into());
        u.follow(Some(Path::new("a.xml")), &mut picked);
        // The Trader's window forgot it: put back.
        picked = None;
        u.follow(Some(Path::new("a.xml")), &mut picked);
        assert_eq!(picked.as_deref(), Some("Bossing"));
    }
}
