//! The build optimizer's window: pick what to get the most of (the skill's
//! damage, defence, both, or one of Path of Building's stats such as
//! Poison DPS) and what may change (support gems, PoB's uniques, passive
//! points to spend and passives to refund), and Path of Building searches
//! for the changes that give the most. The search runs on a PoB helper of
//! its own, so it goes on with the window closed, for as long as it
//! takes; its best so far shows as it goes, and Stop keeps that. "Put in
//! plan" makes every change as a plan edit, as the other PoB windows do.
//!
//! The window asks; the app does: [`Optimizer::take_asks`] are the
//! helper's jobs (the goals and points the build has), [`Optimizer::
//! take_start`] a search to start, [`Optimizer::take_edits`] the plan's
//! changes; the answers come back through [`Optimizer::answered`] and
//! [`Optimizer::event`].

use std::path::PathBuf;

use eframe::egui::{self, RichText, Ui};
use pricer_core::optimize::{OptimizeInfo, OptimizeRequest};
use serde_json::{Value, json};

use super::panel::{BAD, MUTED, RISING};
use crate::pob_calc::{OptimizeEvent, TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Build optimizer";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const OPTIMIZER: u64 = 1 << 50;

pub const MIN_SIZE: [f32; 2] = [420.0, 360.0];

/// A search: where it stands.
pub enum Run {
    /// Running: its best so far (none yet).
    Running {
        best: Option<OptimizeInfo>,
        stopping: bool,
    },
    Done(Result<OptimizeInfo, String>),
}

pub struct Optimizer {
    pub open: bool,
    /// The goals and points the build has (PoB's answer).
    facts: Option<Result<OptimizeInfo, String>>,
    asking: Option<u64>,
    next: u64,
    asks: Vec<(u64, TraderAsk)>,
    pub problem: Option<String>,
    stale: bool,
    skill: Option<String>,
    pub picked_skill: Option<String>,
    pub whose: Option<String>,
    pub mismatch: Option<String>,
    /// What to search for, as set in the window.
    pub ask: OptimizeRequest,
    /// The points were set from PoB's count (not by hand) for this build.
    points_from: Option<PathBuf>,
    /// The share of the other side kept, in percent.
    keep_pct: u32,
    /// The time limit, in minutes (0: until done or stopped).
    minutes: u32,
    /// A search to start, for the app.
    start: Option<OptimizeRequest>,
    /// The app is to ask the running search to stop.
    stop: bool,
    /// The last search, and who it was for (the build's file, and
    /// whose it is).
    pub run: Option<Run>,
    pub run_build: Option<PathBuf>,
    pub run_whose: Option<String>,
    /// The build in use now (from the app).
    pub build_now: Option<PathBuf>,
    edits: Vec<TraderAsk>,
    pub editing: usize,
    pub failed: Option<String>,
    /// The changes were put in the plan.
    pub put_in: bool,
}

impl Optimizer {
    pub fn new() -> Optimizer {
        Optimizer {
            open: false,
            facts: None,
            asking: None,
            next: 0,
            asks: Vec::new(),
            problem: None,
            stale: false,
            skill: None,
            picked_skill: None,
            whose: None,
            mismatch: None,
            ask: OptimizeRequest::default(),
            points_from: None,
            keep_pct: 90,
            minutes: 0,
            start: None,
            stop: false,
            run: None,
            run_build: None,
            run_whose: None,
            build_now: None,
            edits: Vec::new(),
            editing: 0,
            failed: None,
            put_in: false,
        }
    }

    pub fn configure(&mut self, config: &pricer_core::Config) {
        let skill = config.pob_skill.trim().to_owned();
        if self.skill.as_ref().is_some_and(|s| *s != skill) {
            self.build_changed();
        }
        self.skill = Some(skill);
    }

    pub fn refresh(&mut self) {
        if self.asking.is_some() {
            return;
        }
        self.next += 1;
        let id = crate::pob_calc::TRADER | OPTIMIZER | self.next;
        self.asking = Some(id);
        self.asks.push((id, TraderAsk::OptimizeFacts));
    }

    pub fn wants_info(&self) -> bool {
        self.facts.is_none() && self.asking.is_none() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed: its goals and
    /// points are asked again. A search running goes on with the build
    /// as it was when it started.
    pub fn build_changed(&mut self) {
        self.stale = self.asking.is_some();
        if self.open {
            self.refresh();
        } else {
            self.facts = None;
        }
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        std::mem::take(&mut self.asks)
    }

    pub fn take_start(&mut self) -> Option<OptimizeRequest> {
        self.start.take()
    }

    pub fn take_stop(&mut self) -> bool {
        std::mem::take(&mut self.stop)
    }

    pub fn take_edits(&mut self) -> Vec<TraderAsk> {
        std::mem::take(&mut self.edits)
    }

    pub fn edit_answered(&mut self, answer: &Result<TraderAnswer, String>) {
        self.editing = self.editing.saturating_sub(1);
        if let Err(e) = answer {
            self.failed = Some(e.clone());
        }
    }

    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) {
        if self.asking != Some(id) {
            return;
        }
        self.asking = None;
        if std::mem::take(&mut self.stale) {
            if self.open {
                self.refresh();
            }
            return;
        }
        self.facts = Some(match answer {
            Ok(TraderAnswer::Optimized(info)) => Ok(*info),
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        });
        // PoB's count of points not spent, until set by hand.
        if let (Some(Ok(info)), Some(build)) = (&self.facts, &self.build_now)
            && self.points_from.as_ref() != Some(build)
        {
            self.ask.points = info.spare_points.unwrap_or(0);
            self.points_from = Some(build.clone());
        }
    }

    /// What the running search said.
    pub fn event(&mut self, event: OptimizeEvent) {
        match event {
            OptimizeEvent::Progress(info) => {
                if let Some(Run::Running { best, .. }) = &mut self.run {
                    *best = Some(info);
                }
            }
            OptimizeEvent::Done(result) => self.run = Some(Run::Done(result)),
        }
    }

    pub fn running(&self) -> bool {
        matches!(self.run, Some(Run::Running { .. }))
    }

    /// The search started: what it's for.
    pub fn started(&mut self, build: PathBuf, whose: Option<String>) {
        self.run = Some(Run::Running {
            best: None,
            stopping: false,
        });
        self.run_build = Some(build);
        self.run_whose = whose;
        self.put_in = false;
        self.failed = None;
    }

    /// The search's best: what's shown, and what's put in.
    fn best(&self) -> Option<&OptimizeInfo> {
        match &self.run {
            Some(Run::Running { best, .. }) => best.as_ref(),
            Some(Run::Done(Ok(info))) => Some(info),
            _ => None,
        }
    }

    pub fn settled(&self) -> bool {
        self.asking.is_none()
            && self.asks.is_empty()
            && self.start.is_none()
            && self.edits.is_empty()
            && self.editing == 0
            && !self.running()
            && !(self.open && self.facts.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness.
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            "asking": self.asking.is_some(),
            "problem": self.problem,
            "goal": self.ask.goal,
            "points": self.ask.points,
            "respec": self.ask.respec,
            "gems": self.ask.gems,
            "items": self.ask.items,
            "passives": self.ask.passives,
            "running": self.running(),
            "put_in": self.put_in,
            "failed": self.failed,
        });
        if let Some(Ok(f)) = &self.facts {
            v["spare_points"] = json!(f.spare_points);
            v["goals"] = json!(f.goals.iter().map(|g| &g.stat).collect::<Vec<_>>());
        }
        if let Some(Run::Done(Err(e))) = &self.run {
            v["error"] = json!(e);
        }
        if let Some(best) = self.best() {
            v["moves"] = json!(
                best.moves
                    .iter()
                    .map(|m| json!({ "kind": m.kind, "text": m.text, "gain": m.gain }))
                    .collect::<Vec<_>>()
            );
            v["gain_pct"] = json!(best.gain_pct());
            v["stopped"] = json!(best.stopped);
            v["summary"] = json!(best.summary());
        }
        v
    }
}

pub fn window(ctx: &egui::Context, o: &mut Optimizer) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard.
        .with_active(false)
        .with_inner_size([520.0, 760.0])
        .with_min_inner_size(MIN_SIZE);
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("optimizer"),
            builder,
            |ui, _class| {
                if super::title_bar::show(ui, WINDOW_TITLE)
                    || ui.ctx().input(|i| i.viewport().close_requested())
                {
                    o.open = false;
                    return;
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    super::look::across(ui, |ui| contents(ui, o, f32::INFINITY))
                });
                super::title_bar::resize_edges(ui);
            },
        )
    });
    hold
}

/// The goals offered: the three main ones, then PoB's stats.
fn goal_choices(facts: &OptimizeInfo) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = [
        ("damage", "Damage (the skill's DPS)"),
        ("defence", "Defence (EHP)"),
        ("both", "Damage and defence"),
    ]
    .iter()
    .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
    .collect();
    out.extend(
        facts
            .goals
            .iter()
            .map(|g| (g.stat.clone(), g.label.clone())),
    );
    out
}

fn settings(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo, busy: bool) {
    ui.add_enabled_ui(!busy, |ui| {
        let choices = goal_choices(facts);
        let shown = choices
            .iter()
            .find(|(k, _)| *k == o.ask.goal)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| o.ask.goal.clone());
        ui.horizontal(|ui| {
            ui.label("Get the most");
            egui::ComboBox::from_id_salt("optimizer-goal")
                .selected_text(shown)
                .height(400.0)
                .show_ui(ui, |ui| {
                    for (key, label) in &choices {
                        ui.selectable_value(&mut o.ask.goal, key.clone(), label);
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.label("Change:");
            ui.checkbox(&mut o.ask.gems, "Support gems");
            ui.checkbox(&mut o.ask.items, "Uniques");
            ui.checkbox(&mut o.ask.passives, "Passives");
        });
        if o.ask.passives {
            ui.horizontal(|ui| {
                ui.label("Points to spend");
                ui.add(egui::DragValue::new(&mut o.ask.points).range(0..=130));
                if let Some(spare) = facts.spare_points {
                    ui.label(
                        RichText::new(format!("(PoB counts {spare} unspent)"))
                            .small()
                            .color(MUTED),
                    );
                }
            });
            ui.horizontal(|ui| {
                ui.label("Passives it may refund");
                ui.add(egui::DragValue::new(&mut o.ask.respec).range(0..=60));
            });
        }
        if let Some(what) = o.ask.keep_guards() {
            ui.horizontal(|ui| {
                ui.label(format!("Keep at least this much {what}"));
                ui.add(egui::Slider::new(&mut o.keep_pct, 0..=100).suffix("%"));
            });
        }
        ui.checkbox(&mut o.ask.keep_resists, "Resistances may not drop");
        ui.checkbox(&mut o.ask.keep_speed, "Movement speed may not drop");
        ui.checkbox(
            &mut o.ask.higher_level,
            "Try gems and uniques above the character's level",
        );
        ui.horizontal(|ui| {
            ui.label("Stop after");
            ui.add(
                egui::DragValue::new(&mut o.minutes)
                    .range(0..=600)
                    .suffix(" min"),
            );
            ui.label(
                RichText::new("(0: when nothing more gains)")
                    .small()
                    .color(MUTED),
            );
        });
    });
    o.ask.keep = f64::from(o.keep_pct) / 100.0;
    o.ask.seconds = o.minutes * 60;
}

fn results(ui: &mut Ui, o: &mut Optimizer, height: f32) {
    let running = o.running();
    let stopping = matches!(o.run, Some(Run::Running { stopping: true, .. }));
    if let Some(Run::Done(Err(e))) = &o.run {
        ui.colored_label(BAD, format!("The search failed: {e}"));
        return;
    }
    let Some(best) = o.best().cloned() else {
        if running {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is searching... (you can close this window)");
            });
        }
        return;
    };
    if let Some(whose) = &o.run_whose {
        ui.label(RichText::new(format!("For {whose}.")).color(MUTED));
    }
    ui.horizontal(|ui| {
        if running {
            ui.spinner();
            ui.label(if stopping {
                "Stopping..."
            } else {
                "Searching; best so far (you can close this window):"
            });
        } else {
            ui.label(RichText::new("Best found:").strong());
        }
        ui.label(
            RichText::new(format!("{} calculations, {:.0}s", best.tried, best.seconds))
                .small()
                .color(MUTED),
        );
    });
    for line in best.summary() {
        ui.label(RichText::new(line).color(RISING));
    }
    for note in &best.notes {
        ui.label(RichText::new(note).color(MUTED));
    }
    if best.moves.is_empty() {
        ui.label(if running {
            "Nothing yet."
        } else {
            "Nothing found that gains."
        });
        return;
    }
    let other_build = o.run_build.is_some() && o.run_build != o.build_now;
    ui.horizontal(|ui| {
        let can = !running && !other_build && !o.put_in && o.editing == 0;
        if ui
            .add_enabled(can, egui::Button::new("Put in plan"))
            .on_hover_text(
                "Make every change below in the build's plan (save or drop it in the \
                 Character window or on the price panel)",
            )
            .clicked()
        {
            o.edits
                .extend(best.changes().into_iter().map(TraderAsk::Edit));
            o.put_in = true;
            o.failed = None;
        }
        if o.editing > 0 {
            ui.spinner();
        } else if o.put_in && o.failed.is_none() {
            ui.label(RichText::new("Put in the plan.").color(RISING));
        }
    });
    if other_build {
        ui.colored_label(
            BAD,
            "The build changed since the search started: search again.",
        );
    }
    if let Some(e) = &o.failed {
        ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
    }
    super::look::separator(ui);
    egui::ScrollArea::vertical()
        .id_salt("optimizer-moves")
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new("optimizer-grid")
                .num_columns(3)
                .spacing([10.0, 2.0])
                .striped(true)
                .show(ui, |ui| {
                    for m in &best.moves {
                        ui.label(RichText::new(m.kind_label()).color(MUTED));
                        ui.label(&m.text);
                        let colour = if m.gain.starts_with('-') { BAD } else { RISING };
                        ui.label(RichText::new(&m.gain).color(colour));
                        ui.end_row();
                    }
                });
            if !best.lines.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new("All together, by Path of Building:").strong());
                for line in &best.lines {
                    let Some(text) = pricer_core::optimize::tidy_line(&line.text) else {
                        continue;
                    };
                    let colour = if line.good { RISING } else { BAD };
                    ui.label(RichText::new(text).color(colour));
                }
            }
        });
}

pub fn contents(ui: &mut Ui, o: &mut Optimizer, height: f32) {
    if let Some(problem) = &o.problem {
        ui.colored_label(BAD, problem);
        return;
    }
    let facts = match &o.facts {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is working your character out...");
            });
            return;
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            if ui.button("Try again").clicked() {
                o.facts = None;
                o.refresh();
            }
            return;
        }
        Some(Ok(info)) => info.clone(),
    };
    if let Some(whose) = &o.whose {
        ui.label(RichText::new(format!("Path of Building's numbers for {whose}.")).color(MUTED));
    }
    if let Some(m) = &o.mismatch {
        ui.colored_label(BAD, m);
    }
    if facts.edits.unsaved {
        ui.colored_label(
            BAD,
            "Planned changes not saved; the search starts from the build with them.",
        );
    }
    let running = o.running();
    if !running && let Some(skill) = super::panel::skill_picker(ui, &facts.build) {
        o.picked_skill = Some(skill);
    }
    settings(ui, o, &facts, running);
    ui.horizontal(|ui| {
        if running {
            let stopping = matches!(o.run, Some(Run::Running { stopping: true, .. }));
            if ui
                .add_enabled(!stopping, egui::Button::new("Stop"))
                .on_hover_text("Stop searching and keep the best found so far")
                .clicked()
            {
                o.stop = true;
                if let Some(Run::Running { stopping, .. }) = &mut o.run {
                    *stopping = true;
                }
            }
        } else if ui
            .add_enabled(o.ask.searches_anything(), egui::Button::new("Start"))
            .on_hover_text(
                "Search for the changes that give the most; it goes on with this \
                 window closed",
            )
            .clicked()
        {
            o.start = Some(o.ask.clone());
        }
    });
    super::look::separator(ui);
    results(ui, o, height);
}
