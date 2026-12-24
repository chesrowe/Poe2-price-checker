//! The Character window: Path of Building's sidebar for the character
//! being played (their build, with any plan on it). PoB (in the
//! `pob-calc` helper) lists the stats as its own sidebar does, in its
//! colours, with its warnings (`pricer_core::sheet`), and one line PoB
//! doesn't have, "Elemental DPS" (driver.lua's `elemental_dps`), with what
//! it counts under it. It shows the build;
//! the plan's Save and Drop are the only changes made from here.
//!
//! The window asks; the app does: [`Sheet::take_asks`] are the helper's
//! jobs, and their answers come back through [`Sheet::answered`].

use eframe::egui::{self, Color32, RichText, Ui};
use std::collections::HashMap;

use pricer_core::pob::Change;
use pricer_core::sheet::{Breakdown, Section, SheetInfo, plain, spans};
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
    /// PoB's breakdowns of the stats hovered, by (actor, key); dropped
    /// when the build changes.
    breakdowns: HashMap<(String, String), Result<Breakdown, String>>,
    /// The breakdown being worked out: its job, and which.
    asking_breakdown: Option<(u64, (String, String))>,
    /// The stat hovered last, whose breakdown is wanted.
    wanted: Option<(String, String)>,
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
            breakdowns: HashMap::new(),
            asking_breakdown: None,
            wanted: None,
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
        self.breakdowns.clear();
        self.asking_breakdown = None;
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

    /// The breakdown of the stat hovered is asked for, if it isn't known
    /// or being worked out (one at a time: the last hovered goes next).
    fn ask_breakdown(&mut self) {
        if self.asking_breakdown.is_some() || self.asking.is_some() {
            return;
        }
        let Some(which) = self.wanted.take() else {
            return;
        };
        if self.breakdowns.contains_key(&which) {
            return;
        }
        self.next += 1;
        let id = crate::pob_calc::TRADER | SHEET | self.next;
        self.asks.push((
            id,
            TraderAsk::Breakdown {
                key: which.1.clone(),
                actor: Some(which.0.clone()),
            },
        ));
        self.asking_breakdown = Some((id, which));
    }

    /// PoB answered (or didn't).
    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) {
        if let Some((asked, which)) = self.asking_breakdown.take() {
            if asked == id {
                let b = match answer {
                    Ok(TraderAnswer::Breakdown(b)) => Ok(b),
                    Ok(other) => Err(format!("unexpected answer {other:?}")),
                    Err(e) => Err(e),
                };
                self.breakdowns.insert(which, b);
                self.ask_breakdown();
                return;
            }
            self.asking_breakdown = Some((asked, which));
        }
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
            && self.asking_breakdown.is_none()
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
                // By label; a label PoB lists twice (Unreserved Spirit, as
                // a number and a percentage) is "<label> (2)" the second time.
                let mut stats = serde_json::Map::new();
                for l in &info.lines {
                    let Some(value) = l.value.as_deref() else {
                        continue;
                    };
                    let label = plain(&l.label).trim_end_matches(':').to_owned();
                    let mut key = label.clone();
                    let mut n = 1;
                    while stats.contains_key(&key) {
                        n += 1;
                        key = format!("{label} ({n})");
                    }
                    stats.insert(key, json!(plain(value)));
                }
                v["title"] = json!(info.title());
                v["points"] = json!(info.points_text());
                v["skill"] = json!(info.build.main_name());
                v["minions"] = json!(info.build.minions);
                v["planned"] = json!(info.edits.unsaved);
                v["stats"] = Value::Object(stats);
                v["warnings"] = json!(info.warnings);
                // The breakdowns worked out, by stat key: their plain lines.
                let breakdowns: serde_json::Map<String, Value> = self
                    .breakdowns
                    .iter()
                    .map(|((_, key), b)| {
                        let v = match b {
                            Ok(b) => json!(b.plain_lines()),
                            Err(e) => json!({ "error": e }),
                        };
                        (key.clone(), v)
                    })
                    .collect();
                v["breakdowns"] = Value::Object(breakdowns);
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
pub fn window(
    ctx: &egui::Context,
    s: &mut Sheet,
    fold: &mut super::title_bar::Fold,
) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard.
        .with_active(false)
        .with_inner_size([360.0, 800.0])
        .with_min_inner_size(fold.least(MIN_SIZE));
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("sheet"),
            builder,
            |ui, _class| {
                let bar = super::title_bar::show(ui, WINDOW_TITLE, fold);
                if bar.closed {
                    s.open = false;
                    return;
                }
                if bar.folded {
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
pub(super) fn coloured(ui: &Ui, text: &str) -> egui::text::LayoutJob {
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

/// PoB's breakdown of a stat, as its own hover shows it: the formula's
/// lines, then each table (modifiers and where each comes from).
pub(super) fn breakdown_tip(ui: &mut Ui, b: Option<&Result<Breakdown, String>>) {
    let b = match b {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is breaking it down...");
            });
            return;
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            return;
        }
        Some(Ok(b)) => b,
    };
    // Within the window: a tooltip can't leave it, and would be cut.
    let room = ui.ctx().content_rect().width() - 24.0;
    ui.set_max_width(room.clamp(200.0, 720.0));
    if b.sections.is_empty() {
        ui.label(RichText::new("Path of Building has no breakdown of this.").color(MUTED));
    }
    for (i, section) in b.sections.iter().enumerate() {
        if i > 0 {
            ui.add_space(6.0);
        }
        match section {
            Section::Text { lines } => {
                for line in lines {
                    ui.label(coloured(ui, line));
                }
            }
            Section::Table {
                label,
                footer,
                columns,
                rows,
            } => {
                if let Some(label) = label {
                    ui.label(RichText::new(format!("{}:", plain(label))).strong());
                }
                egui::Grid::new(("breakdown", i))
                    .striped(true)
                    .spacing([10.0, 1.0])
                    .show(ui, |ui| {
                        for c in columns {
                            ui.label(RichText::new(&c.label).small().color(MUTED));
                        }
                        ui.end_row();
                        for row in rows {
                            for (cell, c) in row.iter().zip(columns) {
                                let text = coloured(ui, cell);
                                if c.right {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| ui.label(text),
                                    );
                                } else {
                                    ui.label(text);
                                }
                            }
                            ui.end_row();
                        }
                    });
                if let Some(footer) = footer {
                    ui.label(RichText::new(plain(footer)).small().color(MUTED));
                }
            }
        }
    }
}

/// The window's contents: in its window, or in the panel for a harness
/// run. The stats are at most `height` tall.
pub fn contents(ui: &mut Ui, s: &mut Sheet, height: f32) {
    if let Some(problem) = &s.problem {
        super::no_build::show(ui, problem);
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
    if let Some(change) = minion_picker(ui, &info.build) {
        plan = Some(TraderAsk::Edit(change));
    }
    super::look::separator(ui);
    ui.label(
        RichText::new("Hover a stat for Path of Building's breakdown of it.")
            .small()
            .color(MUTED),
    );
    let mut ask_again = false;
    let mut wanted = None;
    let breakdowns = &s.breakdowns;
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
                                let label = ui
                                    .with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let label = ui.label(coloured(ui, &line.label));
                                            // An ailment's line ("Poison DPS",
                                            // "Bleed DPS") gets the debuff's
                                            // symbol, left of it (the layout
                                            // runs right to left).
                                            if let Some(d) =
                                                pricer_core::debuffs::find(&plain(&line.label))
                                            {
                                                let size = super::gem_icons::size_for(
                                                    ui,
                                                    egui::TextStyle::Body,
                                                );
                                                super::gem_icons::paint_debuff(ui, d, size);
                                            }
                                            label
                                        },
                                    )
                                    .inner;
                                let value = ui.label(coloured(ui, value));
                                if let Some(key) = &line.breakdown {
                                    let which = (
                                        line.actor.clone().unwrap_or_else(|| "player".into()),
                                        key.clone(),
                                    );
                                    let hovered = label.union(value);
                                    if hovered.hovered() && !breakdowns.contains_key(&which) {
                                        wanted = Some(which.clone());
                                    }
                                    hovered.on_hover_ui(|ui| {
                                        breakdown_tip(ui, breakdowns.get(&which));
                                    });
                                }
                            }
                            None => {
                                // A note of PoB's, under the stat it's about.
                                ui.label("");
                                let text = plain(&line.label);
                                if line.centred {
                                    // With the symbol of a debuff it names
                                    // ("hits 812.3 + ignite 101.2").
                                    super::gem_icons::debuff_label(
                                        ui,
                                        RichText::new(text).small().color(NOTE),
                                        egui::TextStyle::Small,
                                    );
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
    if wanted.is_some() {
        s.wanted = wanted;
        s.ask_breakdown();
    }
    if plan.is_some() {
        s.plan = plan;
    }
}

/// The main skill's minion and the minion's skill, as PoB's sidebar picks
/// them (a plan change: kept in the skill's gem when saved).
fn minion_picker(ui: &mut Ui, build: &pricer_core::pob::CalcBuild) -> Option<Change> {
    let choices = build.minions.as_ref()?;
    let mut change = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if choices.minions.len() > 1 {
            ui.label(RichText::new("Minion").small().color(MUTED));
            let current = choices
                .minions
                .iter()
                .find(|m| Some(&m.id) == choices.minion.as_ref())
                .map_or("?", |m| m.label.as_str());
            // Searchable: a build raising spectres can list many minions.
            super::dropdown::combo(
                ui,
                "pob minion",
                choices.minions.len(),
                |c| c.selected_text(RichText::new(current).small()),
                |ui, search| {
                    for m in &choices.minions {
                        let on = Some(&m.id) == choices.minion.as_ref();
                        if search
                            .row(ui, on, RichText::new(&m.label).small())
                            .is_some_and(|r| r.picked)
                            && !on
                        {
                            change = Some(Change::Minion {
                                minion: Some(m.id.clone()),
                                skill: None,
                            });
                        }
                    }
                },
            );
        } else if let Some(m) = choices.minions.first() {
            ui.label(
                RichText::new(format!("Minion: {}", m.label))
                    .small()
                    .color(MUTED),
            );
        }
        if choices.skills.len() > 1 {
            ui.label(RichText::new("its skill").small().color(MUTED));
            let at = choices.skill.unwrap_or(1) as usize;
            let current = choices.skills.get(at - 1).map_or("?", String::as_str);
            let icon = super::gem_icons::size_for(ui, egui::TextStyle::Small);
            egui::ComboBox::from_id_salt("pob minion skill")
                .selected_text((
                    super::gem_icons::skill_atom(current, icon),
                    RichText::new(current).small(),
                ))
                .show_ui(ui, |ui| {
                    for (i, name) in choices.skills.iter().enumerate() {
                        let on = i + 1 == at;
                        if ui
                            .selectable_label(
                                on,
                                (
                                    super::gem_icons::skill_atom(name, icon),
                                    RichText::new(name).small(),
                                ),
                            )
                            .clicked()
                            && !on
                        {
                            change = Some(Change::Minion {
                                minion: None,
                                skill: Some(i as u32 + 1),
                            });
                        }
                    }
                })
                .response
                .on_hover_text("The minion's skill Path of Building works the numbers out for");
        } else if let Some(name) = choices.skills.first() {
            super::gem_icons::skill_label_small(
                ui,
                name,
                RichText::new(format!("using {name}")).small().color(MUTED),
            );
        }
    });
    change
}

/// The red "Planned changes not saved" line with its Save plan and Drop
/// plan buttons; a press goes into `edits` for the app to send.
pub(super) fn plan_buttons(ui: &mut Ui, text: &str, edits: &mut Vec<TraderAsk>) {
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(BAD, text);
        if ui
            .small_button("Save plan")
            .on_hover_text("Write the plan into the build's file")
            .clicked()
        {
            edits.push(TraderAsk::Save { anyway: false });
        }
        if ui
            .small_button("Drop plan")
            .on_hover_text("Back to the build as its file has it")
            .clicked()
        {
            edits.push(TraderAsk::DropPlan);
        }
    });
}
