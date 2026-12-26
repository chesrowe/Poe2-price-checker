//! The Endgame tracker's window, and its first tab, the Road to 100: how far the character is, how fast it goes, how
//! many maps the next level takes, and what a death would cost in minutes
//! of play (`pricer_core::road` does the sums). It also reminds of the
//! Omen of Amelioration, on screen, when one was just used up or missed.
//!
//! The game's log is followed all the time the overlay runs (a thread
//! here), so the pace is there when the window opens. The experience comes
//! with the character answers the campaign tracker and the import fetch
//! anyway: this window sends no request of its own to GGG.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::maps::Run;
use pricer_core::price::Money;
use pricer_core::road::{self, Omen, Reminder, View};

use super::boss_timer::BossTimer;
use super::deaths::DeathJournal;
use super::maps::MapTracker;
use super::panel::{BAD, MUTED, PRICE};
use super::textures::Icons;

/// The window holds what the endgame's log tells, a tab each, rather than a
/// window each: Ches asked for as few windows as possible (2026-12-26).
pub const WINDOW_TITLE: &str = "Endgame tracker";

/// What the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    /// This file's: the pace to level 100.
    #[default]
    Road,
    /// The map tracker (`maps.rs`).
    Maps,
    /// The death journal (`deaths.rs`).
    Deaths,
    /// The boss timer's list (`boss_timer.rs`).
    Bosses,
}

/// What is as it should be: the omen active, what it leaves of a death.
const GOOD: Color32 = Color32::from_rgb(120, 200, 120);

/// The least size, in points.
pub const MIN_SIZE: [f32; 2] = [340.0, 280.0];

/// How often the log is looked at for new lines.
const POLL: Duration = Duration::from_secs(1);

/// How often what was read is kept, at most: the log has a line every few
/// seconds of play, and reading a minute of it again costs nothing.
const KEEP_EVERY: Duration = Duration::from_secs(60);

/// How long a reminder waits for the panel to be free before it is
/// dropped: later than this it would be about something long past.
const REMIND_WITHIN: Duration = Duration::from_secs(60);

/// What the follower knows, shared with the window.
#[derive(Default)]
struct Known {
    /// Why there is nothing to show yet, or no longer.
    status: Option<String>,
    failed: bool,
    view: Option<View>,
    reminder: Option<(Reminder, Instant)>,
    /// The omen's box was ticked or cleared: for the follower to take.
    omen: Option<bool>,
    /// Whether the player is in a town or hideout; `None` while the log
    /// doesn't say.
    resting: Option<bool>,
}

/// The other tabs' ends of the log's reader: it is read once for them all.
pub struct Tellers {
    /// Told of the deaths.
    pub deaths: super::deaths::Teller,
    /// Told where the player is.
    pub bosses: super::boss_timer::Teller,
    /// Told of the maps run.
    pub maps: super::maps::Teller,
}

pub struct RoadWindow {
    pub open: bool,
    /// The tab shown; it stays as left while the app runs.
    pub tab: Tab,
    known: Arc<Mutex<Known>>,
    started: bool,
    was_open: bool,
    /// Whether to remind on screen, as the config has it.
    pub remind: bool,
    keep_remind: bool,
    /// The omen's price, and when it was asked for.
    price: Option<Money>,
    price_asked: Option<Instant>,
    /// "Ask GGG now" was pressed, or the window opened.
    ask: bool,
}

/// How often the omen's price is looked at while the window is open
/// (poe.ninja's answer is kept an hour).
const PRICE_EVERY: Duration = Duration::from_secs(3600);

impl RoadWindow {
    pub fn new(remind: bool) -> RoadWindow {
        RoadWindow {
            open: false,
            tab: Tab::default(),
            known: Arc::new(Mutex::new(Known {
                status: Some("Reading the game's log...".into()),
                ..Known::default()
            })),
            started: false,
            was_open: false,
            remind,
            keep_remind: false,
            price: None,
            price_asked: None,
            ask: false,
        }
    }

    /// Starts following the log (once). `save`: whether to keep what was
    /// read (not on a run on the user's own cache that must not write it).
    pub fn start(
        &mut self,
        ctx: &egui::Context,
        game_dir: String,
        cache_dir: PathBuf,
        save: bool,
        tellers: Tellers,
    ) {
        if std::mem::replace(&mut self.started, true) {
            return;
        }
        let known = Arc::clone(&self.known);
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("road".into())
            .spawn(move || follow(&known, &ctx, &game_dir, &cache_dir, save, &tellers));
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "the Road to 100 didn't start");
        }
    }

    /// Called every frame: the window just opened wants fresh numbers.
    pub fn notice_open(&mut self) {
        self.ask |= self.open && !self.was_open;
        self.was_open = self.open;
    }

    /// Whether to ask GGG for the character again.
    pub fn take_ask(&mut self) -> bool {
        std::mem::take(&mut self.ask)
    }

    /// The reminders' box as changed in the window, to keep in the config.
    pub fn take_remind(&mut self) -> Option<bool> {
        std::mem::take(&mut self.keep_remind).then_some(self.remind)
    }

    /// Whether to ask for the omen's price now (then it counts as asked).
    pub fn wants_price(&mut self) -> bool {
        let due = self.open && self.price_asked.is_none_or(|t| t.elapsed() >= PRICE_EVERY);
        if due {
            self.price_asked = Some(Instant::now());
        }
        due
    }

    pub fn priced(&mut self, price: Option<Money>) {
        // One that couldn't be had doesn't take away the one known.
        self.price = price.or(self.price.take());
    }

    /// The words of a reminder to show now. `free`: the panel can show it;
    /// until then it waits.
    pub fn take_reminder(&mut self, free: bool) -> Option<String> {
        let mut k = self.known.lock().unwrap();
        let (what, since) = k.reminder?;
        // Asked while the window covered the panel, and answered there by
        // ticking the box: asking again on closing it would be wrong, and
        // would hold up the next one (a death that used the omen up).
        // The tick counts before the follower has taken it, too.
        let answered = what == Reminder::Start
            && (k.omen == Some(true) || k.view.as_ref().is_some_and(|v| v.omen == Omen::Ready));
        if answered || !self.remind || since.elapsed() > REMIND_WITHIN {
            k.reminder = None;
            return None;
        }
        if !free {
            return None;
        }
        let (what, _) = k.reminder.take()?;
        Some(words(what, k.view.as_ref().and_then(|v| v.death_seconds)))
    }

    /// Whether the player is in a town or hideout, by the game's log;
    /// `None` when it doesn't say (no log found).
    pub fn resting(&self) -> Option<bool> {
        self.known.lock().unwrap().resting
    }

    /// The log is read (or can't be).
    pub fn settled(&self) -> bool {
        let k = self.known.lock().unwrap();
        k.failed || k.status.is_none()
    }

    pub fn state(&self) -> serde_json::Value {
        let k = self.known.lock().unwrap();
        serde_json::json!({
            "open": self.open,
            "tab": self.tab,
            "status": k.status,
            "view": k.view,
            "remind": self.remind,
            "omen_price": self.price.as_ref().map(ToString::to_string),
        })
    }
}

/// A reminder in words, with what a death costs when that is known.
fn words(what: Reminder, death: Option<[f64; 2]>) -> String {
    let time = |s: f64| road::duration(s);
    match what {
        Reminder::Start => {
            let cost = death.map_or(String::new(), |[bare, omen]| {
                format!(
                    " A death costs you about {} of play, or {} with one.",
                    time(bare),
                    time(omen)
                )
            });
            format!("Is your {} active?{cost}", road::OMEN)
        }
        Reminder::Used => {
            let saved = death.map_or(String::new(), |[bare, omen]| {
                format!(" It saved you about {} of play.", time(bare - omen))
            });
            format!(
                "Your {} was used up.{saved} Put in a new one and activate it.",
                road::OMEN
            )
        }
        Reminder::Missed => {
            let cost = death.map_or(String::new(), |[bare, _]| {
                format!(" That death cost about {} of play.", time(bare))
            });
            format!(
                "You had no {} active.{cost} Put one in and activate it.",
                road::OMEN
            )
        }
    }
}

/// The follower thread.
fn follow(
    known: &Mutex<Known>,
    ctx: &egui::Context,
    game_dir: &str,
    cache_dir: &std::path::Path,
    save: bool,
    Tellers {
        deaths,
        bosses,
        maps,
    }: &Tellers,
) {
    let mut kept = crate::road::load(cache_dir);
    let account_file = crate::campaign::account_file(cache_dir);
    let told_file = crate::road::told_file(cache_dir);
    let modified = |file: &std::path::Path| std::fs::metadata(file).and_then(|m| m.modified()).ok();
    let (mut account_seen, mut told_seen) = (None, None);
    let mut first = true;
    let mut unsaved = false;
    let mut saved_at = Instant::now();
    loop {
        let Some(log) = crate::campaign::find_log(game_dir) else {
            {
                let mut k = known.lock().unwrap();
                k.failed = true;
                k.status = Some(
                    "No Path of Exile 2 log found: set the game folder in Settings.".to_owned(),
                );
            }
            deaths.log_found(false);
            maps.log_found(false);
            ctx.request_repaint();
            std::thread::sleep(POLL * 10);
            continue;
        };
        deaths.log_found(true);
        maps.log_found(true);
        let mut changed = false;
        // Whose log it is, before its lines: a party member's level-up is
        // told apart from the player's by the account's own names. The
        // list counts as saying who plays only when it came after a login
        // (the campaign tracker asks for it then).
        let now = modified(&account_file);
        if now.is_some() && now != account_seen {
            let fresh = account_seen.is_some() && kept.who.logged_in && kept.who.entered;
            account_seen = now;
            if let Some(list) = crate::campaign::load_account(cache_dir) {
                kept.account(&list, fresh);
                changed = true;
            }
        }
        let read = kept.catch_up(&log);
        let died = kept.road.take_deaths();
        bosses.tell(
            kept.playing(),
            kept.road.place(),
            kept.road.moves(),
            !first && !died.is_empty(),
        );
        if first {
            // The journal or the map tracker is younger than the reading of
            // the log: what came before its first line is read for it, once.
            if deaths.wants_history() || maps.wants_history() {
                match crate::road::from_log(&log, cache_dir) {
                    Ok(mut whole) => {
                        if deaths.wants_history() {
                            deaths.history(whole.road.take_deaths());
                        }
                        if maps.wants_history() {
                            maps.history(whole.road.take_runs());
                        }
                    }
                    Err(e) => {
                        tracing::warn!(error = format!("{e:#}"), "no older deaths and maps read");
                    }
                }
            }
            deaths.history(died);
        } else {
            // Before the reminder is given out below: a death's reminder
            // goes in its note, which must be up by then.
            deaths.tell(died, kept.road.moved_on());
        }
        changed |= matches!(read, Ok(true));
        let resting = kept.road.resting();
        // After the lines: an answer is newer than what led up to it.
        let now = modified(&told_file);
        if now.is_some() && now != told_seen {
            told_seen = now;
            kept.told(&crate::road::load_told(cache_dir));
            changed = true;
        }
        // After GGG's answer: that gives the last maps their experience.
        let (runs, current) = (kept.road.take_runs(), kept.road.run().map(Run::key));
        if first {
            maps.history(runs);
            maps.tell(Vec::new(), current, resting);
        } else {
            maps.tell(runs, current, resting);
        }
        let reminder = kept.road.take_reminder();
        let omen = known.lock().unwrap().omen.take();
        if let (Some(ready), Some(name)) = (omen, kept.playing().map(str::to_owned)) {
            kept.road.set_omen(&name, ready);
            changed = true;
        }
        {
            let mut k = known.lock().unwrap();
            // Not for what happened before the app started.
            if let Some(r) = reminder.filter(|_| !first) {
                k.reminder = Some((r, Instant::now()));
            }
            if k.resting != resting {
                k.resting = resting;
                // The upgrade watch's note may be waiting for a town.
                ctx.request_repaint();
            }
            let status = read.err().map(|e| format!("{e:#}"));
            if changed || first || k.status != status {
                k.view = kept.view();
                k.failed = status.is_some();
                k.status = status;
                ctx.request_repaint();
            }
        }
        unsaved |= changed;
        // A box ticked by hand is kept at once: the log can't give it back.
        if save && unsaved && (first || omen.is_some() || saved_at.elapsed() >= KEEP_EVERY) {
            unsaved = false;
            saved_at = Instant::now();
            maps.keep();
            if let Err(e) = crate::road::save(cache_dir, &kept) {
                tracing::warn!(error = format!("{e:#}"), "the Road to 100 couldn't be kept");
            }
        }
        first = false;
        std::thread::sleep(POLL);
    }
}

/// The window, while open. Closing it sets `r.open` false.
pub fn window(
    ctx: &egui::Context,
    r: &mut RoadWindow,
    deaths: &mut DeathJournal,
    bosses: &mut BossTimer,
    maps: &mut MapTracker,
    icons: &mut Icons,
    fold: &mut super::title_bar::Fold,
) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard.
        .with_active(false)
        .with_inner_size([440.0, 540.0])
        .with_min_inner_size(fold.least(MIN_SIZE));
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("road"),
            builder,
            |ui, _class| {
                let bar = super::title_bar::show(ui, WINDOW_TITLE, fold);
                if bar.closed {
                    r.open = false;
                    return;
                }
                if bar.folded {
                    return;
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    super::look::across(ui, |ui| {
                        contents(ui, r, deaths, bosses, maps, icons, f32::INFINITY)
                    })
                });
                super::title_bar::resize_edges(ui);
            },
        )
    });
    hold
}

/// The window's contents, its tabs first: in its window, or in the panel for
/// a harness run, each tab's list at most `height` tall.
pub fn contents(
    ui: &mut Ui,
    r: &mut RoadWindow,
    deaths: &mut DeathJournal,
    bosses: &mut BossTimer,
    maps: &mut MapTracker,
    icons: &mut Icons,
    height: f32,
) {
    ui.horizontal(|ui| {
        ui.selectable_value(&mut r.tab, Tab::Road, "Road to 100")
            .on_hover_text("Your XP an hour, the maps to your next level, what a death costs");
        ui.selectable_value(&mut r.tab, Tab::Maps, "Maps")
            .on_hover_text("Which maps and waystone mods suit you: time, deaths and XP");
        ui.selectable_value(&mut r.tab, Tab::Deaths, "Death journal")
            .on_hover_text("Every death: when, where, and what killed you");
        ui.selectable_value(&mut r.tab, Tab::Bosses, "Boss times")
            .on_hover_text("How long your bosses take to die, by the hourglass timer");
    });
    super::look::separator(ui);
    match r.tab {
        Tab::Road => pace_to_100(ui, r, icons, height),
        Tab::Maps => super::maps::contents(ui, maps, height),
        Tab::Deaths => super::deaths::contents(ui, deaths, height),
        Tab::Bosses => super::boss_timer::contents(ui, bosses, height),
    }
}

/// The Road to 100's tab.
fn pace_to_100(ui: &mut Ui, r: &mut RoadWindow, icons: &mut Icons, height: f32) {
    let known = Arc::clone(&r.known);
    let mut k = known.lock().unwrap();
    if let Some(status) = &k.status {
        if k.failed {
            ui.add(egui::Label::new(RichText::new(status).color(BAD)).wrap());
        } else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(status);
            });
        }
    }
    let Some(v) = k.view.clone() else {
        if k.status.is_none() {
            let text = "Your character's level isn't known yet. It shows after the character's next import from GGG, or its next level.";
            ui.add(egui::Label::new(text).wrap());
            sign_in(ui);
        }
        return;
    };
    egui::ScrollArea::vertical()
        .id_salt("road")
        .max_height(height)
        .show(ui, |ui| {
            progress(ui, &v, &mut r.ask);
            if v.level >= road::MAX_LEVEL {
                return;
            }
            super::look::separator(ui);
            pace(ui, &v);
            if v.level >= road::ENDGAME {
                super::look::separator(ui);
                death(ui, &v, r, icons, &mut k.omen);
            }
            super::look::separator(ui);
            session(ui, &v);
        });
}

/// Which character, how far into the level, and how far to 100.
fn progress(ui: &mut Ui, v: &View, ask: &mut bool) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(v.name.as_str()).strong());
        ui.label(RichText::new(format!("level {}", v.level)).color(MUTED));
    });
    if v.level >= road::MAX_LEVEL {
        ui.label(
            RichText::new("Level 100. You made it!")
                .size(20.0)
                .color(PRICE),
        );
        return;
    }
    match v.percent {
        Some(percent) => {
            ui.add(
                egui::ProgressBar::new((percent / 100.0) as f32)
                    .text(format!("{percent:.1}% to level {}", v.level + 1)),
            )
            .on_hover_text(format!(
                "{} of {} experience",
                road::short(v.into as f64),
                road::short(v.size as f64)
            ));
            ui.horizontal(|ui| {
                let ago = v.asked.map_or(0.0, |t| {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    now.saturating_sub(t) as f64
                });
                ui.label(
                    RichText::new(format!("As GGG had it {} ago", road::duration(ago)))
                        .small()
                        .color(MUTED),
                )
                .on_hover_text(
                    "GGG saves your character from time to time, so this can trail the game a little. It is asked for as you change areas.",
                );
                if ui
                    .small_button("Ask again")
                    .on_hover_text("Asks GGG within a minute and a half, not more often")
                    .clicked()
                {
                    *ask = true;
                }
                // The age goes on by itself.
                ui.ctx().request_repaint_after(Duration::from_secs(30));
            });
        }
        None => {
            ui.add(
                egui::Label::new(
                    "How far into the level you are isn't known: the game's log only tells the level-ups.",
                )
                .wrap(),
            );
            sign_in(ui);
        }
    }
    ui.label(format!(
        "{:.0}% of all the experience to level 100",
        // Not 100% before it is.
        v.road_percent.min(99.0)
    ))
    .on_hover_text("The last levels take the most: level 92 is about halfway.");
}

/// Signing in to GGG, where its numbers would help and there is none.
fn sign_in(ui: &mut Ui) {
    if !super::no_build::signed_in(ui.ctx()) {
        super::no_build::sign_in_button(ui);
    }
}

/// The big numbers: maps and time to the next level, experience an hour.
fn pace(ui: &mut Ui, v: &View) {
    let Some(p) = v.pace else {
        ui.add(
            egui::Label::new(
                RichText::new("Your pace shows here once you've played a few maps.").color(MUTED),
            )
            .wrap(),
        );
        return;
    };
    let next = v.level + 1;
    egui::Grid::new("road pace")
        .num_columns(2)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            if let Some(maps) = v.maps_left {
                let s = if maps == 1 { "map" } else { "maps" };
                big(ui, &format!("{maps} {s}"), &format!("to level {next}"));
            }
            if let Some(s) = v.seconds_left {
                big(ui, &road::duration(s), &format!("of play to level {next}"));
            }
            big(
                ui,
                &road::short(p.per_hour),
                &format!(
                    "XP an hour ({:.1}% of the level)",
                    p.per_hour / v.size as f64 * 100.0
                ),
            );
            if let Some(s) = v.seconds_to_100 {
                big(ui, &road::duration(s), "of play to level 100, at least");
            }
        });
    ui.label(
        RichText::new(format!("From your last {} of play", road::duration(p.secs as f64)))
            .small()
            .color(MUTED),
    )
    .on_hover_text(
        "Deaths aren't in the pace: what one costs is below. Time in your hideout counts for up to 5 minutes a visit, time away doesn't. As you level, the same maps give less, so level 100 takes longer than this pace says.",
    );
    if let Some((area, share, full)) = v.area.filter(|(_, share, _)| *share < 0.9) {
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "This area is level {area}: at your level it gives about {:.0}% of its XP. Areas from level {full} give all of it.",
                    share * 100.0
                ))
                .color(BAD),
            )
            .wrap(),
        )
        .on_hover_text("By players' measurements: GGG doesn't publish the numbers.");
    }
}

/// One of the big numbers and what it is, as a grid row.
fn big(ui: &mut Ui, number: &str, what: &str) {
    ui.label(RichText::new(number).size(20.0).strong().color(PRICE));
    ui.label(what);
    ui.end_row();
}

/// What a death costs, and the omen that softens it.
fn death(ui: &mut Ui, v: &View, r: &mut RoadWindow, icons: &mut Icons, omen: &mut Option<bool>) {
    super::look::heading(ui, "If you die");
    match v.death_seconds {
        Some([bare, softened]) => {
            ui.horizontal_wrapped(|ui| {
                ui.label("You lose about");
                ui.label(RichText::new(road::duration(bare)).strong().color(BAD));
                ui.label("of play, or");
                ui.label(RichText::new(road::duration(softened)).strong().color(GOOD));
                ui.label("with an omen.");
            })
        }
        None => ui.horizontal_wrapped(|ui| {
            ui.label("You lose 10% of the level, or 2.5% with an omen.");
        }),
    }
    .response
    .on_hover_text(
        "A death in the endgame takes 10% of the level's experience, never more than you have in it. An Omen of Amelioration keeps 75% of that. By player guides: GGG doesn't publish the numbers.",
    );
    ui.horizontal(|ui| {
        ui.label(RichText::new(road::OMEN).strong());
        if let Some(price) = &r.price {
            super::panel::money(ui, icons, price, PRICE, None);
        }
    });
    let (text, colour) = match v.omen {
        Omen::Ready => (
            "Active, as you said. The game's log will tell when it's used up.",
            GOOD,
        ),
        Omen::Used => ("Your last death used it up. Put in a new one.", BAD),
        Omen::Missed => ("Your last death had none active.", BAD),
        Omen::Unknown => ("Do you have one active?", MUTED),
    };
    ui.add(egui::Label::new(RichText::new(text).color(colour)).wrap());
    let mut ready = omen.unwrap_or(v.omen == Omen::Ready);
    if ui
        .checkbox(&mut ready, "I have one active")
        .on_hover_text(
            "Put it in your main inventory and right-click it. The app can't see your inventory, so tick this yourself; it clears when you die.",
        )
        .changed()
    {
        *omen = Some(ready);
    }
    if ui
        .checkbox(&mut r.remind, "Remind me on screen")
        .on_hover_text(
            "A note when you start playing without one ticked, and after a death that used one up or had none",
        )
        .changed()
    {
        r.keep_remind = true;
    }
}

/// Since the player sat down to play.
fn session(ui: &mut Ui, v: &View) {
    let s = &v.session.span;
    let count = |n: u32, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    let mut text = format!(
        "This session: {}, {}, {}",
        road::duration(s.secs as f64),
        count(s.maps, "map"),
        count(s.deaths, "death")
    );
    if s.lost > 0
        && let Some(p) = &v.pace
    {
        text.push_str(&format!(
            " (cost about {})",
            road::duration(p.seconds_for(s.lost))
        ));
    }
    ui.add(egui::Label::new(text).wrap())
        .on_hover_text("A break of an hour starts a new one.");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminders_say_what_a_death_costs() {
        let death = Some([1800.0, 450.0]);
        assert_eq!(
            words(Reminder::Used, death),
            "Your Omen of Amelioration was used up. It saved you about 23 min of play. Put in a new one and activate it."
        );
        assert_eq!(
            words(Reminder::Start, None),
            "Is your Omen of Amelioration active?"
        );
        assert!(words(Reminder::Missed, death).contains("cost about 30 min of play"));
    }

    #[test]
    fn a_reminder_waits_for_the_panel_and_heeds_the_box() {
        let mut r = RoadWindow::new(true);
        let put = |r: &RoadWindow| {
            r.known.lock().unwrap().reminder = Some((Reminder::Start, Instant::now()));
        };
        put(&r);
        assert_eq!(r.take_reminder(false), None);
        assert!(r.take_reminder(true).is_some());
        assert_eq!(r.take_reminder(true), None, "once");
        r.remind = false;
        put(&r);
        assert_eq!(r.take_reminder(true), None);
        r.remind = true;
        assert_eq!(r.take_reminder(true), None, "dropped, not kept for later");
        // Ticked as active while it waited: nothing left to ask.
        put(&r);
        r.known.lock().unwrap().omen = Some(true);
        assert_eq!(r.take_reminder(false), None);
        r.known.lock().unwrap().omen = None;
        assert_eq!(r.take_reminder(true), None, "dropped by the tick");
        // A death is told whatever the box says.
        r.known.lock().unwrap().omen = Some(true);
        r.known.lock().unwrap().reminder = Some((Reminder::Used, Instant::now()));
        assert!(r.take_reminder(true).is_some());
    }
}
