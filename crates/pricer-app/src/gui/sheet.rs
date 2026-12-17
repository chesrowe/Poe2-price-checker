//! The Character window: Path of Building's sidebar for the character
//! being played (their build, with any plan on it). PoB (in the
//! `pob-calc` helper) lists the stats as its own sidebar does, in its
//! colours, with its warnings (`pricer_core::sheet`). It shows the build;
//! the plan's Save and Drop are the only changes made from here.
//!
//! The window asks; the app does: [`Sheet::take_asks`] are the helper's
//! jobs, and their answers come back through [`Sheet::answered`].

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::sheet::{SheetInfo, plain, spans};
use serde_json::{Value, json};

use super::panel::{BAD, MUTED};
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Character";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const SHEET: u64 = 1 << 58;

/// A note of PoB's own (a skill's, in its "custom" colour).
const NOTE: Color32 = Color32::from_rgb(0x8D, 0xB3, 0xE2);

pub struct Sheet {
    pub open: bool,
    /// PoB's answer; why not, if it couldn't.
    info: Option<Result<SheetInfo, String>>,
    /// The job being worked out.
    asking: Option<u64>,
    next: u64,
    asks: Vec<(u64, TraderAsk)>,
    /// The plan's Save or Drop, for the app to ask.
    plan: Option<TraderAsk>,
    /// Why the build can't be used (no PoB build...), from the app.
    pub problem: Option<String>,
    /// The build or skill changed while PoB worked: its answer is stale.
    stale: bool,
    /// The skill PoB's numbers are for, as configured (`pob_skill`).
    skill: Option<String>,
    /// A skill picked in the window, for the app to keep (`pob_skill`).
    pub picked_skill: Option<String>,
    /// Whose build it is (`Hero's build "Poison Shadow"`), from the app.
    pub whose: Option<String>,
    /// The character playing has no build of their own, from the app.
    pub mismatch: Option<String>,
}

impl Sheet {
    pub fn new() -> Sheet {
        Sheet {
            open: false,
            info: None,
            asking: None,
            next: 0,
            asks: Vec::new(),
            plan: None,
            problem: None,
            stale: false,
            skill: None,
            picked_skill: None,
            whose: None,
            mismatch: None,
        }
    }

    pub fn configure(&mut self, config: &pricer_core::Config) {
        // Another skill picked (here or in another window): asked again.
        let skill = config.pob_skill.trim().to_owned();
        if self.skill.as_ref().is_some_and(|s| *s != skill) {
            self.build_changed();
        }
        self.skill = Some(skill);
    }

    /// PoB is asked again: once at a time.
    pub fn refresh(&mut self) {
        if self.asking.is_some() {
            return;
        }
        self.next += 1;
        let id = crate::pob_calc::TRADER | SHEET | self.next;
        self.asking = Some(id);
        self.asks.push((id, TraderAsk::Sheet));
    }

    /// Whether PoB's answer is wanted and not yet asked for.
    pub fn wants_info(&self) -> bool {
        self.info.is_none() && self.asking.is_none() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed. The old
    /// numbers stay shown until the new ones come.
    pub fn build_changed(&mut self) {
        self.stale = self.asking.is_some();
        if self.open {
            self.refresh();
        } else {
            self.info = None;
        }
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        std::mem::take(&mut self.asks)
    }

    /// The plan's Save or Drop, when one was clicked.
    pub fn take_plan(&mut self) -> Option<TraderAsk> {
        self.plan.take()
    }

    /// PoB answered (or didn't).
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
        self.info = Some(match answer {
            Ok(TraderAnswer::Sheet(info)) => Ok(info),
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        });
    }

    /// Whether nothing is being worked out (a harness's "ready").
    pub fn settled(&self) -> bool {
        self.asking.is_none()
            && self.asks.is_empty()
            && !(self.open && self.info.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness: the lines as shown, without
    /// PoB's colours.
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            "asking": self.asking.is_some(),
            "problem": self.problem,
            "whose": self.whose,
            "mismatch": self.mismatch,
        });
        match &self.info {
            Some(Ok(info)) => {
                let stats: serde_json::Map<String, Value> = info
                    .lines
                    .iter()
                    .filter_map(|l| {
                        let value = l.value.as_deref()?;
                        let label = plain(&l.label);
                        Some((label.trim_end_matches(':').to_owned(), json!(plain(value))))
                    })
                    .collect();
                v["title"] = json!(info.title());
                v["points"] = json!(info.points_text());
                v["skill"] = json!(info.build.main_name());
                v["planned"] = json!(info.edits.unsaved);
                v["stats"] = Value::Object(stats);
                v["warnings"] = json!(info.warnings);
            }
            Some(Err(e)) => v["error"] = json!(e),
            None => {}
        }
        v
    }
}

/// The window's least size, in points.
pub const MIN_SIZE: [f32; 2] = [300.0, 300.0];

/// Draws the window; a drag begun on its bar or an edge, for the app to
/// follow (it never takes the keyboard, so Windows won't move it).
pub fn window(ctx: &egui::Context, s: &mut Sheet) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard.
        .with_active(false)
        .with_inner_size([360.0, 800.0])
        .with_min_inner_size(MIN_SIZE);
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("sheet"),
            builder,
            |ui, _class| {
                if super::title_bar::show(ui, WINDOW_TITLE)
                    || ui.ctx().input(|i| i.viewport().close_requested())
                {
                    s.open = false;
                    return;
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    super::look::across(ui, |ui| contents(ui, s, f32::INFINITY))
                });
                super::title_bar::resize_edges(ui);
            },
        )
    });
    hold
}

/// PoB's coloured text, as one label (`^7`, white in PoB, is the
/// ordinary text colour here).
fn coloured(ui: &Ui, text: &str) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let normal = ui.visuals().text_color();
    let font = egui::TextStyle::Body.resolve(ui.style());
    for span in spans(text) {
        let colour = span
            .colour
            .map_or(normal, |[r, g, b]| Color32::from_rgb(r, g, b));
        job.append(
            &span.text,
            0.0,
            egui::TextFormat::simple(font.clone(), colour),
        );
    }
    job
}

/// The window's contents: in its window, or in the panel for a harness
/// run. The stats are at most `height` tall.
pub fn contents(ui: &mut Ui, s: &mut Sheet, height: f32) {
    if let Some(problem) = &s.problem {
        ui.colored_label(BAD, problem);
        return;
    }
    let working = s.asking.is_some();
    let info = match &s.info {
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
                s.info = None;
                s.refresh();
            }
            return;
        }
        Some(Ok(info)) => info,
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(info.title()).strong().size(15.0));
        if working {
            ui.spinner();
        }
    });
    if let Some(whose) = &s.whose {
        ui.label(RichText::new(format!("Path of Building's numbers for {whose}.")).color(MUTED));
    }
    if let Some(m) = &s.mismatch {
        ui.colored_label(BAD, m);
    }
    if let Some(points) = info.points_text() {
        let label = ui.label(RichText::new(points).small().color(MUTED));
        if let Some(progress) = &info.progress {
            label.on_hover_text(plain(progress));
        }
    }
    let mut plan = None;
    if info.edits.unsaved {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(BAD, "Planned changes not saved; the numbers include them.");
            if ui
                .small_button("Save plan")
                .on_hover_text("Write the plan into the build's file")
                .clicked()
            {
                plan = Some(TraderAsk::Save { anyway: false });
            }
            if ui
                .small_button("Drop plan")
                .on_hover_text("Back to the build as its file has it")
                .clicked()
            {
                plan = Some(TraderAsk::DropPlan);
            }
        });
    }
    if let Some(skill) = super::panel::skill_picker(ui, &info.build) {
        s.picked_skill = Some(skill);
    }
    super::look::separator(ui);
    let mut ask_again = false;
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new("sheet-stats")
                .num_columns(2)
                .spacing([8.0, 2.0])
                .show(ui, |ui| {
                    for line in &info.lines {
                        if line.gap {
                            ui.add_space(4.0);
                            ui.end_row();
                            continue;
                        }
                        match &line.value {
                            Some(value) => {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| ui.label(coloured(ui, &line.label)),
                                );
                                ui.label(coloured(ui, value));
                            }
                            None => {
                                // A note of PoB's, under the stat it's about.
                                ui.label("");
                                let text = plain(&line.label);
                                if line.centred {
                                    ui.label(RichText::new(text).small().color(NOTE));
                                } else {
                                    ui.label(RichText::new(text).strong());
                                }
                            }
                        }
                        ui.end_row();
                    }
                });
            if !info.warnings.is_empty() {
                super::look::separator(ui);
                for w in &info.warnings {
                    ui.colored_label(BAD, plain(w));
                }
            }
        });
    super::look::separator(ui);
    ui.horizontal(|ui| {
        if !working
            && ui
                .button("Work out again")
                .on_hover_text(
                    "Ask Path of Building again (it does on its own when the build changes)",
                )
                .clicked()
        {
            ask_again = true;
        }
    });
    if ask_again {
        s.refresh();
    }
    if plan.is_some() {
        s.plan = plan;
    }
}
