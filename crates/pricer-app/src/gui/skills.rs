//! The Skills window: Path of Building's Skills tab for the character
//! being played. PoB (in the `pob-calc` helper) lists the build's socket
//! groups and their gems (`pricer_core::pob_skills`); a change made here
//! (a gem added, taken out, levelled, turned off; a group labelled, turned
//! off, counted in Full DPS, added, removed) is made by PoB as its own tab
//! makes it, and kept as the build's plan until saved or dropped, so every
//! PoB number in the app shows what it would do first.
//!
//! Beside the groups, the support gems for the selected group's skill
//! ([`super::gems`]): what each would change, and "Put in" to plan it.
//!
//! The window asks; the app does: [`Skills::take_asks`] are the helper's
//! jobs, [`Skills::take_edits`] the plan's changes, and the answers come
//! back through [`Skills::answered`] and [`Skills::edit_answered`].

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::pob::Change;
use pricer_core::pob_skills::{SkillGem, SkillGroup, SkillsInfo};
use serde_json::{Value, json};

use super::panel::{BAD, MUTED};
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Skills";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const SKILLS: u64 = 1 << 55;

/// How many gems a search lists.
const FOUND: usize = 8;

pub struct Skills {
    pub open: bool,
    info: Option<Result<SkillsInfo, String>>,
    asking: Option<u64>,
    next: u64,
    asks: Vec<(u64, TraderAsk)>,
    /// The plan's changes (and its Save, Drop, Undo, Redo), for the app to send.
    edits: Vec<TraderAsk>,
    /// Sent and not yet answered.
    pub editing: usize,
    /// The last change PoB refused.
    pub failed: Option<String>,
    pub problem: Option<String>,
    stale: bool,
    skill: Option<String>,
    pub picked_skill: Option<String>,
    pub whose: Option<String>,
    pub mismatch: Option<String>,
    /// The group shown (from 0), and whether one was clicked (until
    /// then, the main skill's).
    selected: usize,
    picked: bool,
    /// The gem search boxes (a gem for the group shown, a new group's
    /// first gem), and the label being typed.
    find: String,
    find_new: String,
    label: Option<(usize, String)>,
    /// A text box has the keyboard (the window takes it from the game
    /// while one is typed in), and whether it was given it.
    pub typing: bool,
    pub keyboard: bool,
}

impl Skills {
    pub fn new() -> Skills {
        Skills {
            open: false,
            info: None,
            asking: None,
            next: 0,
            asks: Vec::new(),
            edits: Vec::new(),
            editing: 0,
            failed: None,
            problem: None,
            stale: false,
            skill: None,
            picked_skill: None,
            whose: None,
            mismatch: None,
            selected: 0,
            picked: false,
            find: String::new(),
            find_new: String::new(),
            label: None,
            typing: false,
            keyboard: false,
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
        let id = crate::pob_calc::TRADER | SKILLS | self.next;
        self.asking = Some(id);
        self.asks.push((id, TraderAsk::Skills));
    }

    pub fn wants_info(&self) -> bool {
        self.info.is_none() && self.asking.is_none() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed. The old groups
    /// stay shown until the new ones come.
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

    pub fn take_edits(&mut self) -> Vec<TraderAsk> {
        std::mem::take(&mut self.edits)
    }

    /// A change to the plan was made (or refused).
    pub fn edit_answered(&mut self, answer: &Result<TraderAnswer, String>) {
        self.editing = self.editing.saturating_sub(1);
        self.failed = answer.as_ref().err().cloned();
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
        self.info = Some(match answer {
            Ok(TraderAnswer::Skills(info)) => {
                if !self.picked || self.selected >= info.groups.len() {
                    self.selected = info.groups.iter().position(|g| g.main).unwrap_or(0);
                }
                Ok(info)
            }
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        });
    }

    pub fn settled(&self) -> bool {
        self.asking.is_none()
            && self.asks.is_empty()
            && self.edits.is_empty()
            && self.editing == 0
            && !(self.open && self.info.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness: each group (title, on, in
    /// Full DPS, main, its gems as "name level/quality", off ones marked).
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            "asking": self.asking.is_some(),
            "editing": self.editing,
            "failed": self.failed,
            "problem": self.problem,
            "whose": self.whose,
            "mismatch": self.mismatch,
            "selected": self.selected,
            "find": self.find,
        });
        match &self.info {
            Some(Ok(info)) => {
                let groups: Vec<Value> = info
                    .groups
                    .iter()
                    .map(|g| {
                        json!({
                            "title": g.title(),
                            "enabled": g.enabled,
                            "full_dps": g.full_dps,
                            "main": g.main,
                            "editable": g.editable(),
                            "gems": g.gems.iter().map(gem_text).collect::<Vec<_>>(),
                        })
                    })
                    .collect();
                v["skill"] = json!(info.build.main_name());
                v["dps"] = json!(info.build.dps);
                v["planned"] = json!(info.edits.unsaved);
                v["groups"] = json!(groups);
                v["catalogue"] = json!(info.catalogue.len());
            }
            Some(Err(e)) => v["error"] = json!(e),
            None => {}
        }
        v
    }
}

/// A gem as the state dump names it: `Brutality I 20/0`, `(off)` after.
fn gem_text(g: &SkillGem) -> String {
    let mut s = format!("{} {}/{}", g.name, g.level, g.quality);
    if !g.enabled {
        s.push_str(" (off)");
    }
    s
}

/// A gem's colour, as PoB draws its name.
fn gem_colour(colour: Option<&str>) -> Color32 {
    match colour {
        Some("str") => Color32::from_rgb(230, 90, 80),
        Some("dex") => Color32::from_rgb(120, 210, 110),
        Some("int") => Color32::from_rgb(110, 150, 240),
        _ => Color32::from_rgb(220, 220, 220),
    }
}

/// Wide enough for the support gems beside the groups.
pub const MIN_SIZE: [f32; 2] = [1000.0, 360.0];

pub fn window(
    ctx: &egui::Context,
    s: &mut Skills,
    g: &mut super::gems::Gems,
) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard (but while a box is typed in).
        .with_active(false)
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size(MIN_SIZE);
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("pob_skills"),
            builder,
            |ui, _class| {
                if super::title_bar::show(ui, WINDOW_TITLE)
                    || ui.ctx().input(|i| i.viewport().close_requested())
                {
                    s.open = false;
                    return;
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    super::look::across(ui, |ui| contents(ui, s, g, f32::INFINITY))
                });
                super::title_bar::resize_edges(ui);
                s.typing = ui.ctx().text_edit_focused();
            },
        )
    });
    hold
}

/// The groups' list: one row each, the main skill's starred, the off ones
/// greyed. The group clicked, if any.
fn group_list(ui: &mut Ui, groups: &[SkillGroup], selected: usize) -> Option<usize> {
    let mut picked = None;
    for (i, g) in groups.iter().enumerate() {
        let mut text = RichText::new(format!("{}{}", if g.main { "★ " } else { "" }, g.title()));
        if !g.enabled {
            text = text.color(MUTED).strikethrough();
        } else if !g.editable() {
            text = text.color(MUTED);
        }
        let r = ui.selectable_label(i == selected, text);
        let r = if g.skills.is_empty() {
            r
        } else {
            r.on_hover_text(g.skills.join(", "))
        };
        if r.clicked() {
            picked = Some(i);
        }
    }
    picked
}

/// A gem's picture beside its name, in points.
pub(super) const ICON: f32 = 20.0;

/// One gem's row: its picture, its name (in its colour), level and quality (- and +),
/// on or off, and Remove. The change made, if any.
fn gem_row(ui: &mut Ui, group: u32, at: u32, g: &SkillGem, editable: bool) -> Option<Change> {
    let mut change = None;
    let mut name = RichText::new(&g.name).color(gem_colour(g.colour.as_deref()));
    if !g.enabled {
        name = name.strikethrough();
    }
    if g.support {
        name = name.italics();
    }
    // One cell of the grid: the picture and the name.
    let r = ui
        .horizontal(|ui| {
            super::gem_icons::show(ui, &g.name, ICON);
            ui.label(name)
        })
        .inner;
    if let Some(e) = &g.error {
        r.on_hover_text(e);
    }
    let gem = |level: Option<u32>, quality: Option<u32>, enabled: Option<bool>| Change::Gem {
        group,
        gem: at,
        level,
        quality,
        enabled,
    };
    ui.add_enabled_ui(editable, |ui| {
        ui.horizontal(|ui| {
            if ui
                .small_button("-")
                .on_hover_text("One level down")
                .clicked()
                && g.level > 1
            {
                change = Some(gem(Some(g.level - 1), None, None));
            }
            ui.label(format!("Lv {}", g.level))
                .on_hover_text(match g.max_level {
                    Some(max) => format!("Level (its usual most: {max})"),
                    None => "Level".to_owned(),
                });
            if ui.small_button("+").on_hover_text("One level up").clicked() {
                change = Some(gem(Some(g.level + 1), None, None));
            }
        });
        ui.horizontal(|ui| {
            if ui.small_button("-").on_hover_text("Less quality").clicked() && g.quality > 0 {
                change = Some(gem(None, Some(g.quality.saturating_sub(5)), None));
            }
            ui.label(format!("{}%", g.quality)).on_hover_text("Quality");
            if ui.small_button("+").on_hover_text("More quality").clicked() {
                change = Some(gem(None, Some((g.quality + 5).min(20)), None));
            }
        });
        let mut on = g.enabled;
        let r = ui.checkbox(&mut on, "");
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, format!("{} on", g.name))
        });
        if r.on_hover_text("Turn the gem on or off").changed() {
            change = Some(gem(None, None, Some(on)));
        }
        if ui
            .small_button("x")
            .on_hover_text(format!("Take {} out", g.name))
            .clicked()
        {
            change = Some(Change::RemoveGem { group, gem: at });
        }
    });
    if let Some(e) = &g.error {
        ui.colored_label(BAD, "!").on_hover_text(e);
    }
    change
}

pub fn contents(ui: &mut Ui, s: &mut Skills, g: &mut super::gems::Gems, height: f32) {
    if let Some(problem) = &s.problem {
        ui.colored_label(BAD, problem);
        return;
    }
    let working = s.asking.is_some() || s.editing > 0;
    let info = match &s.info {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is reading your build's skills...");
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
    let mut edits: Vec<TraderAsk> = Vec::new();
    let mut change = |c: Change| edits.push(TraderAsk::Edit(c));
    ui.horizontal_wrapped(|ui| {
        if let Some(whose) = &s.whose {
            ui.label(RichText::new(format!("Path of Building's skills for {whose}.")).color(MUTED));
        }
        if working {
            ui.spinner();
        }
    });
    if let Some(m) = &s.mismatch {
        ui.colored_label(BAD, m);
    }
    let mut plan = None;
    ui.horizontal_wrapped(|ui| {
        if info.edits.unsaved {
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
        } else {
            ui.label(
                RichText::new(
                    "Changes here are a plan: every Path of Building number in the app \
                     shows them until you save or drop it.",
                )
                .small()
                .color(MUTED),
            );
        }
        if info.edits.undo > 0 && ui.small_button("Undo").clicked() {
            plan = Some(TraderAsk::Undo);
        }
        if info.edits.redo > 0 && ui.small_button("Redo").clicked() {
            plan = Some(TraderAsk::Redo);
        }
    });
    if let Some(e) = &s.failed {
        ui.colored_label(BAD, format!("Not done: {e}"));
    }
    if let Some(skill) = super::panel::skill_picker(ui, &info.build) {
        s.picked_skill = Some(skill);
    }
    super::look::separator(ui);
    // The support gems are for the group shown.
    g.set_group(Some(s.selected as u32 + 1));
    let editable = info
        .groups
        .get(s.selected)
        .is_some_and(SkillGroup::editable);
    let mut put = None;
    // Wide: the support gems beside the groups; narrow (the harness's
    // panel): below them.
    let wide = ui.available_width() >= 1000.0;
    let mut supports = |ui: &mut Ui| {
        egui::ScrollArea::vertical()
            .id_salt("pob-skills-supports")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                put = super::gems::contents(ui, g, f32::INFINITY, editable);
            });
    };
    let mut groups = |ui: &mut Ui| {
        // Beside the supports, both ways: a gem row wider than its half
        // scrolls, never spills into them.
        let area = if wide {
            egui::ScrollArea::both()
        } else {
            egui::ScrollArea::vertical()
        };
        area.id_salt("pob-skills-groups")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.label(RichText::new("Socket groups").strong());
                if let Some(i) = group_list(ui, &info.groups, s.selected) {
                    s.selected = i;
                    s.picked = true;
                    s.label = None;
                }
                super::look::separator(ui);
                if let Some(g) = info.groups.get(s.selected) {
                    let at = s.selected as u32 + 1;
                    let editable = g.editable();
                    ui.label(RichText::new(g.title()).strong().size(15.0));
                    // The group looked at isn't always the skill the numbers
                    // are for (the starred one): say so, and offer to switch.
                    if !g.main
                        && let Some(skill) = g.skills.first()
                    {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Path of Building's numbers are for {}, not this group.",
                                    info.build.main_name().unwrap_or("the starred skill")
                                ))
                                .small()
                                .color(MUTED),
                            );
                            if ui
                                .small_button(format!("Use {skill}"))
                                .on_hover_text(
                                    "Work the numbers out for this group's skill instead",
                                )
                                .clicked()
                            {
                                s.picked_skill = Some(skill.clone());
                            }
                        });
                    }
                    if let Some(source) = &g.source {
                        ui.label(
                            RichText::new(format!(
                                "From {source}: Path of Building doesn't let it be changed."
                            ))
                            .small()
                            .color(MUTED),
                        );
                    }
                    ui.add_enabled_ui(editable, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Label:");
                            let text = match &mut s.label {
                                Some((i, text)) if *i == s.selected => text,
                                _ => {
                                    s.label = Some((s.selected, g.own_label.clone()));
                                    &mut s.label.as_mut().unwrap().1
                                }
                            };
                            let r = ui.add(
                                egui::TextEdit::singleline(text)
                                    .hint_text("none: its first skill's name")
                                    .desired_width(200.0),
                            );
                            if r.lost_focus() && *text != g.own_label {
                                change(Change::Group {
                                    group: at,
                                    enabled: None,
                                    full_dps: None,
                                    label: Some(text.clone()),
                                });
                            }
                        });
                        ui.horizontal(|ui| {
                            let mut on = g.enabled;
                            if ui
                                .checkbox(&mut on, "Enabled")
                                .on_hover_text("Turn the whole group on or off")
                                .changed()
                            {
                                change(Change::Group {
                                    group: at,
                                    enabled: Some(on),
                                    full_dps: None,
                                    label: None,
                                });
                            }
                            let mut full = g.full_dps;
                            if ui
                                .checkbox(&mut full, "Include in Full DPS")
                                .on_hover_text("Count its skills in PoB's Full DPS")
                                .changed()
                            {
                                change(Change::Group {
                                    group: at,
                                    enabled: None,
                                    full_dps: Some(full),
                                    label: None,
                                });
                            }
                            if ui
                                .small_button("Remove group")
                                .on_hover_text("Take the group and its gems out of the build")
                                .clicked()
                            {
                                change(Change::RemoveGroup { group: at });
                            }
                        });
                    });
                    egui::Grid::new("pob-skills-gems")
                        .num_columns(6)
                        .spacing([8.0, 4.0])
                        .striped(true)
                        .show(ui, |ui| {
                            for (n, gem) in g.gems.iter().enumerate() {
                                if let Some(c) = gem_row(ui, at, n as u32 + 1, gem, editable) {
                                    change(c);
                                }
                                ui.end_row();
                            }
                        });
                    if g.gems.is_empty() {
                        ui.label(RichText::new("No gems.").color(MUTED));
                    }
                    if editable {
                        ui.add_space(6.0);
                        if let Some(name) = gem_search(ui, &mut s.find, info, "Add a gem:") {
                            change(Change::AddGem {
                                group: at,
                                name,
                                replace: None,
                            });
                        }
                    }
                }
                super::look::separator(ui);
                ui.label(
                    RichText::new("A new group starts with the gem picked here.")
                        .small()
                        .color(MUTED),
                );
                if let Some(name) = gem_search(ui, &mut s.find_new, info, "New group:") {
                    change(Change::AddGem {
                        group: 0,
                        name,
                        replace: None,
                    });
                    s.selected = info.groups.len();
                    s.picked = true;
                }
            });
    };
    if wide {
        ui.columns(2, |cols| {
            supports(&mut cols[1]);
            groups(&mut cols[0]);
        });
    } else {
        groups(ui);
        super::look::separator(ui);
        supports(ui);
    }
    if let Some(c) = put {
        change(c);
    }
    if let Some(p) = plan {
        edits.push(p);
    }
    if !edits.is_empty() {
        s.failed = None;
        s.edits.extend(edits);
    }
}

/// The gem search: a box, and the gems PoB knows whose name holds what's
/// typed, best first, as buttons. The gem clicked (the box empties).
fn gem_search(ui: &mut Ui, find: &mut String, info: &SkillsInfo, title: &str) -> Option<String> {
    let mut picked = None;
    ui.push_id(title, |ui| {
        ui.horizontal(|ui| {
            ui.label(title);
            ui.add(
                egui::TextEdit::singleline(find)
                    .hint_text("a gem's name, e.g. brutality")
                    .desired_width(220.0),
            );
        });
        for gem in info.find_gems(find, None, FOUND) {
            let mut text = RichText::new(&gem.name).color(gem_colour(gem.colour.as_deref()));
            if gem.support {
                text = text.italics();
            }
            let mut r = ui.button(text);
            if let Some(tags) = &gem.tags {
                r = r.on_hover_text(format!(
                    "{}{tags}",
                    if gem.support { "Support: " } else { "" }
                ));
            }
            if r.clicked() {
                picked = Some(gem.name.clone());
            }
        }
    });
    if picked.is_some() {
        find.clear();
    }
    picked
}
