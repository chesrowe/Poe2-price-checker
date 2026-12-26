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
use pricer_core::pob::Change;
use pricer_core::sheet::{Breakdown, Section, SheetInfo, plain, spans};
use serde_json::{Value, json};

use super::panel::{BAD, MUTED};
use crate::build_asks::{About, Came, Hovers, Queue, answer_of};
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
    about: About<SheetInfo>,
    queue: Queue,
    /// The plan's Save or Drop, for the app to ask.
    plan: Option<TraderAsk>,
    /// Why the build can't be used (no PoB build...), from the app.
    pub problem: Option<String>,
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
    breakdowns: Hovers<(String, String), Breakdown>,
}

impl Sheet {
    pub fn new() -> Sheet {
        Sheet {
            open: false,
            about: About::new(),
            queue: Queue::new(SHEET),
            plan: None,
            problem: None,
            skill: None,
            picked_skill: None,
            whose: None,
            mismatch: None,
            breakdowns: Hovers::new(),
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
        self.about.ask(&mut self.queue, TraderAsk::Sheet);
    }

    /// Whether PoB's answer is wanted and not yet asked for.
    pub fn wants_info(&self) -> bool {
        self.about.missing() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed. The old
    /// numbers stay shown until the new ones come.
    pub fn build_changed(&mut self) {
        self.breakdowns.forget();
        if self.about.build_changed(self.open) {
            self.refresh();
        }
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        self.queue.take()
    }

    /// The plan's Save or Drop, when one was clicked.
    pub fn take_plan(&mut self) -> Option<TraderAsk> {
        self.plan.take()
    }

    /// The breakdown of the stat hovered is asked for, if it isn't known
    /// or being worked out (one at a time: the last hovered goes next).
    fn ask_breakdown(&mut self) {
        if !self.about.asking() {
            self.breakdowns
                .ask(&mut self.queue, |(actor, key)| TraderAsk::Breakdown {
                    key: key.clone(),
                    actor: Some(actor.clone()),
                });
        }
    }

    /// PoB answered (or didn't).
    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) {
        if self.breakdowns.waits_for(id) {
            self.breakdowns.came(answer_of!(answer, Breakdown));
            self.ask_breakdown();
            return;
        }
        match self.about.came(id) {
            Came::Another => return,
            Came::Old => {
                if self.open {
                    self.refresh();
                }
                return;
            }
            Came::Now => {}
        }
        self.about.info = Some(answer_of!(answer, Sheet));
    }

    /// Whether nothing is being worked out (a harness's "ready").
    pub fn settled(&self) -> bool {
        !self.about.asking()
            && self.breakdowns.idle()
            && self.queue.is_empty()
            && !(self.open && self.about.info.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness: the lines as shown, without
    /// PoB's colours.
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            "asking": self.about.asking(),
            "problem": self.problem,
            "whose": self.whose,
            "mismatch": self.mismatch,
        });
        match &self.about.info {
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
                    .known()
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
/// What the character's stats are drawn beside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Beside {
    /// Nothing: a window of their own.
    Nothing,
    /// A tab of My character, which says whose build it is; `plan`: and has
    /// the plan's Save and Drop, which are then not drawn twice.
    Tab { plan: bool },
}

/// The symbol the game's own character window draws for a defence, by the
/// name PoB gives the stat (a name in `ui_art.txt`).
fn stat_icon(label: &str) -> Option<&'static str> {
    let label = label.to_lowercase();
    let is = |start: &str| label.starts_with(start);
    Some(if is("fire res") {
        "defence-fire"
    } else if is("cold res") {
        "defence-cold"
    } else if is("lightning res") {
        "defence-lightning"
    } else if is("chaos res") {
        "defence-chaos"
    } else if is("evasion") || is("evade") {
        "defence-evasion"
    } else if is("armour") || is("phys. damage reduction") {
        "defence-armour"
    } else if is("block") || is("spell block") {
        "defence-block"
    } else if is("deflect") {
        "defence-dodge"
    } else {
        return None;
    })
}

pub fn contents(ui: &mut Ui, s: &mut Sheet, height: f32, beside: Beside) {
    if let Some(problem) = &s.problem {
        super::no_build::show(ui, problem);
        return;
    }
    let working = s.about.asking();
    let info = match &s.about.info {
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
                s.about.info = None;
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
    if let Some(whose) = s.whose.as_ref().filter(|_| beside == Beside::Nothing) {
        ui.label(RichText::new(format!("Path of Building's numbers for {whose}.")).color(MUTED));
    }
    if let Some(m) = s.mismatch.as_ref().filter(|_| beside == Beside::Nothing) {
        ui.colored_label(BAD, m);
    }
    if let Some(points) = info.points_text() {
        let label = ui.label(RichText::new(points).small().color(MUTED));
        if let Some(progress) = &info.progress {
            label.on_hover_text(plain(progress));
        }
    }
    let mut plan = None;
    if info.edits.unsaved && beside != (Beside::Tab { plan: true }) {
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
    let breakdowns = s.breakdowns.known();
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
                                            } else if let Some(icon) =
                                                stat_icon(&plain(&line.label))
                                            {
                                                // Bigger than a debuff's symbol:
                                                // these have an empty edge, and
                                                // look as big with it.
                                                let side = (ui
                                                    .text_style_height(&egui::TextStyle::Body)
                                                    * 1.45)
                                                    .round();
                                                super::look::art_icon(ui, icon, side);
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
    if let Some(which) = wanted {
        s.breakdowns.hovered(which);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_defence_has_its_symbol_and_other_stats_none() {
        for (label, icon) in [
            ("Fire Resistance", Some("defence-fire")),
            ("Evasion rating", Some("defence-evasion")),
            ("Block Chance", Some("defence-block")),
            // Damage of a kind isn't a defence against it.
            ("Fire DPS", None),
            ("Total Life", None),
        ] {
            assert_eq!(stat_icon(label), icon, "{label}");
            if let Some(icon) = icon {
                assert!(crate::ui_art::piece(icon).is_some(), "{icon}");
            }
        }
    }
}
