//! The optimizer window's "Long search" tab: where the long search
//! (`poe2-pricer optimize --long`, crate::long_search) is at, read from
//! its file every few seconds, and its finds to try (Ches, 2026-12-19: "am
//! I going to be able to look at it any time and see where it's at, and
//! then maybe try something out, but then make it continue?").
//!
//! Why it only reads a file and starts a program: the search runs for
//! days, so it must not live in the overlay (closing the overlay, an
//! update restarting it, must not end it). The window starts it as its own
//! headless process with the window's set-up, writes its stop file to stop
//! it, and shows what its file says. Putting a find in the plan is the
//! plan's edits, as the search tab's "Put in plan": the search goes on
//! meanwhile on its own copy of the build.
//!
//! A child module of the window's, so it reads the window's own state
//! (the set-up, the plan's edits) as the window's own code does.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText, Ui};
use pricer_core::long_search::{Find, LongState, Status};
use pricer_core::optimize::OptimizeRequest;

use super::{
    BAD, CARD_FILL, MUTED, ON_EDGE, ON_FILL, Optimizer, PRICE, RISING, card, edge, heading,
};
use crate::long_search::{ago, clock, stage_label, trees_text};
use crate::pob_calc::{TraderAnswer, TraderAsk};

/// How often the file is read again.
const READ_EVERY: Duration = Duration::from_secs(3);

/// What was pressed and waits for a yes: these throw away what may be days
/// of searching, and nothing brings it back. Asked on the tab itself, where
/// the button was, not in a window of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Confirm {
    Clear(PathBuf),
    StartOver(PathBuf),
    ClearAll,
}

/// What the tab keeps.
#[derive(Default)]
pub struct LongPage {
    /// The app's cache folder (set by the app).
    pub cache_dir: Option<PathBuf>,
    /// The long searches of the build in use, newest heard from first.
    states: Vec<(PathBuf, LongState)>,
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
type FindId = (PathBuf, u64, u64);

fn find_id(file: &Path, find: &Find) -> FindId {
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

    /// The "Keep searching while I play" tick, when it was changed.
    pub fn take_while_playing(&mut self) -> Option<bool> {
        self.set_while_playing.take()
    }

    /// Reads the files again when it's time (or the build changed).
    fn refresh(&mut self, build: Option<&Path>) {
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
        self.stopping.retain(|p| alive.contains(p));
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

    /// What the harness's `state` step shows of the tab.
    pub fn state(&self) -> serde_json::Value {
        let now = crate::long_search::now();
        serde_json::json!({
            "searches": self.states.iter().map(|(_, s)| serde_json::json!({
                "goal": s.goal_label,
                "alive": s.alive(now),
                "status": s.status,
                "seconds": s.seconds,
                "tried": s.tried(),
                "best": s.best(),
                "seed": s.seed.as_ref().map(|f| f.score),
                "top": s.top.len(),
                "tally": s.tally.len(),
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
                "doing": s.workers.values().map(|w| w.doing().to_owned()).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "problem": self.problem,
            "while_playing": self.while_playing,
            "put_in": self.put_in,
            "sending": self.sending.is_some(),
            "sent": self.sent.as_ref().and_then(|(_, r)| r.as_ref().ok()),
            "send_error": self.sent.as_ref().and_then(|(_, r)| r.as_ref().err()),
            // Searches asked to stop and not yet ended (their Stop greyed
            // out): the harness sees its Stop click was taken.
            "stopping": self.stopping.len(),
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

/// The tab.
pub fn page(ui: &mut Ui, o: &mut Optimizer, height: f32) {
    o.long.refresh(o.build_now.as_deref());
    // The file changes on its own: look again in a moment.
    ui.ctx().request_repaint_after(READ_EVERY);
    let unsaved = matches!(&o.facts, Some(Ok(f)) if f.edits.unsaved);
    // "Find N is in your plan" says what to do next: once the plan is
    // saved or dropped it's done with (it stayed on, seen on the PC).
    // Cleared on the first look that finds no plan after one was seen
    // (not before: the plan takes a moment to show as unsaved).
    if o.long.put_in.is_some() {
        if unsaved {
            o.long.plan_seen = true;
        } else if o.long.plan_seen {
            o.long.put_in = None;
            o.long.plan_seen = false;
        }
    }
    if unsaved {
        super::super::sheet::plan_buttons(
            ui,
            "Planned changes not saved; a long search works on the build as saved.",
            &mut o.edits,
        );
    }
    if let Some(e) = &o.long.problem {
        ui.colored_label(BAD, e);
    }
    if let Some(e) = &o.failed {
        ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
    }
    if let Some(done) = &o.long.put_in {
        ui.label(RichText::new(done).color(RISING));
    }
    let now = crate::long_search::now();
    let states = o.long.states.clone();
    let goal_now = o.ask.goal.clone();
    // The long search of the set-up as it is now (one per build and
    // set-up: another budget is another search, kept beside).
    let this_file = match (&o.long.cache_dir, &o.build_now) {
        (Some(cache), Some(build)) => {
            Some(crate::long_search::state_path(cache, build, &o.request()))
        }
        _ => None,
    };
    let has_goal = states.iter().any(|(p, _)| Some(p) == this_file.as_ref());
    card(ui, CARD_FILL, edge(ui), |ui| {
        heading(ui, "Long search");
        ui.label(
            "Runs for as long as you leave it: whole passive trees first, then the optimizer's \
             own answer, then every unique alone, every two together (noting pairs worth more together), threes and \
             fours of the most promising, then it explores, leaning towards the best found. \
             Rares are bought or crafted, as \"Rares\" on the Optimize build tab says. It \
             runs in the background at low priority, and picks up where it was after a stop or \
             a restart.",
        );
        // Not part of the set-up: it's how the PC is shared, for every long
        // search, so it's a config key and a running search takes it too.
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
        // Part of the set-up, but only the long search has it, so it's
        // picked here and not beside the Passives tick. Greyed out where
        // it could do nothing, saying why.
        let moves_passives = o.ask.passives && (o.ask.points > 0 || o.ask.respec > 0);
        ui.add_enabled(
            moves_passives,
            egui::Checkbox::new(&mut o.ask.deep_passives, "Search whole passive trees"),
        )
        .on_hover_text(
            "Compares thousands of whole trees instead of adding one passive at a time: it can \
             give up a branch for a better one further away, and finds passives that only pay \
             off together. It keeps to the points and refunds set on the \"Optimize build\" tab, \
             and never refunds a passive you always want. Takes some minutes to an hour before \
             the uniques start",
        )
        .on_disabled_hover_text(
            "Tick Passives on the \"Optimize build\" tab, with points to spend or refunds allowed",
        );
        let ready = matches!(&o.facts, Some(Ok(_))) && o.build_now.is_some();
        let label = if has_goal {
            "Continue this set-up's long search"
        } else {
            "Start a long search with this set-up"
        };
        let running_here = states
            .iter()
            .any(|(p, s)| Some(p) == this_file.as_ref() && s.alive(now));
        ui.horizontal_wrapped(|ui| {
            let can = ready && !unsaved && !running_here;
            if ui
                .add_enabled(can, egui::Button::new(RichText::new(label).strong()))
                .on_hover_text(
                    "The goal, what may change, the slots and their budgets as the \"Optimize \
                     build\" tab has them. The same set-up as before goes on from where it was",
                )
                .on_disabled_hover_text(if unsaved {
                    "Save or drop your plan first: the long search works on the build as saved"
                } else if running_here {
                    "It's running"
                } else {
                    "Once Path of Building has worked the build out"
                })
                .clicked()
            {
                o.long.problem = None;
                o.long.start = Some(o.request());
                o.long.read_at = None;
            }
            ui.label(
                RichText::new(format!(
                    "Goal: {}",
                    match &o.facts {
                        Some(Ok(f)) => super::goal_shown(o, f),
                        _ => goal_now.clone(),
                    }
                ))
                .small()
                .color(MUTED),
            );
        });
    });
    if states.is_empty() {
        ui.label(RichText::new("No long search of this build yet.").color(MUTED));
        return;
    }
    // With one search its own Clear is enough.
    if states.len() > 1 {
        clear_all(ui, o, &states);
    }
    egui::ScrollArea::vertical()
        .id_salt("long-search")
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (file, state) in &states {
                let this = Some(file) == this_file.as_ref();
                search_card(ui, o, file, state, now, unsaved, this);
                ui.add_space(6.0);
            }
        });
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

fn status_line(
    state: &LongState,
    now: u64,
    stopping: bool,
    clearing: bool,
) -> (String, egui::Color32) {
    if state.alive(now) {
        if clearing {
            return ("Stopping, then clearing...".into(), PRICE);
        }
        if stopping {
            return ("Stopping...".into(), PRICE);
        }
        return match state.status {
            Status::Paused => ("Paused while the game is in front".into(), PRICE),
            _ => ("Running".into(), RISING),
        };
    }
    match state.status {
        Status::Failed => (
            format!("Failed: {}", state.error.as_deref().unwrap_or("an error")),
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

fn search_card(
    ui: &mut Ui,
    o: &mut Optimizer,
    file: &Path,
    state: &LongState,
    now: u64,
    unsaved: bool,
    this_setup: bool,
) {
    let alive = state.alive(now);
    let clearing = o.long.clearing.iter().any(|p| p == file);
    let stopping = clearing || o.long.stopping.iter().any(|p| p == file);
    let older_build = o.long.outdated(state);
    let (fill, line) = if alive {
        (ON_FILL, ON_EDGE)
    } else {
        (CARD_FILL, edge(ui))
    };
    card(ui, fill, line, |ui| {
        ui.horizontal_wrapped(|ui| {
            if alive && !stopping {
                ui.spinner();
            }
            ui.label(RichText::new(&state.goal_label).strong());
            let (text, colour) = status_line(state, now, stopping, clearing);
            ui.label(RichText::new(text).color(colour));
            if alive {
                if ui
                    .add_enabled(!stopping, egui::Button::new("Stop"))
                    .on_hover_text(
                        "It keeps what it found, and goes on from here when started again",
                    )
                    .clicked()
                {
                    match crate::long_search::ask_stop(file) {
                        Ok(()) => o.long.stopping.push(file.to_owned()),
                        Err(e) => o.long.problem = Some(format!("couldn't ask it to stop: {e:#}")),
                    }
                }
            } else if ui
                .add_enabled(
                    !unsaved,
                    egui::Button::new(RichText::new("Continue").strong()),
                )
                .on_hover_text("Start it again with its own set-up, from where it was")
                .on_disabled_hover_text(
                    "Save or drop your plan first: the long search works on the build as saved",
                )
                .clicked()
            {
                o.long.problem = None;
                o.long.start = Some(state.ask.clone());
                o.long.read_at = None;
            }
            // Only for a stopped one: a running one would have to end
            // before its set-up could start again.
            if !alive
                && ui
                    .add_enabled(!unsaved, egui::Button::new("Start over"))
                    .on_hover_text(
                        "Forget what it found and search again from nothing, with this search's \
                         own set-up",
                    )
                    .on_disabled_hover_text(
                        "Save or drop your plan first: the long search works on the build as saved",
                    )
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
                            o.long.start = Some(state.ask.clone());
                            o.long.read_at = None;
                        }
                    }
                }
            }
            _ => {}
        }
        ui.label(
            RichText::new(setup_line(&state.ask, this_setup))
                .small()
                .color(MUTED),
        );
        ui.label(
            RichText::new(format!(
                "Searched {} · {} calculations · started {}",
                clock(state.seconds as u64),
                pricer_core::pob::thousands(state.tried() as f64),
                ago(state.started, now)
            ))
            .small()
            .color(MUTED),
        );
        if alive {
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
        }
        if older_build {
            // A running search follows the build by itself (once it's
            // stayed the same a while: see long_search::SETTLE); a stopped
            // one moves to it when continued.
            ui.colored_label(
                BAD,
                if alive {
                    "The build changed since these were found: the search moves to it by itself \
                     once it has stayed the same for a few minutes, and tries them again on it."
                } else {
                    "The build changed since these were found: they're tried again on it when the \
                     search starts again (Continue)."
                },
            );
        }
        match &state.seed {
            Some(seed) => {
                ui.label(format!(
                    "The optimizer's own answer: {}",
                    pricer_core::pob::thousands(seed.score)
                ));
            }
            None => {
                // Whole trees come first, so there can be finds by now:
                // what they're measured against until the answer is in.
                if let Some(m) = state.measure() {
                    ui.label(format!(
                        "Your build as it is: {}",
                        pricer_core::pob::thousands(m.score())
                    ));
                }
                ui.label(
                    RichText::new("The optimizer's own answer: not worked out yet.").color(MUTED),
                );
            }
        }
        if state.top.is_empty() {
            ui.label(RichText::new("Nothing found yet.").color(MUTED));
        } else {
            heading(ui, "Best builds found");
            // Said, not only on the greyed button's hover: Ches couldn't
            // tell why it was off (2026-12-24).
            let hold = if older_build {
                Some("Your build changed since these were found")
            } else if unsaved {
                Some("Save or drop the plan you have open first")
            } else {
                None
            };
            if let Some(why) = hold {
                ui.label(
                    RichText::new(format!(
                        "\"Put in plan\" is off: {}{}. You can still send a find to the game{}.",
                        why[..1].to_lowercase(),
                        &why[1..],
                        if older_build {
                            " (only its passives)"
                        } else {
                            ""
                        }
                    ))
                    .color(MUTED),
                );
            }
            for (i, find) in state.top.iter().enumerate() {
                find_row(ui, o, file, state, i, find, hold);
            }
        }
        if !state.tally.is_empty() {
            egui::CollapsingHeader::new(format!("Each new best ({})", state.tally.len()))
                .id_salt(("long-tally", file))
                .show(ui, |ui| {
                    // One short line per new best (when, how good, how it
                    // was found); its items on hover. They were written out
                    // on the line, which made the list a wall of item
                    // names (Ches, 2026-12-21: keep screens simple to read
                    // without losing anything). The best ones are laid
                    // out on their inventories above.
                    for t in state.tally.iter().rev() {
                        let text = match &t.note {
                            Some(note) => format!("{} · {note}", ago(t.at, now)),
                            None => format!(
                                "{} · {}{} · {}",
                                ago(t.at, now),
                                pricer_core::pob::thousands(t.score),
                                state
                                    .gain_text(t.score)
                                    .map(|g| format!(" ({g})"))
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
    });
}

/// What a search's set-up was, in one line: each long search is one
/// set-up, so two of the same goal are told apart by it.
fn setup_line(ask: &OptimizeRequest, this_setup: bool) -> String {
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
        let mut b: Vec<String> = ask
            .slot_budgets
            .iter()
            .map(|(slot, v)| format!("{slot} {}", pricer_core::pob::thousands(*v)))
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
    format!(
        "{}Changes {}; budgets: {budgets}{held}",
        if this_setup { "This set-up. " } else { "" },
        kinds.join(", ")
    )
}

fn find_row(
    ui: &mut Ui,
    o: &mut Optimizer,
    file: &Path,
    state: &LongState,
    at: usize,
    find: &Find,
    hold: Option<&str>,
) {
    ui.separator();
    let id = find_id(file, find);
    // Worked out only when pressed: it reads the build's file.
    let to_send = |o: &Optimizer| match (&o.long.cache_dir, &o.build_now) {
        (Some(cache), Some(build)) => {
            crate::long_search::find_to_send(cache, build, &state.build_hash, find)
                .map_err(|e| format!("{e:#}"))
        }
        _ => Err("no build yet".to_owned()),
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!(
                "{}. {}",
                at + 1,
                pricer_core::pob::thousands(find.score)
            ))
            .strong()
            .color(PRICE),
        );
        if let Some(g) = state.gain_text(find.score) {
            ui.label(RichText::new(g).color(
                if find.score >= state.measure().map_or(0.0, |m| m.score()) {
                    RISING
                } else {
                    BAD
                },
            ))
            .on_hover_text(format!(
                "Against {}",
                state.measure().map_or("", |m| m.name())
            ));
        }
        ui.label(RichText::new(stage_label(&find.stage)).small().color(MUTED));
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
                what: format!("long search find {} ({})", at + 1, state.goal_label),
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
                 another replaces it; the Build window can clear it",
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
    });
    match &o.long.sent {
        Some((f, Ok(line))) if *f == id => {
            ui.label(RichText::new(line).color(RISING));
            ui.label(
                RichText::new(
                    "In game, open your passive tree and pick it under Build Planner (top left).",
                )
                .color(MUTED),
            );
        }
        Some((f, Err(e))) if *f == id => {
            ui.colored_label(BAD, format!("Not sent to the in-game planner: {e}"));
        }
        _ => {}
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
            ui.vertical(|ui| find_changes(ui, find, &slots, at));
        });
    } else {
        if shows_items {
            ui.vertical_centered(|ui| {
                super::super::inventory::show(ui, &slots, &moves, priced.as_ref());
            });
        }
        find_changes(ui, find, &slots, at);
    }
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
fn find_changes(ui: &mut Ui, find: &Find, slots: &[pricer_core::inventory::Slot], at: usize) {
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
    let others: Vec<&str> = find
        .moves
        .iter()
        .filter(|m| !matches!(m.kind.as_str(), "item" | "rare" | "jewel" | "flask"))
        .map(|m| m.text.as_str())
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
    let lines = counted(&others);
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
        for line in lines {
            ui.label(RichText::new(line).small().color(MUTED));
        }
    });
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
}
