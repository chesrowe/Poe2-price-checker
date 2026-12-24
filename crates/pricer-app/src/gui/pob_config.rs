//! The Configuration window: Path of Building's Configuration tab for the
//! character being played. PoB (in the `pob-calc` helper) says which
//! options apply to the build, as its tab shows them
//! (`pricer_core::pob_config`): the enemy's conditions (poisoned,
//! bleeding, blinded...), charges, buffs, the boss, quest rewards. An
//! option set here is kept for good: saved to the character's build at
//! once (unless a plan is open: it joins the plan), and every PoB number
//! in the app follows it.
//!
//! The window asks; the app does: [`PobConfig::take_asks`] are the
//! helper's jobs, [`PobConfig::take_sets`] the options set, and the
//! answers come back through [`PobConfig::answered`].

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::pob::{Change, CustomModGroup};
use pricer_core::pob_config::{ConfigInfo, ConfigOption};
use serde_json::{Value, json};

use super::panel::{BAD, MUTED};
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Configuration";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const POB_CONFIG: u64 = 1 << 56;

/// An option set away from its default (PoB's blue border).
const SET: Color32 = Color32::from_rgb(115, 147, 179);

pub struct PobConfig {
    pub open: bool,
    info: Option<Result<ConfigInfo, String>>,
    asking: Option<u64>,
    next: u64,
    asks: Vec<(u64, TraderAsk)>,
    /// Options set in the window, for the app to send.
    sets: Vec<Change>,
    /// Options sent and not yet answered.
    pub setting: usize,
    /// The last set that failed.
    pub failed: Option<String>,
    pub problem: Option<String>,
    stale: bool,
    skill: Option<String>,
    pub picked_skill: Option<String>,
    /// A patch ticked on or off here, for the app to keep (`pob_patches_off`).
    pub patch_toggled: Option<(String, bool)>,
    /// A patch was in use when the list was last drawn.
    patches_used: bool,
    pub whose: Option<String>,
    pub mismatch: Option<String>,
    /// Only options whose label holds this (PoB's search box).
    find: String,
    /// The Custom Modifiers as edited here (sent when a box is left), and
    /// as the build last held them.
    custom: Vec<CustomModGroup>,
    custom_held: Vec<CustomModGroup>,
    /// A text box in the window has the keyboard (the window takes it from
    /// the game while one is typed in), and whether it was given it.
    pub typing: bool,
    pub keyboard: bool,
}

impl PobConfig {
    pub fn new() -> PobConfig {
        PobConfig {
            open: false,
            info: None,
            asking: None,
            next: 0,
            asks: Vec::new(),
            sets: Vec::new(),
            setting: 0,
            failed: None,
            problem: None,
            stale: false,
            skill: None,
            picked_skill: None,
            patch_toggled: None,
            patches_used: false,
            whose: None,
            mismatch: None,
            find: String::new(),
            custom: Vec::new(),
            custom_held: Vec::new(),
            typing: false,
            keyboard: false,
        }
    }

    pub fn configure(&mut self, config: &pricer_core::Config) {
        let skill = config.pob_skill.trim().to_owned();
        if self.skill.as_ref().is_some_and(|s| *s != skill) {
            self.build_changed(false);
        }
        self.skill = Some(skill);
    }

    pub fn refresh(&mut self) {
        if self.asking.is_some() {
            return;
        }
        self.next += 1;
        let id = crate::pob_calc::TRADER | POB_CONFIG | self.next;
        self.asking = Some(id);
        self.asks.push((id, TraderAsk::Config));
    }

    pub fn wants_info(&self) -> bool {
        self.info.is_none() && self.asking.is_none() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed. The old
    /// options stay shown until the new ones come.
    /// The build was saved, switched, or its plan changed: asked again.
    /// For another build (`other_build`), custom modifiers typed and not
    /// yet sent go: they were the old build's. (Audit: they stayed, and
    /// were sent into the build switched to.)
    pub fn build_changed(&mut self, other_build: bool) {
        if other_build {
            self.custom.clear();
            self.custom_held.clear();
            self.sets.clear();
        }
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

    pub fn take_sets(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.sets)
    }

    /// An option set was done (or wasn't).
    pub fn set_answered(&mut self, answer: &Result<TraderAnswer, String>) {
        self.setting = self.setting.saturating_sub(1);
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
            Ok(TraderAnswer::Config(info)) => {
                let held: Vec<CustomModGroup> =
                    info.custom_mods.iter().map(|g| g.group()).collect();
                // Edits not yet sent stay; otherwise the build's own.
                if self.custom == self.custom_held {
                    self.custom = held.clone();
                }
                self.custom_held = held;
                Ok(info)
            }
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        });
    }

    pub fn settled(&self) -> bool {
        self.asking.is_none()
            && self.asks.is_empty()
            && self.sets.is_empty()
            && self.setting == 0
            && !(self.open && self.info.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness: each section's options by
    /// their var, as their value reads; the ones set away from default.
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            "find": self.find,
            "asking": self.asking.is_some(),
            "setting": self.setting,
            "failed": self.failed,
            "problem": self.problem,
            "whose": self.whose,
            "mismatch": self.mismatch,
        });
        match &self.info {
            Some(Ok(info)) => {
                let mut sections = serde_json::Map::new();
                let mut changed = Vec::new();
                for s in &info.sections {
                    let mut options = serde_json::Map::new();
                    for o in &s.options {
                        options.insert(o.var.clone(), json!(o.shown()));
                        if o.changed() {
                            changed.push(o.var.clone());
                        }
                    }
                    sections.insert(s.section.clone(), Value::Object(options));
                }
                v["skill"] = json!(info.build.main_name());
                v["planned"] = json!(info.edits.unsaved);
                v["sections"] = Value::Object(sections);
                v["changed"] = json!(changed);
                v["custom_mods"] = json!(info.custom_mods);
                v["patches"] = json!(info.patches);
            }
            Some(Err(e)) => v["error"] = json!(e),
            None => {}
        }
        v
    }
}

pub const MIN_SIZE: [f32; 2] = [380.0, 300.0];

pub fn window(
    ctx: &egui::Context,
    c: &mut PobConfig,
    fold: &mut super::title_bar::Fold,
) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard (but while a box is typed in).
        .with_active(false)
        .with_inner_size([460.0, 820.0])
        .with_min_inner_size(fold.least(MIN_SIZE));
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("pob_config"),
            builder,
            |ui, _class| {
                let bar = super::title_bar::show(ui, WINDOW_TITLE, fold);
                if bar.closed {
                    c.open = false;
                    return;
                }
                if bar.folded {
                    // No box to type in: the game gets the keyboard back.
                    c.typing = false;
                    return;
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    super::look::across(ui, |ui| contents(ui, c, f32::INFINITY))
                });
                super::title_bar::resize_edges(ui);
                c.typing = ui.ctx().text_edit_focused();
            },
        )
    });
    hold
}

/// One option's row: its label (PoB's tooltip on hover), its control, and
/// a reset when it's set away from its default. The new value, if set.
fn option_row(ui: &mut Ui, o: &ConfigOption) -> Option<Option<Value>> {
    let mut set = None;
    let colour = if o.unused {
        BAD
    } else if o.changed() {
        SET
    } else {
        ui.visuals().text_color()
    };
    // An option about the enemy ("Is the enemy Poisoned?": PoB's var says
    // so, `conditionEnemyPoisoned`) gets the debuff's symbol before it
    // (Ches: debuffs put on enemies are drawn with their symbol). One
    // about you ("Are you Shocked?") doesn't: that's no enemy's debuff.
    let text = RichText::new(&o.label).color(colour);
    let mut label = if o.var.to_lowercase().contains("enemy") {
        super::gem_icons::debuff_label(ui, text, egui::TextStyle::Body)
    } else {
        ui.label(text)
    };
    if let Some(tip) = &o.tooltip {
        label = label.on_hover_text(tip);
    }
    if o.unused {
        label.on_hover_text("Set, though Path of Building says it doesn't apply to your build now");
    }
    ui.horizontal(|ui| {
        match o.kind.as_str() {
            "check" => {
                let mut on = o.on();
                let r = ui.checkbox(&mut on, "");
                // Named by its option, for screen readers and the harness.
                r.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &o.label)
                });
                if r.changed() {
                    set = Some(Some(json!(on)));
                }
            }
            "list" => {
                let choices = o.list.as_deref().unwrap_or_default();
                super::dropdown::combo(
                    ui,
                    ("pob-config", &o.var),
                    choices.len(),
                    |c| c.selected_text(o.shown()).height(400.0),
                    |ui, search| {
                        let now = o.current();
                        for choice in choices {
                            let on = now.is_some_and(|v| *v == choice.val)
                                || now.and_then(Value::as_f64).is_some_and(|x| {
                                    choice.val.as_f64().is_some_and(|y| (x - y).abs() < 1e-9)
                                });
                            if search.row(ui, on, &choice.label).is_some_and(|r| r.picked) && !on {
                                set = Some(Some(choice.val.clone()));
                            }
                        }
                    },
                );
            }
            "count" | "integer" | "countAllowZero" | "float" => {
                let id = ui.make_persistent_id(("pob-config-number", &o.var));
                // The number being dragged, sent once let go.
                let mut n: f64 = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| o.number());
                let float = o.kind == "float";
                let mut drag = egui::DragValue::new(&mut n).speed(if float { 0.1 } else { 1.0 });
                if !float {
                    drag = drag.max_decimals(0);
                }
                if matches!(o.kind.as_str(), "count" | "countAllowZero") {
                    drag = drag.range(0.0..=f64::MAX);
                }
                let r = ui.add(drag);
                if r.dragged() || r.has_focus() {
                    ui.data_mut(|d| d.insert_temp(id, n));
                }
                if r.drag_stopped() || r.lost_focus() || (r.changed() && !r.dragged()) {
                    ui.data_mut(|d| d.remove::<f64>(id));
                    if (n - o.number()).abs() > 1e-9 {
                        set = Some(Some(if float {
                            json!(n)
                        } else {
                            json!(n.round() as i64)
                        }));
                    }
                }
                for (text, step) in [("-", -1.0), ("+", 1.0)] {
                    if ui.small_button(text).clicked() {
                        let mut v = o.number() + step;
                        if matches!(o.kind.as_str(), "count" | "countAllowZero") {
                            v = v.max(0.0);
                        }
                        set = Some(Some(if float {
                            json!(v)
                        } else {
                            json!(v.round() as i64)
                        }));
                    }
                }
            }
            _ => {
                ui.label(RichText::new(o.shown()).color(MUTED))
                    .on_hover_text("The app can't change this kind of option yet");
            }
        }
        if o.changed()
            && ui
                .small_button("Reset")
                .on_hover_text("Back to Path of Building's default")
                .clicked()
        {
            set = Some(None);
        }
    });
    set
}

/// PoB's Custom Modifiers box: groups of mod lines (one per line, as on
/// an item) added to the character while their group is on. A title or
/// lines are sent once their box is left; a tick, a new or removed group
/// at once. Lines PoB can't read are listed under their group.
fn custom_mods(
    ui: &mut Ui,
    groups: &mut Vec<CustomModGroup>,
    held: &[CustomModGroup],
    info: &ConfigInfo,
) -> Option<Change> {
    let mut send = false;
    let mut remove = None;
    let on = groups
        .iter()
        .filter(|g| g.enabled && !g.text.trim().is_empty())
        .count();
    let title = if on > 0 {
        format!("Custom Modifiers ({on} on)")
    } else {
        "Custom Modifiers".to_owned()
    };
    egui::CollapsingHeader::new(RichText::new(title).strong())
        .id_salt("pob-config-custom")
        .default_open(on > 0)
        .show(ui, |ui| {
            ui.label(
                RichText::new(
                    "Mods Path of Building adds to your character, one per line, as an \
                     item's (e.g. +100 to maximum Life).",
                )
                .small()
                .color(MUTED),
            );
            let only = groups.len() == 1;
            for (i, g) in groups.iter_mut().enumerate() {
                ui.push_id(("pob-config-custom", i), |ui| {
                    ui.horizontal(|ui| {
                        let r = ui.checkbox(&mut g.enabled, "");
                        r.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::CheckBox,
                                true,
                                g.enabled,
                                format!("{} on", g.title),
                            )
                        });
                        if r.changed() {
                            send = true;
                        }
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut g.title)
                                .hint_text("Group name")
                                .desired_width(180.0),
                        );
                        if r.lost_focus() {
                            send = true;
                        }
                        if !(only && g.text.is_empty())
                            && ui
                                .small_button("Remove")
                                .on_hover_text("Remove this group and its mods")
                                .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                    let r = ui.add(
                        egui::TextEdit::multiline(&mut g.text)
                            .hint_text("+100 to maximum Life")
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                    if r.lost_focus() {
                        send = true;
                    }
                    // What PoB made of the lines last sent.
                    if let Some(read) = info.custom_mods.get(i)
                        && held.get(i).is_some_and(|h| h.text == g.text)
                    {
                        for line in read.unread() {
                            ui.colored_label(
                                BAD,
                                RichText::new(format!("Path of Building can't read: {line}"))
                                    .small(),
                            );
                        }
                    }
                });
                ui.add_space(4.0);
            }
            if ui.button("Add a group").clicked() {
                groups.push(CustomModGroup {
                    title: format!("Group {}", groups.len() + 1),
                    enabled: true,
                    text: String::new(),
                });
                send = true;
            }
        });
    if let Some(i) = remove {
        groups.remove(i);
        send = true;
    }
    (send && groups.as_slice() != held).then(|| Change::CustomMods {
        groups: groups.clone(),
    })
}

/// The app's patches to Path of Building: lines PoB doesn't read yet
/// (Ambushing, Darkness, Shades), each with a tick box and the build's
/// lines it reads now. A patch steps aside by itself where PoB reads a
/// line on its own. Gives a patch ticked on or off.
fn patches(ui: &mut Ui, info: &ConfigInfo, was_used: &mut bool) -> Option<(String, bool)> {
    if info.patches.is_empty() {
        return None;
    }
    let mut toggled = None;
    let used = info
        .patches
        .iter()
        .filter(|p| p.on && !p.aside && !p.lines.is_empty())
        .count();
    let title = if used > 0 {
        format!("The app's patches to Path of Building ({used} in use)")
    } else {
        "The app's patches to Path of Building".to_owned()
    };
    egui::CollapsingHeader::new(RichText::new(title).strong())
        .id_salt("pob-config-patches")
        .default_open(used > 0)
        // Opened once a patch comes into use (egui keeps a header's state
        // by its id, from when it was first drawn); then left as it is.
        .open((used > 0 && !*was_used).then_some(true))
        .show(ui, |ui| {
            ui.label(
                RichText::new(
                    "Lines Path of Building doesn't read yet, read by the app until it does. \
                     A patch steps aside by itself once Path of Building handles its lines.",
                )
                .small()
                .color(MUTED),
            );
            for p in &info.patches {
                ui.push_id(("pob-config-patch", &p.name), |ui| {
                    let mut on = p.on;
                    let r = ui.checkbox(&mut on, RichText::new(&p.label).strong());
                    r.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::CheckBox,
                            true,
                            on,
                            format!("Patch {}", p.label),
                        )
                    });
                    if r.changed() {
                        toggled = Some((p.name.clone(), on));
                    }
                    if !p.about.is_empty() {
                        ui.label(RichText::new(&p.about).small().color(MUTED));
                    }
                    if p.aside {
                        ui.label(
                            RichText::new("Path of Building handles this now: not used.")
                                .small()
                                .color(MUTED),
                        );
                    } else if p.on {
                        if p.lines.is_empty() {
                            ui.label(
                                RichText::new("None of your build's lines.")
                                    .small()
                                    .color(MUTED),
                            );
                        }
                        for line in &p.lines {
                            ui.label(RichText::new(format!("Reads: {line}")).small());
                        }
                    }
                });
                ui.add_space(4.0);
            }
        });
    *was_used = used > 0;
    toggled
}

pub fn contents(ui: &mut Ui, c: &mut PobConfig, height: f32) {
    if let Some(problem) = &c.problem {
        super::no_build::show(ui, problem);
        return;
    }
    let working = c.asking.is_some() || c.setting > 0;
    let info = match &c.info {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is reading your build's configuration...");
            });
            return;
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            if ui.button("Try again").clicked() {
                c.info = None;
                c.refresh();
            }
            return;
        }
        Some(Ok(info)) => info,
    };
    ui.horizontal_wrapped(|ui| {
        if let Some(whose) = &c.whose {
            ui.label(
                RichText::new(format!("Path of Building's configuration for {whose}."))
                    .color(MUTED),
            );
        }
        if working {
            ui.spinner();
        }
    });
    if let Some(m) = &c.mismatch {
        ui.colored_label(BAD, m);
    }
    ui.label(
        RichText::new(if info.edits.unsaved {
            "A plan is open: options set here join it (saved with it, or dropped with it)."
        } else {
            "Options set here are saved to your build at once, and every Path of Building \
             number in the app follows them."
        })
        .small()
        .color(MUTED),
    );
    if let Some(e) = &c.failed {
        ui.colored_label(BAD, format!("Not set: {e}"));
    }
    if let Some(skill) = super::panel::skill_picker(ui, &info.build) {
        c.picked_skill = Some(skill);
    }
    ui.horizontal(|ui| {
        ui.label("Find:");
        ui.add(
            egui::TextEdit::singleline(&mut c.find)
                .hint_text("an option, e.g. blinded")
                .desired_width(200.0),
        );
        if !c.find.is_empty() && ui.small_button("Clear").clicked() {
            c.find.clear();
        }
    });
    super::look::separator(ui);
    let find = c.find.trim().to_lowercase();
    let mut sets = Vec::new();
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for s in &info.sections {
                let options: Vec<&ConfigOption> = s
                    .options
                    .iter()
                    .filter(|o| find.is_empty() || o.label.to_lowercase().contains(&find))
                    .collect();
                if options.is_empty() {
                    continue;
                }
                let changed = s.options.iter().filter(|o| o.changed()).count();
                let title = if changed > 0 {
                    format!("{} ({changed} set)", s.section)
                } else {
                    s.section.clone()
                };
                egui::CollapsingHeader::new(RichText::new(title).strong())
                    .id_salt(("pob-config-section", &s.section))
                    .default_open(s.col != Some(3))
                    .open((!find.is_empty()).then_some(true))
                    .show(ui, |ui| {
                        egui::Grid::new(("pob-config-grid", &s.section))
                            .num_columns(2)
                            .spacing([10.0, 3.0])
                            .striped(true)
                            .show(ui, |ui| {
                                for o in options {
                                    if let Some(value) = option_row(ui, o) {
                                        sets.push(Change::Config {
                                            var: o.var.clone(),
                                            value,
                                        });
                                    }
                                    ui.end_row();
                                }
                            });
                    });
            }
            if (find.is_empty() || "custom modifiers".contains(&find))
                && let Some(change) = custom_mods(ui, &mut c.custom, &c.custom_held, info)
            {
                sets.push(change);
            }
            if (find.is_empty() || "patches".contains(&find))
                && let Some(t) = patches(ui, info, &mut c.patches_used)
            {
                c.patch_toggled = Some(t);
            }
        });
    if !sets.is_empty() {
        c.failed = None;
        c.sets.extend(sets);
    }
}
