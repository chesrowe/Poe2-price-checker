//! The optimizer window's "Keep searching": the long searches (`poe2-pricer
//! optimize --long`, crate::long_search), read from their files every few
//! seconds: a strip for each one running, its finds as rows of the window's
//! one results list, and the others kept (Ches, 2026-12-19: "am I going to
//! be able to look at it any time and see where it's at, and then maybe try
//! something out, but then make it continue?").
//!
//! Why it only reads a file and starts a program: the search runs for
//! days, so it must not live in the overlay (closing the overlay, an
//! update restarting it, must not end it). The window starts it as its own
//! headless process with the window's set-up, writes its stop file to stop
//! it, and shows what its file says. Putting a find in the plan is the
//! plan's edits, as the quick answer's "Put in plan": the search goes on
//! meanwhile on its own copy of the build.
//!
//! It was a tab of its own until Ches (2026-12-24) had it folded into the
//! optimizer (the window's own notes say how the two share a list).
//!
//! A child module of the window's, so it reads the window's own state
//! (the set-up, the plan's edits) as the window's own code does.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText, Ui};
use pricer_core::long_search::{Find, LongState, Status};
use pricer_core::optimize::{Move, OptimizeRequest};
use pricer_core::pob::Change;
use pricer_core::steps;

use super::{
    BAD, CARD_FILL, Head, MUTED, ON_EDGE, ON_FILL, Optimizer, PRICE, RISING, RowId, SetupWords,
    View, card, edge, row_head,
};
use crate::long_search::{ago, clock, stage_label, trees_text};
use crate::pob_calc::{TraderAnswer, TraderAsk};

/// How often the file is read again.
pub(super) const READ_EVERY: Duration = Duration::from_secs(3);

/// How long a search just started may take to be heard from: its program
/// loads Path of Building and the prices before it writes its file.
const START_WAIT: Duration = Duration::from_secs(180);

/// A search asked for and not heard from yet.
struct Starting {
    at: Instant,
    /// The searches running when it was asked for: another one running
    /// is it. (Not told by its file: weapon set 2's skill is filled in by
    /// the search itself, which can change the file's name.)
    beside: Vec<PathBuf>,
}

/// What was pressed and waits for a yes: these throw away what may be days
/// of searching, and nothing brings it back. Asked in the window itself,
/// where the button was, not in a window of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Confirm {
    Clear(PathBuf),
    StartOver(PathBuf),
    ClearAll,
}

/// What the window keeps of the long searches.
#[derive(Default)]
pub struct LongPage {
    /// The app's cache folder (set by the app).
    pub cache_dir: Option<PathBuf>,
    /// The long searches of the build in use, newest heard from first.
    states: Vec<(PathBuf, LongState)>,
    /// Between Start and the search's first word: without it the window said
    /// nothing for as long as Path of Building takes to load, and a second
    /// press started a second program.
    starting: Option<Starting>,
    /// The search asked for, just heard from: the window shows it.
    heard: Option<PathBuf>,
    /// The build's hash now (its file and plan), to tell finds of an older
    /// build.
    hash: Option<String>,
    /// The same for the build's file alone, without the plan open on it.
    saved_hash: Option<String>,
    read_at: Option<Instant>,
    read_for: Option<PathBuf>,
    /// A long search to start, for the app (the window's set-up).
    start: Option<OptimizeRequest>,
    /// Long searches go on while the game is in front (the config's
    /// `long_search_while_playing`, set by the app).
    pub while_playing: bool,
    /// The tick for it changed, for the app to save.
    set_while_playing: Option<bool>,
    /// Why the last start or stop didn't happen.
    pub problem: Option<String>,
    /// Stop asked: the file says running until the workers' next tick.
    stopping: Vec<PathBuf>,
    /// Pause (true) or Resume asked, until the search has taken it up.
    pausing: Vec<(PathBuf, bool)>,
    /// The kind of change a running search was asked to keep to (the inner
    /// none: every kind), until it has taken it up.
    focusing: Vec<(PathBuf, Option<steps::Group>)>,
    /// Running searches asked to stop and be forgotten: shown so until
    /// they're gone.
    clearing: Vec<PathBuf>,
    /// A clearing not said yes to yet.
    confirm: Option<Confirm>,
    /// What was put in the plan last, said once.
    put_in: Option<String>,
    /// The plan `put_in` speaks of has shown as unsaved since.
    plan_seen: bool,
    /// A find being sent to the in-game planner (the ask's id, which find),
    /// and what came of the last one, shown with that find.
    sending: Option<(u64, FindId)>,
    sent: Option<(FindId, Result<String, String>)>,
}

/// Which find: its place in the list changes while the search runs.
pub type FindId = (PathBuf, u64, u64);

pub(super) fn find_id(file: &Path, find: &Find) -> FindId {
    (file.to_owned(), find.found_at, find.score.to_bits())
}

impl LongPage {
    pub(super) fn sending(&self) -> bool {
        self.sending.is_some()
    }

    /// Takes the answer to a find's send, if `id` is it.
    pub(super) fn find_sent(&mut self, id: u64, answer: &Result<TraderAnswer, String>) -> bool {
        if self.sending.as_ref().is_none_or(|(asked, _)| *asked != id) {
            return false;
        }
        if let Some((_, find)) = self.sending.take() {
            let line = super::super::build::planner_line(answer.clone());
            self.sent = Some((find, line));
        }
        true
    }

    /// What came of the last send, if its find was one of this search's and
    /// is on the list (`rows`) no more.
    fn sent_and_gone(&self, file: &Path, rows: &[RowId]) -> Option<&Result<String, String>> {
        let (find, result) = self.sent.as_ref()?;
        let listed = rows
            .iter()
            .any(|r| matches!(r, RowId::Find(id) if id == find));
        (find.0 == file && !listed).then_some(result)
    }

    /// Whether the finds of `state` are of the build as it was before it
    /// changed. A plan open on the build isn't a change: the finds are
    /// still of the build under it.
    fn outdated(&self, state: &LongState) -> bool {
        let known = [&self.hash, &self.saved_hash];
        self.hash.is_some() && !known.iter().any(|h| h.as_ref() == Some(&state.build_hash))
    }

    /// A long search to start (the app runs `optimize --long`).
    pub fn take_start(&mut self) -> Option<OptimizeRequest> {
        self.start.take()
    }

    pub(super) fn is_starting(&self) -> bool {
        self.starting.is_some()
    }

    /// The search asked for, once, when it's first heard from.
    pub(super) fn take_heard(&mut self) -> Option<PathBuf> {
        self.heard.take()
    }

    pub(super) fn get(&self, file: &Path) -> Option<&(PathBuf, LongState)> {
        self.states.iter().find(|(p, _)| p == file)
    }

    pub(super) fn find(
        &self,
        is: impl Fn(&Path, &LongState) -> bool,
    ) -> Option<(PathBuf, LongState)> {
        self.states.iter().find(|(p, s)| is(p, s)).cloned()
    }

    /// The searches running.
    pub(super) fn running(&self) -> impl Iterator<Item = PathBuf> + '_ {
        let now = crate::long_search::now();
        self.states
            .iter()
            .filter(move |(_, s)| s.alive(now))
            .map(|(p, _)| p.clone())
    }

    /// A find is in the plan, not saved or dropped yet.
    pub(super) fn in_plan(&self) -> bool {
        self.put_in.is_some()
    }

    /// Looks whether the plan a find was put in is gone (saved or dropped):
    /// true once, when it is.
    pub(super) fn plan_done_with(&mut self, unsaved: bool) -> bool {
        if self.put_in.is_none() {
            return false;
        }
        if unsaved {
            self.plan_seen = true;
        } else if self.plan_seen {
            self.put_in = None;
            self.plan_seen = false;
            return true;
        }
        false
    }

    /// Asks the app to start a search.
    pub(super) fn ask_start(&mut self, ask: OptimizeRequest) {
        self.starting = Some(Starting {
            at: Instant::now(),
            beside: self.running().collect(),
        });
        self.problem = None;
        self.start = Some(ask);
        self.read_at = None;
    }

    /// Whether a search asked for is still to be heard from; `alive` are
    /// the ones running now.
    fn still_starting(&mut self, alive: &[PathBuf]) {
        let Some(s) = &self.starting else {
            return;
        };
        let new = alive.iter().find(|p| !s.beside.contains(p)).cloned();
        let heard = new.is_some();
        self.heard = new.or(self.heard.take());
        let late = s.at.elapsed() >= START_WAIT;
        // A problem is the app's: the program couldn't be started.
        if heard || late || self.problem.is_some() {
            self.starting = None;
        }
        if late && !heard && self.problem.is_none() {
            self.problem = Some(
                "The long search hasn't started after 3 minutes. Its log is in the app's cache, \
                 under pob-calc\\long."
                    .into(),
            );
        }
    }

    /// The "Keep searching while I play" tick, when it was changed.
    pub fn take_while_playing(&mut self) -> Option<bool> {
        self.set_while_playing.take()
    }

    /// Reads the files again when it's time (or the build changed).
    pub(super) fn refresh(&mut self, build: Option<&Path>) {
        let due = self.read_at.is_none_or(|t| t.elapsed() >= READ_EVERY)
            || self.read_for.as_deref() != build;
        let Some(cache) = self.cache_dir.clone() else {
            return;
        };
        if !due {
            return;
        }
        self.read_at = Some(Instant::now());
        self.read_for = build.map(Path::to_owned);
        let Some(build) = build else {
            self.states.clear();
            self.hash = None;
            self.saved_hash = None;
            return;
        };
        let name = build.display().to_string();
        self.states = crate::long_search::states(&cache)
            .into_iter()
            .filter(|(_, s)| s.build == name)
            .collect();
        self.hash = crate::long_search::build_hash(&cache, build);
        self.saved_hash = crate::long_search::saved_hash(build);
        let now = crate::long_search::now();
        let alive: Vec<PathBuf> = self
            .states
            .iter()
            .filter(|(_, s)| s.alive(now))
            .map(|(p, _)| p.clone())
            .collect();
        self.still_starting(&alive);
        self.stopping.retain(|p| alive.contains(p));
        let on_hold = |p: &Path| self.states.iter().any(|(f, s)| f == p && s.on_hold);
        self.pausing
            .retain(|(p, to)| alive.contains(p) && on_hold(p) != *to);
        // (The search deletes the file as it takes up what it says, after
        // it has written so in its own.)
        self.focusing
            .retain(|(p, _)| alive.contains(p) && crate::long_search::focus_path(p).exists());
        // A search clears itself as it ends, but one started before the
        // program could (it runs from its own older copy, for days) only
        // stops: its files are deleted here then.
        let ended: Vec<PathBuf> = self
            .clearing
            .iter()
            .filter(|p| !alive.contains(p))
            .cloned()
            .collect();
        self.clearing.retain(|p| alive.contains(p));
        for file in ended {
            self.clear(&file);
        }
    }

    /// Forgets one search: at once when it isn't running, else once it has
    /// stopped. True when it's gone now.
    fn clear(&mut self, file: &Path) -> bool {
        match crate::long_search::clear(file) {
            Ok(true) => {
                self.states.retain(|(p, _)| p != file);
                true
            }
            Ok(false) => {
                if !self.clearing.iter().any(|p| p == file) {
                    self.clearing.push(file.to_owned());
                }
                false
            }
            Err(e) => {
                self.problem = Some(format!("Couldn't clear the long search: {e:#}"));
                false
            }
        }
    }

    /// What the harness's `state` step shows of them.
    pub fn state(&self) -> serde_json::Value {
        let now = crate::long_search::now();
        serde_json::json!({
            "searches": self.states.iter().map(|(_, s)| serde_json::json!({
                "goal": s.goal_label,
                "alive": s.alive(now),
                "status": s.status,
                "on_hold": s.on_hold,
                "seconds": s.seconds,
                "tried": s.tried(),
                "best": s.best(),
                "seed": s.seed.as_ref().map(|f| f.score),
                "top": s.top.len(),
                "tally": s.tally.len(),
                "gains": s.tally.iter().map(|t| t.gain_text()).collect::<Vec<_>>(),
                "retry": s.retry.len(),
                "trouble": s.trouble,
                // The slots the best find lights on its inventory (laid
                // out without the build's gear: the slots its items go
                // in), for the harness to see the inventory is there.
                "top_slots": s.top.first().map(|f| {
                    pricer_core::inventory::slots(None, &f.moves)
                        .iter()
                        .filter(|x| x.move_at.is_some())
                        .map(|x| x.place.slot)
                        .collect::<Vec<_>>()
                }),
                "trees": s.workers.values().map(|w| w.trees().map(|t| t.0)).collect::<Vec<_>>(),
                "step": s.step(),
                "takes_focus": s.takes_focus,
                "focus": s.focus,
                "foci": s.foci,
                "doing": s.workers.values().map(|w| w.doing().to_owned()).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "starting": self.starting.is_some(),
            "problem": self.problem,
            "while_playing": self.while_playing,
            "put_in": self.put_in,
            "sending": self.sending.is_some(),
            "sent": self.sent.as_ref().and_then(|(_, r)| r.as_ref().ok()),
            "send_error": self.sent.as_ref().and_then(|(_, r)| r.as_ref().err()),
            // Searches asked to stop and not yet ended (their Stop greyed
            // out): the harness sees its Stop click was taken.
            "stopping": self.stopping.len(),
            "focusing": self.focusing.len(),
            "clearing": self.clearing.len(),
            // The question open, if any. Cancel changes nothing else, and
            // the harness takes a click on a button that then goes as done
            // only when the state moved: without this it pressed Cancel
            // again at times and found it gone.
            "confirm": self.confirm.as_ref().map(|c| match c {
                Confirm::Clear(_) => "clear",
                Confirm::StartOver(_) => "start over",
                Confirm::ClearAll => "clear all",
            }),
        })
    }
}

/// What stands above the rest whatever the window shows: a strip for each
/// long search running (it runs for days beside whatever else is done
/// here, so its best and its Stop are always in reach), one being started,
/// and why the last one asked for didn't start or stop.
pub(super) fn strips(ui: &mut Ui, o: &mut Optimizer) {
    if let Some(e) = &o.long.problem {
        ui.colored_label(BAD, e);
    }
    let now = crate::long_search::now();
    let states: Vec<(PathBuf, LongState)> = o
        .long
        .states
        .iter()
        .filter(|(_, s)| s.alive(now))
        .cloned()
        .collect();
    if o.long.starting.is_some() {
        card(ui, ON_FILL, ON_EDGE, |ui| {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Starting the long search...");
            });
        });
    }
    let shown = o.shown().long.map(|(file, _)| file);
    for (file, state) in &states {
        // Its finds are what's listed (the set-up isn't over them).
        let on_show = shown.as_ref() == Some(file) && !o.setup_open();
        strip(ui, o, file, state, now, on_show);
    }
}

fn strip(ui: &mut Ui, o: &mut Optimizer, file: &Path, state: &LongState, now: u64, on_show: bool) {
    let clearing = o.long.clearing.iter().any(|p| p == file);
    let stopping = clearing || o.long.stopping.iter().any(|p| p == file);
    card(ui, ON_FILL, ON_EDGE, |ui| {
        ui.horizontal_wrapped(|ui| {
            if !stopping {
                ui.spinner();
            }
            let (text, colour) = status_line(state, now, stopping, clearing);
            ui.label(RichText::new("Long search").strong());
            ui.label(RichText::new(text).color(colour));
            ui.label(RichText::new(clock(state.seconds as u64)).color(MUTED))
                .on_hover_text("The time it has searched, pauses left out");
            best_line(ui, state);
            if !on_show && ui.button("Show its finds").clicked() {
                o.show(View::Long(file.to_owned()));
            }
            pause_button(ui, o, file, state, stopping);
            if ui
                .add_enabled(!stopping, egui::Button::new("Stop"))
                .on_hover_text("It keeps what it found, and goes on from here when started again")
                .clicked()
            {
                match crate::long_search::ask_stop(file) {
                    Ok(()) => o.long.stopping.push(file.to_owned()),
                    Err(e) => o.long.problem = Some(format!("couldn't ask it to stop: {e:#}")),
                }
            }
        });
        // Which one: with its own finds on show, the set-up line under it
        // says so.
        if !on_show {
            name_line(ui, state);
            // Two running can be of one goal and skill.
            small_setup(ui, state);
        }
        if let Some(text) = &state.trouble {
            ui.colored_label(PRICE, text);
        }
        if !stopping {
            step_lines(ui, o, file, state, now);
        }
    });
}

/// Pause, or Resume for one paused by it (Ches asked, 2026-12-26). Not for
/// a search an older version started, which wouldn't take it up; nor
/// Resume for one the game paused: that one goes on by itself.
fn pause_button(ui: &mut Ui, o: &mut Optimizer, file: &Path, state: &LongState, stopping: bool) {
    if !state.takes_pause {
        return;
    }
    let asked = o.long.pausing.iter().any(|(p, _)| p == file);
    let (label, hover) = if state.on_hold {
        ("Resume", "Go on searching")
    } else {
        (
            "Pause",
            "Hold it here until you press Resume. It keeps its memory: Stop gives that back too",
        )
    };
    let button = ui
        .add_enabled(!stopping && !asked, egui::Button::new(label))
        .on_hover_text(hover)
        .on_disabled_hover_text("It does so at its next step");
    if button.clicked() {
        let done = if state.on_hold {
            crate::long_search::resume(file)
        } else {
            crate::long_search::ask_pause(file)
        };
        match done {
            Ok(()) => o.long.pausing.push((file.to_owned(), !state.on_hold)),
            Err(e) => {
                o.long.problem = Some(format!(
                    "couldn't ask it to {}: {e:#}",
                    label.to_lowercase()
                ))
            }
        }
    }
}

/// The step a running search is on, the buttons to keep it to one kind of
/// change, and what came of that. None of it for a search an older version
/// started: it says no step and takes no focus until it's stopped and
/// continued, so it gets what its worker says it's doing and how to have
/// the buttons.
fn step_lines(ui: &mut Ui, o: &mut Optimizer, file: &Path, state: &LongState, now: u64) {
    if !state.takes_focus {
        ui.label(
            RichText::new(
                "Started by an older version: Stop and Continue it once to choose what it \
                 works on.",
            )
            .small()
            .color(MUTED),
        );
        return;
    }
    let focus = state.focus.as_deref().and_then(steps::Group::from_name);
    let all = steps::long_steps(&state.ask);
    let line = match (focus, state.step()) {
        // The set-up's own steps don't count under a focus: it's the kind
        // that's named, then what of it is being tried.
        (Some(g), Some(step)) if step != g.name() => {
            format!("Only {}: {}", g.label().to_lowercase(), steps::label(step))
        }
        (Some(g), _) => format!("Only {}", g.label().to_lowercase()),
        (None, Some(step)) => steps::line(&all, step),
        (None, None) => "Starting...".to_owned(),
    };
    ui.label(RichText::new(line).size(16.0).strong())
        .on_hover_ui(|ui| {
            ui.label("Its steps, with Auto:");
            for (i, step) in all.iter().enumerate() {
                ui.label(format!("{}. {}", i + 1, steps::label(step)));
            }
        });
    let words = |g: steps::Group| {
        state.foci.get(g.name()).map(|note| {
            let last = note.last.map(|at| ago(at, now));
            let over = if note.over {
                "; ran out of things to try"
            } else {
                ""
            };
            format!("{}{over}", steps::gain_words(note.gain(), last))
        })
    };
    let asked = o
        .long
        .focusing
        .iter()
        .find(|(p, _)| p == file)
        .map(|(_, g)| *g);
    let pressed = super::focus_row(ui, &state.ask, focus, asked, true, |g| {
        let mut tip = format!(
            "Only {} from here on, starting from the best build found so far{}",
            g.label().to_lowercase(),
            if g.endless(&state.ask) {
                ", until you press another"
            } else {
                ". It runs out of things to try in minutes, then goes back to Auto"
            }
        );
        if let Some(words) = words(g) {
            tip += &format!("\n\nLast time: {words}");
        }
        tip
    });
    if let Some(to) = pressed {
        match crate::long_search::ask_focus(file, to) {
            Ok(()) => {
                o.long.focusing.retain(|(p, _)| p != file);
                o.long.focusing.push((file.to_owned(), to));
            }
            Err(e) => o.long.problem = Some(format!("couldn't ask it to switch: {e:#}")),
        }
    }
    let note = match focus {
        Some(g) => words(g),
        // Said, not only on hover: it's why the light went back to Auto.
        None => {
            let over: Vec<&str> = steps::Group::ALL
                .into_iter()
                .filter(|g| state.foci.get(g.name()).is_some_and(|n| n.over))
                .map(steps::Group::label)
                .collect();
            (!over.is_empty())
                .then(|| format!("Nothing left to try on its own: {}", over.join(", ")))
        }
    };
    if let Some(note) = note {
        ui.label(RichText::new(note).small().color(MUTED));
    }
}

/// "best +30.7% Poison DPS · +29.4% EHP", as its row in the list says.
fn best_line(ui: &mut Ui, state: &LongState) {
    let sides = pricer_core::build_compare::best_sides(state);
    if sides.is_empty() {
        // Found before the numbers were kept: the score is all there is.
        let best = state.best().or(state.seed.as_ref().map(|s| s.score));
        if let Some(gain) = best.and_then(|b| state.gain_text(b)) {
            ui.label(RichText::new(format!("best {gain} score")).color(RISING));
        }
        return;
    }
    ui.label("best");
    super::side_labels(ui, &sides, None);
}

/// A search's goal as the set-up says it: "DPS 75%, EHP 25%". The search
/// names the goal for itself, and calls the skill's damage "damage", so
/// one set-up read as two depending on which button started it (seen on the
/// PC, 2026-12-24).
fn goal_words(state: &LongState) -> String {
    if state.ask.goal == "damage" {
        state.goal_label.replacen("damage", "DPS", 1)
    } else {
        state.goal_label.clone()
    }
}

/// A search's goal and skill (two of one goal can differ by the skill
/// alone).
fn name_line(ui: &mut Ui, state: &LongState) {
    ui.horizontal_wrapped(|ui| {
        ui.label(goal_words(state));
        if let Some(skill) = &state.ask.skill {
            super::super::gem_icons::skill_label(ui, skill, format!("for {skill}"));
        }
    });
}

/// What a search changes and its budgets, in small print.
fn small_setup(ui: &mut Ui, state: &LongState) {
    let words = setup_line(&state.ask);
    ui.label(
        RichText::new(words[..1].to_uppercase() + &words[1..])
            .small()
            .color(MUTED),
    );
}

/// "Find N is in your plan", until that plan is saved or dropped.
pub(super) fn find_in_plan_line(ui: &mut Ui, o: &Optimizer) {
    if let Some(done) = &o.long.put_in {
        ui.label(RichText::new(done).color(RISING));
    }
}

/// Whether a search is the one the set-up, as it is now, would go on with.
pub(super) fn is_this_setup(o: &Optimizer, file: &Path, state: &LongState) -> bool {
    match (&o.long.cache_dir, &o.build_now) {
        (Some(cache), Some(build)) => {
            crate::long_search::is_search(file, &state.ask, cache, build, &o.request())
        }
        _ => false,
    }
}

/// A search's set-up in words, for the folded line.
pub(super) fn setup_words(state: &LongState) -> SetupWords {
    let whose = match (&state.ask.skill, &state.ask.rotation) {
        (Some(skill), _) => format!("for {skill} · "),
        // Its fight's length too: two searches of one rotation differ by it.
        (None, Some(r)) => match r.fight_given() {
            Some(s) => format!("for \"{}\" in a {s:.0} s fight · ", r.shown_name()),
            None => format!("for \"{}\" · ", r.shown_name()),
        },
        (None, None) => String::new(),
    };
    SetupWords {
        goal: goal_words(state),
        skill: state.ask.skill.clone(),
        rest: format!("{whose}{}", setup_line(&state.ask)),
    }
}

/// "Keep searching while I play". Not part of the set-up: it's how the PC
/// is shared, for every long search, so it's a config key and a running
/// search takes it too.
pub(super) fn while_playing(ui: &mut Ui, o: &mut Optimizer) {
    let mut playing = o.long.while_playing;
    if ui
        .checkbox(&mut playing, "Keep searching while I play")
        .on_hover_text(
            "Off: long searches pause while the game is in front, and go on when you switch \
             away. On: they keep going, using up to half your processor at a lower priority \
             than the game. If the game stutters, untick it: a running search pauses within \
             about half a minute",
        )
        .changed()
    {
        o.long.set_while_playing = Some(playing);
    }
}

/// "Search whole passive trees": part of the set-up, but only a long
/// search has it, so it shows with "Keep searching" picked. Greyed out where it could do nothing, saying why.
pub(super) fn whole_trees(ui: &mut Ui, o: &mut Optimizer) {
    let moves_passives = o.ask.passives && (o.ask.points > 0 || o.ask.respec > 0);
    ui.add_enabled(
        moves_passives,
        egui::Checkbox::new(&mut o.ask.deep_passives, "Search whole passive trees"),
    )
    .on_hover_text(
        "Compares thousands of whole trees instead of adding one passive at a time: it can give \
         up a branch for a better one further away, and finds passives that only pay off \
         together. It keeps to the points and refunds set in Rules, and never refunds a passive \
         you always want. Takes some minutes to an hour before the uniques start",
    )
    .on_disabled_hover_text("Tick Passives, with points to spend or refunds allowed in Rules");
}

/// The set-up's button with "Keep searching" picked. A set-up searched
/// before goes on with its own search, and the button says so.
pub(super) fn start_button(ui: &mut Ui, o: &mut Optimizer, unsaved: bool) {
    let now = crate::long_search::now();
    let kept = o.long.find(|f, s| is_this_setup(o, f, s));
    let runs = kept.as_ref().is_some_and(|(_, s)| s.alive(now));
    let why = if o.long.starting.is_some() {
        Some("A long search is starting")
    } else if unsaved {
        Some("Save or drop your plan first: a long search works on the build as saved")
    } else if runs {
        Some("This set-up's long search is running")
    } else {
        super::not_ready(o)
    };
    let (label, hover) = if kept.is_some() {
        (
            "Continue searching",
            "This set-up was searched before: it goes on from where it was",
        )
    } else {
        (
            "Start searching",
            "Each set-up is a search of its own, kept beside the others",
        )
    };
    if ui
        .add_enabled(why.is_none(), super::gold_button(label))
        .on_hover_text(hover)
        .on_disabled_hover_text(why.unwrap_or_default())
        .clicked()
    {
        let ask = o.request();
        o.start_long(ask);
    }
}

/// "Clear all": every long search of this build (those shown here), for a
/// clean start without clearing each set-up's in turn.
fn clear_all(ui: &mut Ui, o: &mut Optimizer, states: &[(PathBuf, LongState)]) {
    if o.long.confirm == Some(Confirm::ClearAll) {
        let ask = format!(
            "Clear all {} long searches of this build and everything they found? Any still \
             running are stopped first. This can't be undone.",
            states.len()
        );
        match yes_or_keep(ui, &ask, "Yes, clear all") {
            Some(true) => {
                o.long.confirm = None;
                o.long.problem = None;
                for (file, _) in states {
                    o.long.clear(file);
                }
            }
            Some(false) => o.long.confirm = None,
            None => {}
        }
    } else if ui
        .button("Clear all")
        .on_hover_text("Forget every long search of this build, to start fresh")
        .clicked()
    {
        o.long.confirm = Some(Confirm::ClearAll);
    }
}

/// A question with its yes and its way out. None: not answered yet.
fn yes_or_keep(ui: &mut Ui, question: &str, yes: &str) -> Option<bool> {
    let mut answer = None;
    ui.colored_label(PRICE, question);
    ui.horizontal_wrapped(|ui| {
        if ui.button(RichText::new(yes).strong()).clicked() {
            answer = Some(true);
        }
        if ui.button("Cancel").clicked() {
            answer = Some(false);
        }
    });
    answer
}

/// Where a search stands: running, after the strip's "Long search"; ended,
/// a sentence of its own.
fn status_line(
    state: &LongState,
    now: u64,
    stopping: bool,
    clearing: bool,
) -> (String, egui::Color32) {
    if state.alive(now) {
        if clearing {
            return ("stopping, then clearing...".into(), PRICE);
        }
        if stopping {
            return ("stopping...".into(), PRICE);
        }
        return match state.status {
            Status::Paused if state.on_hold => ("paused".into(), PRICE),
            Status::Paused => ("paused while the game is in front".into(), PRICE),
            // The line under it says what for.
            _ if state.trouble.is_some() => ("held up".into(), PRICE),
            _ => ("running".into(), RISING),
        };
    }
    match state.status {
        Status::Failed => (
            // (In plain words also for one kept by an older version, which
            // kept everything Path of Building had printed.)
            format!(
                "Stopped by a problem: {}. Continue goes on from where it was",
                crate::pob_calc::stopped::in_plain_words(
                    state.error.as_deref().unwrap_or("no reason was given")
                )
            ),
            BAD,
        ),
        Status::Stopped => (format!("Stopped {}", ago(state.heartbeat, now)), MUTED),
        // Running, as the file says, but not heard from: its program ended
        // (closed, the PC restarted).
        _ => (
            format!("Not running (last heard {})", ago(state.heartbeat, now)),
            MUTED,
        ),
    }
}

/// What can be done with a search: Continue and Start over (a running one
/// would have to end before its set-up could start again, so only a stopped
/// one's), Clear, and the question a press asks first.
fn actions(ui: &mut Ui, o: &mut Optimizer, file: &Path, state: &LongState, unsaved: bool) {
    let alive = state.alive(crate::long_search::now());
    let clearing = o.long.clearing.iter().any(|p| p == file);
    ui.horizontal_wrapped(|ui| {
        if !alive
            && ui
                .add_enabled(
                    !unsaved && o.long.starting.is_none(),
                    egui::Button::new(RichText::new("Continue").strong()),
                )
                .on_hover_text("Start it again with its own set-up, from where it was")
                .on_disabled_hover_text(HELD)
                .clicked()
        {
            o.start_long(state.ask.clone());
        }
        if !alive
            && ui
                .add_enabled(
                    !unsaved && o.long.starting.is_none(),
                    egui::Button::new("Start over"),
                )
                .on_hover_text(
                    "Forget what it found and search again from nothing, with this search's \
                         own set-up",
                )
                .on_disabled_hover_text(HELD)
                .clicked()
        {
            o.long.confirm = Some(Confirm::StartOver(file.to_owned()));
        }
        if ui
            .add_enabled(!clearing, egui::Button::new("Clear"))
            .on_hover_text(if alive {
                "Stop it and forget this search and everything it found"
            } else {
                "Forget this search and everything it found"
            })
            .clicked()
        {
            o.long.confirm = Some(Confirm::Clear(file.to_owned()));
        }
    });
    // Under the buttons of the search it's about. "Start over" can only
    // be waiting on a stopped search: one that runs again meanwhile
    // (Continue, or the command line) drops the question.
    match o.long.confirm.clone() {
        Some(Confirm::Clear(f)) if f == file => {
            let ask = if alive {
                "Stop this search and clear everything it found? This can't be undone."
            } else {
                "Clear this search and everything it found? This can't be undone."
            };
            if let Some(yes) = yes_or_keep(ui, ask, "Yes, clear it") {
                o.long.confirm = None;
                if yes {
                    o.long.problem = None;
                    o.long.clear(file);
                }
            }
        }
        Some(Confirm::StartOver(f)) if f == file && (alive || unsaved) => {
            o.long.confirm = None;
        }
        Some(Confirm::StartOver(f)) if f == file => {
            let ask = "Clear everything this search found and start it again from nothing? \
                       This can't be undone.";
            if let Some(yes) = yes_or_keep(ui, ask, "Yes, start over") {
                o.long.confirm = None;
                if yes {
                    o.long.problem = None;
                    // Started only once it's gone: with the file still
                    // there it would go on from the old finds.
                    if o.long.clear(file) {
                        o.start_long(state.ask.clone());
                    }
                }
            }
        }
        _ => {}
    }
}

/// The time searched, in the small print.
fn searched_line(ui: &mut Ui, state: &LongState) {
    ui.label(
        RichText::new(format!(
            "Searched {} · {} calculations · started {}",
            clock(state.seconds as u64),
            pricer_core::pob::thousands(state.tried() as f64),
            ago(state.started, crate::long_search::now())
        ))
        .small()
        .color(MUTED),
    );
}

/// The search shown, when it isn't running: how it ended, and its buttons.
/// (Running, its strip has them.)
pub(super) fn stopped_card(
    ui: &mut Ui,
    o: &mut Optimizer,
    file: &Path,
    state: &LongState,
    unsaved: bool,
) {
    let now = crate::long_search::now();
    if state.alive(now) || o.long.starting.is_some() {
        return;
    }
    card(ui, CARD_FILL, edge(ui), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Long search").strong());
            let (text, colour) = status_line(state, now, false, false);
            ui.label(RichText::new(text).color(colour));
        });
        searched_line(ui, state);
        actions(ui, o, file, state, unsaved);
    });
}

/// What holds for the whole list of a search's finds, said above it: the
/// build changed since, what's still to come, and why "Put in plan" is off
/// (returned, for the buttons' hover).
pub(super) fn list_notes(
    ui: &mut Ui,
    o: &Optimizer,
    state: &LongState,
    unsaved: bool,
    quick: bool,
) -> Option<String> {
    let alive = state.alive(crate::long_search::now());
    let older_build = o.long.outdated(state);
    if older_build {
        // A running search follows the build by itself (once it's stayed
        // the same a while: see long_search::SETTLE); a stopped one moves
        // to it when continued.
        ui.colored_label(
            BAD,
            if alive {
                "The build changed since these were found: the search moves to it by itself once \
                 it has stayed the same for a few minutes, and tries them again on it."
            } else {
                "The build changed since these were found: they're tried again on it when the \
                 search starts again (Continue)."
            },
        );
    }
    if state.seed.is_none() && !quick {
        ui.label(RichText::new("The quick answer isn't worked out yet.").color(MUTED));
    }
    if !state.retry.is_empty() {
        ui.label(
            RichText::new(format!(
                "{} from before your build changed still to be tried again{}",
                match state.retry.len() {
                    1 => "1 find".to_owned(),
                    n => format!("{n} finds"),
                },
                if alive { "." } else { " (Continue)." }
            ))
            .color(MUTED),
        );
    }
    if state.top.is_empty() {
        // Not "nothing found": the quick answer may be a great deal better
        // than the build, and the finds before it are in the list.
        ui.label(
            RichText::new(if state.seed.is_some() {
                "Nothing better than the quick answer yet."
            } else {
                "Nothing found yet."
            })
            .color(MUTED),
        );
        state.seed.as_ref()?;
    }
    // Said, not only on the greyed button's hover: Ches couldn't tell why
    // it was off (2026-12-24).
    let why = if older_build {
        "your build changed since these were found"
    } else if unsaved {
        "save or drop the plan you have open first"
    } else {
        return None;
    };
    ui.label(
        RichText::new(format!(
            "\"Put in plan\" is off: {why}. You can still send a find to the game{}.",
            if older_build {
                " (only its passives)"
            } else {
                ""
            }
        ))
        .color(MUTED),
    );
    Some(why[..1].to_uppercase() + &why[1..])
}

/// Under the list, folded: what a running search is at, and each time it
/// beat its best. Out of the way because the list is what's read; there
/// because a search left for days is only trusted if it can be seen to move.
pub(super) fn details(
    ui: &mut Ui,
    o: &mut Optimizer,
    file: &Path,
    state: &LongState,
    unsaved: bool,
) {
    let now = crate::long_search::now();
    if state.alive(now) {
        egui::CollapsingHeader::new("What it is doing now")
            .id_salt(("long-doing", file))
            .show(ui, |ui| {
                for (w, s) in &state.workers {
                    let progress = s
                        .progress()
                        .map(|(done, total)| {
                            format!(
                                ": {} of {}",
                                pricer_core::pob::thousands(done as f64),
                                pricer_core::pob::thousands(total as f64)
                            )
                        })
                        .unwrap_or_default();
                    ui.label(
                        RichText::new(format!(
                            "Worker {}: {}{progress}{}",
                            w + 1,
                            stage_label(s.doing()),
                            trees_text(s)
                        ))
                        .small()
                        .color(MUTED),
                    );
                }
                searched_line(ui, state);
                actions(ui, o, file, state, unsaved);
            });
    }
    if state.tally.is_empty() {
        return;
    }
    egui::CollapsingHeader::new(format!("Each new best ({})", state.tally.len()))
        .id_salt(("long-tally", file))
        .show(ui, |ui| {
            // One short line per new best (when, how good, how it was
            // found); its items on hover. They were written out on the
            // line, which made the list a wall of item names (Ches,
            // 2026-12-21: keep screens simple to read without losing
            // anything). The best ones are in the list above.
            for t in state.tally.iter().rev() {
                let text = match &t.note {
                    Some(note) => format!("{} · {note}", ago(t.at, now)),
                    None => format!(
                        "{} · {}{} · {}",
                        ago(t.at, now),
                        pricer_core::pob::thousands(t.score),
                        // Of the score, said: a bare "+28%" read as DPS
                        // (Ches, 2026-12-24). A new best keeps no more.
                        t.gain_text()
                            .map(|g| format!(" ({g} score)"))
                            .unwrap_or_default(),
                        stage_label(&t.stage),
                    ),
                };
                let line = ui.label(RichText::new(text).small());
                if !t.items.is_empty() {
                    line.on_hover_text(t.items.join("\n"));
                }
            }
        });
}

/// The build's other long searches (each set-up is one, kept beside the
/// others), folded: `but` is the one shown. Running ones are here too, as
/// their strip only stops them.
pub(super) fn others(ui: &mut Ui, o: &mut Optimizer, but: Option<&Path>, unsaved: bool) {
    let all = o.long.states.clone();
    let list: Vec<&(PathBuf, LongState)> = all
        .iter()
        .filter(|(file, _)| Some(file.as_path()) != but)
        .collect();
    if list.is_empty() {
        return;
    }
    let now = crate::long_search::now();
    ui.add_space(4.0);
    egui::CollapsingHeader::new(format!("Other long searches ({})", list.len()))
        // (Not by the count: clearing one would fold the rest away.)
        .id_salt("long-others")
        .show(ui, |ui| {
            for (file, state) in list {
                card(ui, CARD_FILL, edge(ui), |ui| {
                    name_line(ui, state);
                    ui.horizontal_wrapped(|ui| {
                        let clearing = o.long.clearing.contains(file);
                        let stopping = clearing || o.long.stopping.contains(file);
                        let (text, colour) = status_line(state, now, stopping, clearing);
                        ui.label(
                            RichText::new(text[..1].to_uppercase() + &text[1..]).color(colour),
                        );
                        best_line(ui, state);
                        if ui.button("Show its finds").clicked() {
                            o.show(View::Long(file.clone()));
                        }
                    });
                    small_setup(ui, state);
                    actions(ui, o, file, state, unsaved);
                });
                ui.add_space(4.0);
            }
            // With one search its own Clear is enough.
            if all.len() > 1 {
                clear_all(ui, o, &all);
            }
        });
}

/// Why a stopped search's Continue and Start over are off.
const HELD: &str = "Save or drop your plan first (the long search works on the build as saved), or \
                    wait for the search now starting";

/// What a search's set-up was, in one line: each long search is one
/// set-up, so two of the same goal are told apart by it.
fn setup_line(ask: &OptimizeRequest) -> String {
    let kinds: Vec<&str> = [
        (ask.gems, "gems"),
        (ask.items, "uniques"),
        // The rares' source is part of the set-up (two searches differ by
        // it alone), so the line names it.
        (
            ask.rares,
            match ask.rares_from {
                pricer_core::optimize::RareSource::Craft => "crafted rares",
                pricer_core::optimize::RareSource::Trade => "bought rares",
            },
        ),
        (ask.jewels, "jewels"),
        (ask.flasks, "flasks"),
        (ask.anoints, "anoints"),
        (ask.socketables, "socketables"),
        (
            ask.passives,
            if ask.deep_passives {
                "passives (whole trees)"
            } else {
                "passives"
            },
        ),
    ]
    .into_iter()
    .filter_map(|(on, k)| on.then_some(k))
    .collect();
    let budgets = if ask.slot_budgets.is_empty() && ask.budget <= 0.0 {
        "any price".to_owned()
    } else {
        // One budget for most slots ("Up to this each") is said once: it
        // was written out for each of 16 (seen on Ches's PC, 2026-12-24).
        let mut by_budget: Vec<(f64, Vec<&str>)> = Vec::new();
        for (slot, v) in &ask.slot_budgets {
            match by_budget.iter_mut().find(|(b, _)| b == v) {
                Some((_, slots)) => slots.push(slot),
                None => by_budget.push((*v, vec![slot])),
            }
        }
        let mut b: Vec<String> = by_budget
            .iter()
            .map(|(v, slots)| {
                let v = pricer_core::pob::thousands(*v);
                if slots.len() > 3 {
                    format!("{v} each for {} slots", slots.len())
                } else {
                    format!("{} {v}", slots.join(", "))
                }
            })
            .collect();
        if ask.budget > 0.0 {
            b.push(format!(
                "others {}",
                pricer_core::pob::thousands(ask.budget)
            ));
        }
        b.join(", ")
    };
    // The weapon slots' kinds (slot_kinds), as set.
    let held: String = ask
        .slot_kinds
        .iter()
        .map(|(slot, k)| format!("; {slot}: {}", k.join(" or ")))
        .collect();
    // Slots left alone: two set-ups can differ by them alone.
    let alone = if ask.skip_slots.is_empty() {
        String::new()
    } else {
        format!("; leaves alone {}", ask.skip_slots.join(", "))
    };
    format!(
        "changes {}; budgets: {budgets}{held}{alone}",
        kinds.join(", ")
    )
}

/// A find as a row of the list: its head, and when open all of it. True
/// when its Open or Close was pressed.
#[allow(clippy::too_many_arguments)]
pub(super) fn find_card(
    ui: &mut Ui,
    o: &mut Optimizer,
    file: &Path,
    state: &LongState,
    id: &FindId,
    at: usize,
    open: bool,
    hold: Option<&str>,
) -> bool {
    let Some(find) = state
        .top
        .iter()
        .chain(&state.seed)
        .find(|f| find_id(file, f) == *id)
    else {
        return false;
    };
    let sides = pricer_core::build_compare::find_sides(state, find);
    let when = ago(find.found_at, crate::long_search::now());
    let head = Head {
        gain: state.gain_text(find.score),
        sides,
        lowers: o.compare.lowers(&super::compare::Of::Find(id.clone())),
        how: if find.stage == "seed" {
            format!("Quick answer · {when}")
        } else {
            format!("Found {when} · {}", stage_label(&find.stage))
        },
    };
    let pressed = row_head(ui, at + 1, &head, open, |ui| gain_tip(ui, state, find));
    if open {
        find_body(ui, o, file, state, at, find, hold);
    }
    pressed
}

/// What came of sending a find to the in-game planner.
fn sent_lines(ui: &mut Ui, result: &Result<String, String>) {
    match result {
        Ok(line) => {
            ui.label(RichText::new(line).color(RISING));
            ui.label(
                RichText::new(
                    "In game, open your passive tree and pick it under Build Planner (top left).",
                )
                .color(MUTED),
            );
        }
        Err(e) => {
            ui.colored_label(BAD, format!("Not sent to the in-game planner: {e}"));
        }
    }
}

/// The same, over the list, for a find no longer on it. A running search
/// can push the find off its best ten in the moment it takes to send, and
/// the answer, which shows in the find's own row, was then never seen: the
/// button looked as if it had done nothing (the `optimizer_long` harness
/// script on GitHub, 2026-12-24).
pub(super) fn sent_find_gone(ui: &mut Ui, o: &Optimizer, file: &Path, rows: &[RowId]) {
    if let Some(result) = o.long.sent_and_gone(file, rows) {
        sent_lines(ui, result);
        ui.label(
            RichText::new("Better builds have since pushed the one you sent off this list.")
                .color(MUTED),
        );
    }
}

fn find_body(
    ui: &mut Ui,
    o: &mut Optimizer,
    file: &Path,
    state: &LongState,
    at: usize,
    find: &Find,
    hold: Option<&str>,
) {
    let id = find_id(file, find);
    // Worked out only when pressed: it reads the build's file.
    let to_send = |o: &Optimizer| match (&o.long.cache_dir, &o.build_now) {
        (Some(cache), Some(build)) => {
            crate::long_search::find_to_send(cache, build, &state.build_hash, find)
                .map_err(|e| format!("{e:#}"))
        }
        _ => Err("no build yet".to_owned()),
    };
    // Its numbers count gems and gear that won't work until this is made
    // up for: said on the find itself, before the button that takes it.
    let after = find.after.as_ref();
    let short = after.and_then(|n| {
        n.short_text()
            .or_else(|| n.set2.as_ref().and_then(|two| two.short_text()))
    });
    if let Some(short) = short {
        ui.label(
            RichText::new(format!(
                "{short} short: a gem or item stays switched off until you make up for it."
            ))
            .color(PRICE),
        );
    }
    ui.horizontal_wrapped(|ui| {
        let info = find.info();
        let busy = o.editing > 0 || !o.edits.is_empty();
        if ui
            .add_enabled(hold.is_none() && !busy, egui::Button::new("Put in plan"))
            .on_hover_text(format!(
                "Make its {} changes in the build's plan to try it; save or drop the plan after. \
                 The search goes on meanwhile",
                info.moves.len()
            ))
            .on_disabled_hover_text(hold.unwrap_or("Being put in your plan"))
            .clicked()
        {
            o.edits
                .extend(info.changes().into_iter().map(TraderAsk::Edit));
            o.failed = None;
            o.long.plan_seen = false;
            o.long.put_in = Some(format!(
                "Find {} is in your plan: the other windows show the build with it. Save or drop \
                 the plan at the top.",
                at + 1
            ));
        }
        if !find.tree_alloc.is_empty()
            && ui
                .button("Show on tree")
                .on_hover_text(
                    "Open the passive tree with this find's passives; your build stays as it is",
                )
                .clicked()
        {
            o.show_tree = Some(super::super::tree::Preview {
                alloc: find.tree_alloc.iter().copied().collect(),
                what: format!("long search find {} ({})", at + 1, goal_words(state)),
                fitted: false,
                send: to_send(o),
            });
        }
        // Straight to the game in one press (Ches, 2026-12-24: put in the
        // plan, shown on the tree, then sent was too many steps). The plan
        // isn't touched, so it works whatever is open, and several finds
        // can be looked at in game without dropping a plan between them.
        let sending = o.long.sending.is_some();
        if ui
            .add_enabled(!sending, egui::Button::new("Send to in-game planner"))
            .on_hover_text(
                "Put your build with this find on the game's own Build Planner list as \
                 \"<build> (optimizer)\". Your build and its plan stay as they are. Sending \
                 another replaces it; Notes and share (in My character) can clear it",
            )
            .on_disabled_hover_text(
                "Being sent, once Path of Building is done with what it's working on",
            )
            .clicked()
        {
            match to_send(o) {
                Ok(result) => {
                    let ask = o.ask(TraderAsk::PlannerBuild(Box::new(result)));
                    o.long.sending = Some((ask, id.clone()));
                    o.long.sent = None;
                }
                Err(e) => o.long.sent = Some((id.clone(), Err(e))),
            }
        }
        if o.long.sending.as_ref().is_some_and(|(_, f)| *f == id) {
            ui.spinner();
        }
        let of = super::compare::Of::Find(id.clone());
        if super::compare::button(ui, o, &of, true) {
            let ask = to_send(o).map(|result| crate::pob_calc::CompareAsk {
                result,
                skill: state.ask.skill.clone(),
                second: state.ask.weapon_sets.as_ref().map(|w| w.skill.clone()),
            });
            o.compare.toggle(of.clone(), ask);
        }
        if super::buys::button(ui, o, &of, true) {
            let ask = to_send(o).and_then(|result| {
                // Then only its passives are left to send: nothing to buy.
                if result.note.is_some() {
                    return Err("your build changed since this was found".to_owned());
                }
                Ok(crate::pob_calc::NextBuysAsk::new(
                    result.xml,
                    pricer_core::next_buys::buys(
                        &find.info(),
                        &Default::default(),
                        true,
                        o.priced_ok(),
                    ),
                    &state.ask,
                    state.ask.skill.clone(),
                ))
            });
            o.buying.toggle(of, ask);
        }
    });
    if let Some((f, result)) = &o.long.sent
        && *f == id
    {
        sent_lines(ui, result);
    }
    let of = super::compare::Of::Find(id);
    if o.compare.is_open(&of) {
        let score = pricer_core::build_compare::score_words(&state.goal_label, &state.ask);
        super::compare::show(ui, o, &of, Some(&score));
    }
    // The find laid out as the optimizer's own results are: the game's
    // inventory with what the find wears lit green (hover a slot to
    // compare with what's worn now), beside the rest of its changes.
    // Ches (2026-12-21): a line of item names per find was "kind of hard
    // to read"; he asked for "the same inventory view as in the normal
    // optimizer" on each result. What's worn is the build as it is now
    // (o.gear): the slots a find leaves alone show today's items, and a
    // find of an older build is marked as such above.
    let slots = pricer_core::inventory::slots(o.gear.as_ref(), &find.moves);
    let shows_items = slots.iter().any(|s| s.move_at.is_some());
    let priced = o.priced_ok().cloned();
    super::buys::show(
        ui,
        o,
        &super::buys::Bought {
            of: &of,
            moves: &find.moves,
            ask: Some(&state.ask),
            label: &state.goal_label,
            slots: &slots,
            priced: priced.as_ref(),
        },
    );
    // Without the moves' own gains: a move's gain is what it added at
    // the moment the search made it, on top of the changes before it,
    // and a find's moves were polished in another order than the
    // inventory lays them out. On the slots they read as each item's
    // share of the find's "+41.9%" and didn't add up to it (+129.5% on a
    // weapon, -7.1% in red on a helmet the find picked: seen on Ches's
    // build, 2026-12-21), so here the find's total says it alone.
    let moves: Vec<pricer_core::optimize::Move> = find
        .moves
        .iter()
        .cloned()
        .map(|mut m| {
            m.gain.clear();
            m
        })
        .collect();
    // Side by side whenever a smaller inventory and a readable column of
    // changes both fit: stacked, the inventory took the whole width of
    // the window (its card is about 560 points inside on Ches's PC) and
    // each find became a block a screen tall. So the inventory takes a
    // little over half the room (never more than its full size), the
    // changes the rest; only a window too narrow for both stacks them.
    let (panel_w, _) = pricer_core::inventory::size();
    let full_w = panel_w * super::super::inventory::SCALE;
    let room = ui.available_width();
    let inv_w = (room * INVENTORY_SHARE).min(full_w);
    if shows_items && room - inv_w >= MIN_CHANGES_W {
        ui.horizontal_top(|ui| {
            ui.allocate_ui(egui::vec2(inv_w, 0.0), |ui| {
                ui.set_width(inv_w);
                super::super::inventory::show(ui, &slots, &moves, priced.as_ref());
            });
            ui.add_space(12.0);
            ui.vertical(|ui| find_changes(ui, o, find, &slots, at));
        });
    } else {
        if shows_items {
            ui.vertical_centered(|ui| {
                super::super::inventory::show(ui, &slots, &moves, priced.as_ref());
            });
        }
        find_changes(ui, o, find, &slots, at);
    }
}

/// A find's gain, taken apart: what the score is, and the main numbers now
/// and with the find. From what the search keeps, so it's there at once and
/// for finds of any age; "Compare with my build" has the rest.
fn gain_tip(ui: &mut Ui, state: &LongState, find: &Find) {
    use pricer_core::build_compare::{score_words, short_rows};
    ui.set_max_width(460.0);
    if let Some(start) = state.start() {
        let over = state
            .gain_over_answer(find.score)
            .map(|g| format!(" ({g} against the optimizer's own answer)"))
            .unwrap_or_default();
        ui.label(format!(
            "Score {} against {}, your build as it is{over}.",
            pricer_core::pob::thousands(find.score),
            pricer_core::pob::thousands(start),
        ));
    }
    ui.label(RichText::new(score_words(&state.goal_label, &state.ask)).color(MUTED));
    if let (Some(before), Some(after)) = (state.before_of(find), &find.after) {
        ui.add_space(4.0);
        super::compare::rows_table(ui, "gain", &short_rows(&state.goal_label, &before, after));
    }
    ui.label(
        RichText::new("\"Compare with my build\" shows every stat that changes.")
            .small()
            .color(MUTED),
    );
}

/// The share of a find's width its inventory takes beside its changes.
const INVENTORY_SHARE: f32 = 0.55;
/// The least room a find's changes need beside its inventory (a column of
/// short lines: "Allocate Shatter Palm", "Refund Ambush Damage ×4"); with
/// less, the inventory goes above them.
const MIN_CHANGES_W: f32 = 200.0;

/// A find's changes in words, beside its inventory: its items by name
/// (those the inventory can't show too: jewels, slots the build hasn't
/// got), then the rest (gems, passives, runes), with repeats counted once
/// ("Refund Ambush Damage ×4", as the screenshot Ches sent listed the same
/// line four times: Ches's rule, 2026-12-21, every screen as simple to
/// read as it can be without losing anything).
fn find_changes(
    ui: &mut Ui,
    o: &mut Optimizer,
    find: &Find,
    slots: &[pricer_core::inventory::Slot],
    at: usize,
) {
    // The items by name, one a line: the inventory shows their pictures,
    // but a picture alone had to be hovered to be named (seen on the PC,
    // 2026-12-21). Those it can't lay out (jewels, a slot the build
    // hasn't got) are named here as well, so this list is every item.
    let left_over = pricer_core::inventory::not_laid_out(slots, &find.moves);
    let items: Vec<&str> = find
        .moves
        .iter()
        .enumerate()
        // A rune or an anoint on a worn item lights its slot too, but it's
        // one of the other changes below: without the kind it was listed
        // in both places (seen on Ches's PC, 2026-12-23).
        .filter(|(_, m)| matches!(m.kind.as_str(), "item" | "rare" | "jewel" | "flask"))
        .filter(|(i, _)| slots.iter().any(|s| s.move_at == Some(*i)) || left_over.contains(i))
        .map(|(_, m)| m.text.as_str())
        .collect();
    for line in counted(&items) {
        ui.label(RichText::new(line).small());
    }
    let others: Vec<&Move> = find
        .moves
        .iter()
        .filter(|m| !matches!(m.kind.as_str(), "item" | "rare" | "jewel" | "flask"))
        .collect();
    if others.is_empty() {
        if items.is_empty() {
            ui.label(
                RichText::new("No changes: the build as it is.")
                    .small()
                    .color(MUTED),
            );
        }
        return;
    }
    // Rows by their words, as `counted` says them; the moves behind each
    // are kept for its picture and tooltip.
    let mut rows: Vec<(std::borrow::Cow<str>, Vec<&Move>)> = Vec::new();
    for m in &others {
        let words = pricer_core::optimize::words(&find.moves, m);
        match rows.iter_mut().find(|(text, _)| *text == words) {
            Some((_, of)) => of.push(m),
            None => rows.push((words, vec![m])),
        }
    }
    egui::CollapsingHeader::new(
        RichText::new(format!(
            "{} other {}",
            others.len(),
            if others.len() == 1 {
                "change"
            } else {
                "changes"
            }
        ))
        .small(),
    )
    .id_salt(("long-find", at, find.found_at))
    // Open: the gems and passives are half of what a find is, and folded
    // they were missed (seen on the PC, 2026-12-21).
    .default_open(true)
    .show(ui, |ui| {
        for (text, of) in &rows {
            change_row(ui, o, find, text, of);
        }
    });
}

/// The pictures beside a find's other changes: small enough that fifty
/// rows (a whole tree respecced) stay about as tall as their words alone.
const CHANGE_ICON: f32 = 22.0;

/// One of a find's other changes, `of` the moves its words stand for: its
/// picture, its words, and on hover what it does (Ches, 2026-12-24:
/// "draw the passive icons and let you hover over it to see what the
/// passives do"). Gems, anoints and socketables get theirs too, so the
/// words line up down the list.
fn change_row(ui: &mut Ui, o: &mut Optimizer, find: &Find, text: &str, of: &[&Move]) {
    let Some(first) = of.first() else { return };
    let nodes: Vec<u32> = of
        .iter()
        .filter_map(|m| match m.change {
            Change::Alloc { node, .. } | Change::Dealloc { node } => Some(node),
            _ => None,
        })
        .collect();
    let anoint = anointed_passive(first);
    if !nodes.is_empty() || anoint.is_some() {
        o.need_icons();
    }
    let node = nodes.first().copied().or_else(|| {
        let icons = o.icons.as_ref()?;
        icons.notable(anoint?)
    });
    // A socket has no art of its own: the jewel that goes in it (one of the
    // build's own is only named, its text isn't in the find).
    let jewel = super::socket_jewel(&find.moves, first);
    let words = if of.len() > 1 {
        format!("{text} ×{}", of.len())
    } else {
        text.to_owned()
    };
    let r = ui
        .horizontal(|ui| {
            let picture = match (&jewel, &first.change, node, o.icons.as_mut()) {
                (Some(jewel), ..) => super::super::inventory::picture(ui, jewel, CHANGE_ICON),
                (_, _, Some(node), Some(icons)) => icons.show(ui, node, CHANGE_ICON),
                (_, Change::AddGem { name, .. }, ..) => {
                    ui.scope(|ui| super::super::gem_icons::show(ui, name, CHANGE_ICON))
                        .response
                }
                // An item with a rune put in: the item. Its comparison with
                // what's worn is on the inventory beside this list.
                _ => match pricer_core::inventory::move_item(first) {
                    Some(item) if anoint.is_none() => {
                        super::super::inventory::picture(ui, &item, CHANGE_ICON)
                    }
                    _ => {
                        let side = egui::Vec2::splat(CHANGE_ICON);
                        ui.allocate_exact_size(side, egui::Sense::hover()).1
                    }
                },
            };
            // The picture or the words: either is the row to the pointer.
            picture | ui.label(RichText::new(words).small().color(MUTED))
        })
        .inner;
    if !first.tip.is_empty() {
        r.on_hover_ui(|ui| super::gem_tip(ui, first));
    } else if let (Some(node), Some(icons)) = (node, o.icons.as_mut()) {
        // Worked out only while hovered: a find's ways are a walk over its
        // whole tree.
        r.on_hover_ui(|ui| {
            let nodes = if nodes.is_empty() { vec![node] } else { nodes };
            let mut row = tip_row(icons, find, of, nodes);
            row.jewel = jewel;
            icons.tip(ui, &row);
        });
    }
}

/// What a passive row's tooltip tells. A row may stand for several moves
/// ("Poison Damage (+1 on the way) ×2"): their ways are told together.
fn tip_row<'a>(
    icons: &super::super::tree::Icons,
    find: &'a Find,
    of: &[&Move],
    nodes: Vec<u32>,
) -> super::super::tree::Row<'a> {
    let ways = icons.ways(&find.tree_alloc, &find.moves);
    let mut row = super::super::tree::Row {
        nodes,
        chosen: Some(&find.tree_chosen),
        ..Default::default()
    };
    for (m, way) in find.moves.iter().zip(ways) {
        if of.iter().any(|x| std::ptr::eq(*x, m)) {
            row.untold += m.on_the_way().saturating_sub(way.len());
            row.way.extend(way);
        }
    }
    row
}

/// The passive an anoint gives, from its words ("Anoint Solar Amulet with
/// Lethal Toxins (Ire, Guilt, Greed)"): the change itself is the amulet's
/// new text.
fn anointed_passive(m: &Move) -> Option<&str> {
    if m.kind != "anoint" {
        return None;
    }
    let (head, _recipe) = m.text.rsplit_once(" (")?;
    Some(head.rsplit_once(" with ")?.1)
}

/// Lines in their first order, each said once, a repeat counted
/// (`Refund Ambush Damage ×4`): the driver writes one move per passive,
/// and several passives of a build share a name.
fn counted(lines: &[&str]) -> Vec<String> {
    let mut seen: Vec<(&str, usize)> = Vec::new();
    for line in lines {
        match seen.iter_mut().find(|(l, _)| l == line) {
            Some((_, n)) => *n += 1,
            None => seen.push((line, 1)),
        }
    }
    seen.into_iter()
        .map(|(l, n)| {
            if n > 1 {
                format!("{l} ×{n}")
            } else {
                l.to_owned()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// However it was started, a search for damage reads as the set-up does.
    #[test]
    fn a_damage_goal_is_named_as_the_set_up_names_it() {
        let mut state = LongState::new("b.xml".into(), "h".into(), OptimizeRequest::default(), 1);
        state.ask.goal = "damage".into();
        for (kept, shown) in [
            ("damage 75%, EHP 25%", "DPS 75%, EHP 25%"),
            ("DPS 75%, EHP 25%", "DPS 75%, EHP 25%"),
            (
                "EHP only (damage not counted)",
                "EHP only (DPS not counted)",
            ),
        ] {
            state.goal_label = kept.into();
            assert_eq!(goal_words(&state), shown);
        }
        state.ask.goal = "Life".into();
        state.goal_label = "Life".into();
        assert_eq!(goal_words(&state), "Life");
    }

    /// A find just put in the plan isn't "of an older build": the plan
    /// gives the build another hash, not another build.
    #[test]
    fn a_plan_open_doesnt_make_the_finds_old() {
        let state = LongState::new(
            "b.xml".into(),
            "saved".into(),
            OptimizeRequest::default(),
            1,
        );
        let mut page = LongPage {
            hash: Some("saved".into()),
            saved_hash: Some("saved".into()),
            ..Default::default()
        };
        assert!(!page.outdated(&state));
        page.hash = Some("with the plan".into());
        assert!(!page.outdated(&state));
        // Saved: the build is another one.
        page.saved_hash = page.hash.clone();
        assert!(page.outdated(&state));
    }

    /// The card of a search that ran out of memory says that, not what Path
    /// of Building had printed (kept by the version before); one waiting
    /// for memory isn't shown as running.
    #[test]
    fn a_search_short_of_memory_is_said_in_plain_words() {
        let mut s = LongState::new("b".into(), "h".into(), OptimizeRequest::default(), 1);
        s.status = Status::Failed;
        s.error = Some(
            "the helper stopped (exit code: 0xc0000409): Failed to test Belt mod: Has 2 Charm \
             Slot\nmemory allocation of 49152 bytes failed"
                .into(),
        );
        let (text, _) = status_line(&s, 1, false, false);
        assert!(text.contains("ran out of free memory"), "{text}");
        assert!(!text.contains("Belt"), "{text}");
        s.status = Status::Running;
        assert_eq!(status_line(&s, 1, false, false).0, "running");
        s.trouble = Some("Your PC is short of free memory.".into());
        assert_eq!(status_line(&s, 1, false, false).0, "held up");
    }

    #[test]
    fn an_anoints_passive_is_read_from_its_words() {
        let mv = |kind: &str, text: &str| -> Move {
            serde_json::from_value(serde_json::json!({
                "kind": kind, "text": text, "gain": "", "score_after": 1.0,
                "change": {"kind": "dealloc", "node": 1},
            }))
            .unwrap()
        };
        let m = mv(
            "anoint",
            "Anoint Doom with Lethal Toxins (Ire, Guilt, Greed)",
        );
        assert_eq!(anointed_passive(&m), Some("Lethal Toxins"));
        assert_eq!(anointed_passive(&mv("socket", "Anoint A with B (C)")), None);
    }

    #[test]
    fn repeated_changes_are_said_once_with_a_count() {
        let lines = [
            "Refund Ambush Damage",
            "Allocate Shatter Palm",
            "Refund Ambush Damage",
            "Refund Ambush Damage",
        ];
        assert_eq!(
            counted(&lines),
            ["Refund Ambush Damage ×3", "Allocate Shatter Palm"]
        );
    }

    /// A search asked for shows once it's heard from, and only as itself:
    /// one running beside it already isn't it.
    #[test]
    fn a_search_asked_for_is_told_by_its_being_new() {
        let old = PathBuf::from("old.json");
        let mut long = LongPage::default();
        let mut s = LongState::new("b".into(), "h".into(), OptimizeRequest::default(), 1);
        s.status = Status::Running;
        s.heartbeat = crate::long_search::now();
        long.states.push((old.clone(), s));
        long.ask_start(OptimizeRequest::default());
        assert!(long.take_start().is_some());
        long.still_starting(std::slice::from_ref(&old));
        assert!(long.is_starting(), "not heard from yet");
        assert!(long.take_heard().is_none());
        let new = PathBuf::from("new.json");
        long.still_starting(&[old, new.clone()]);
        assert!(!long.is_starting());
        assert_eq!(long.take_heard(), Some(new));
        // A program that couldn't be started: no more waiting.
        long.ask_start(OptimizeRequest::default());
        long.problem = Some("no".into());
        long.still_starting(&[]);
        assert!(!long.is_starting());
        assert!(long.take_heard().is_none());
    }

    /// A sent find that a better one pushed off the list still says it was
    /// sent; one still listed says so in its own row, and another search's
    /// says nothing here.
    #[test]
    fn a_sent_find_off_the_list_still_says_so() {
        let file = PathBuf::from("a.json");
        let sent: FindId = (file.clone(), 1, 2);
        let better = RowId::Find((file.clone(), 3, 4));
        let mut long = LongPage::default();
        let rows = [better.clone(), RowId::Quick];
        assert_eq!(long.sent_and_gone(&file, &rows), None, "nothing sent");
        long.sent = Some((sent.clone(), Ok("Sent".into())));
        assert_eq!(long.sent_and_gone(&file, &rows), Some(&Ok("Sent".into())));
        let rows = [better, RowId::Find(sent)];
        assert_eq!(long.sent_and_gone(&file, &rows), None, "its row says it");
        assert_eq!(long.sent_and_gone(Path::new("b.json"), &[]), None);
    }

    /// "Find N is in your plan" goes once its plan is gone, not in the
    /// moment before the plan shows as unsaved.
    #[test]
    fn a_find_in_the_plan_is_done_with_when_the_plan_goes() {
        let mut long = LongPage::default();
        assert!(!long.plan_done_with(false));
        long.put_in = Some("Find 1 is in your plan".into());
        assert!(!long.plan_done_with(false), "not shown as unsaved yet");
        assert!(!long.plan_done_with(true));
        assert!(long.in_plan());
        assert!(long.plan_done_with(false));
        assert!(!long.in_plan());
    }
}
