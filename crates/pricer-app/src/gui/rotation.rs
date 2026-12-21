//! The Skill rotation window: the skills you use in order (Shroud, an
//! Ambushing Viper Strike, Pestilent Volley, Viper's Bite...), and the
//! damage per second of the whole rotation, with what each step adds.
//! Path of Building (in the `pob-calc` helper) works out each step under
//! its own settings, and the rotation is played out over time (see
//! [`pricer_core::rotation`]). Each build's rotation is kept in the cache
//! (`pob-calc/rotations.json`, shared with `poe2-pricer rotation`).
//! Nothing is changed in the build.
//!
//! The window asks; the app does: [`RotationWindow::take_asks`] are the
//! helper's jobs, and their answers come back through
//! [`RotationWindow::answered`].

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText, Ui};
use pricer_core::pack_layout::Preset;
use pricer_core::pob::dps_number;
use pricer_core::rotation::{
    EFFECT_CHOICES, Effect, Kept, Lasts, Poisoned, Rotation, RotationWorked, SERPENT_PARTS, Step,
    setting_label,
};
use serde_json::{Value, json};

use super::craft::stable;
use super::panel::{BAD, MUTED, RISING};
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Skill rotation";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const ROTATION: u64 = 1 << 49;

pub const MIN_SIZE: [f32; 2] = [440.0, 320.0];

pub struct RotationWindow {
    pub open: bool,
    info: Option<Result<RotationWorked, String>>,
    asking: Option<u64>,
    next: u64,
    asks: Vec<(u64, TraderAsk)>,
    pub problem: Option<String>,
    stale: bool,
    pub whose: Option<String>,
    pub mismatch: Option<String>,
    /// The rotation shown, for the build in use.
    pub rotation: Rotation,
    /// The build it is for (its file), and where rotations are kept.
    build: Option<PathBuf>,
    store: Option<PathBuf>,
    kept: Kept,
    /// The name box's text while it's being typed in.
    name_edit: String,
    /// A text box (the name box) has the keyboard focus. The window is
    /// made not to take the keyboard from the game, so the app reads this
    /// each frame and hands the window the keyboard only while it's true,
    /// as the optimizer and the other PoB windows with a box to type in do.
    /// Without it, a click in the name box focused it in egui but Windows
    /// still sent every key to the game: the box couldn't be typed in.
    pub typing: bool,
    /// Whether the window has the keyboard now (`keyboard_while_typing`'s
    /// note of what it last did, so it activates a window only on a change).
    pub keyboard: bool,
    /// The step whose area the pack picture draws (its skill's name).
    area_of: Option<String>,
}

impl RotationWindow {
    pub fn new() -> RotationWindow {
        RotationWindow {
            open: false,
            info: None,
            asking: None,
            next: 0,
            asks: Vec::new(),
            problem: None,
            stale: false,
            whose: None,
            mismatch: None,
            rotation: Rotation::default(),
            build: None,
            store: None,
            kept: Kept::default(),
            name_edit: String::new(),
            typing: false,
            keyboard: false,
            area_of: None,
        }
    }

    /// Where the rotations are kept (read the first time).
    pub fn set_store(&mut self, path: PathBuf) {
        if self.store.as_ref() == Some(&path) {
            return;
        }
        self.kept = crate::rotation::read_kept(&path);
        self.store = Some(path);
    }

    /// The rotation picked for the build at `build`, if it has steps (the
    /// optimizer's rotation goal).
    pub fn picked_for(&self, build: &Path) -> Option<Rotation> {
        self.kept
            .builds
            .get(&crate::rotation::build_key(build))
            .filter(|r| !r.steps.is_empty())
            .cloned()
    }

    /// The build in use: its kept rotation is shown.
    pub fn set_build(&mut self, path: &Path) {
        if self.build.as_deref() == Some(path) {
            return;
        }
        self.build = Some(path.to_owned());
        self.rotation = self
            .kept
            .builds
            .get(&crate::rotation::build_key(path))
            .cloned()
            .unwrap_or_default();
    }

    fn keep(&mut self) {
        let (Some(build), Some(store)) = (&self.build, &self.store) else {
            return;
        };
        let key = crate::rotation::build_key(build);
        self.kept.set_picked(&key, &self.rotation);
        if let Err(e) = crate::rotation::write_kept(store, &self.kept) {
            tracing::warn!(error = format!("{e:#}"), "the rotation not kept");
        }
    }

    /// The build's rotations' names, the one shown first.
    pub fn names(&self) -> Vec<String> {
        match &self.build {
            Some(b) => self.kept.names(&crate::rotation::build_key(b)),
            None => vec![self.rotation.shown_name()],
        }
    }

    /// Another of the build's rotations shown (`New`: a new empty one;
    /// `Remove`: the shown one dropped), kept, and worked out.
    fn switch(&mut self, to: Switch) {
        let Some(build) = &self.build else {
            return;
        };
        let key = crate::rotation::build_key(build);
        self.kept.set_picked(&key, &self.rotation);
        match to {
            Switch::Pick(name) => {
                if !self.kept.pick(&key, &name) {
                    return;
                }
            }
            Switch::New => {
                self.kept.add(&key);
            }
            Switch::Remove => self.kept.remove_picked(&key),
        }
        self.rotation = self.kept.builds.get(&key).cloned().unwrap_or_default();
        self.info = None;
        self.edited();
    }

    pub fn refresh(&mut self) {
        if self.asking.is_some() {
            self.stale = true;
            return;
        }
        self.next += 1;
        let id = crate::pob_calc::TRADER | ROTATION | self.next;
        self.asking = Some(id);
        self.asks
            .push((id, TraderAsk::Rotation(self.rotation.clone())));
    }

    pub fn wants_info(&self) -> bool {
        self.info.is_none() && self.asking.is_none() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed.
    pub fn build_changed(&mut self) {
        if self.open {
            self.refresh();
        } else {
            self.info = None;
        }
    }

    /// The rotation was changed here: kept, and worked out again.
    fn edited(&mut self) {
        self.keep();
        self.refresh();
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        std::mem::take(&mut self.asks)
    }

    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) {
        if self.asking != Some(id) {
            return;
        }
        self.asking = None;
        if std::mem::take(&mut self.stale) {
            self.refresh();
            return;
        }
        self.info = Some(match answer {
            Ok(TraderAnswer::Rotation(w)) => Ok(*w),
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        });
    }

    pub fn settled(&self) -> bool {
        self.asking.is_none()
            && self.asks.is_empty()
            && !(self.open && self.info.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness.
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            "asking": self.asking.is_some(),
            "problem": self.problem,
            "whose": self.whose,
            "name": self.rotation.shown_name(),
            "names": self.names(),
            "steps": self.rotation.steps.iter().map(Step::label).collect::<Vec<_>>(),
            "filler": self.rotation.filler,
            "filler_unpoisoned": self.rotation.filler_unpoisoned,
            "wait": self.rotation.wait,
            "no_triggers": self.rotation.no_triggers,
            "pack": self.rotation.pack(),
            "layout": self.rotation.layout.map(|l| l.label()),
            "area_of": self.area_of,
            "serpent_targets": self.rotation.serpent_targets,
            "serpent_threshold": self.rotation.serpent_threshold,
            "kills": self.rotation.kills,
            "enemy_life": self.rotation.enemy_life,
            "tough": self.rotation.tough,
            "typing": self.typing,
        });
        match &self.info {
            Some(Ok(w)) => {
                v["skills"] = json!(w.build.skills.iter().map(|s| &s.name).collect::<Vec<_>>());
                v["worked_problem"] = json!(w.problem);
                if let Some(r) = &w.result {
                    v["dps"] = json!(r.dps);
                    v["pack_dps"] = json!(r.pack_dps);
                    v["first_cycle_dps"] = json!(r.first_cycle_dps);
                    v["cycle_seconds"] = json!(r.cycle_seconds);
                    v["waiting"] = json!(r.waiting);
                    v["result_kills"] = json!(r.kills);
                    v["one_target"] = json!(r.one_target);
                    v["rows"] = json!(
                        r.steps
                            .iter()
                            .map(|s| json!({
                                "label": s.label,
                                "uses": s.uses_per_cycle,
                                "hit": s.hit,
                                "hit_dps": s.hit_dps,
                                "ailment_dps": s.ailment_dps,
                                "pack_dps": s.pack_dps,
                                "reached": s.reached,
                                "radius": s.radius,
                            "conditions": s.conditions,
                            }))
                            .collect::<Vec<_>>()
                    );
                }
            }
            Some(Err(e)) => v["error"] = json!(e),
            None => {}
        }
        v
    }
}

pub fn window(ctx: &egui::Context, r: &mut RotationWindow) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard, but while the name box is typed in
        // (`typing`, acted on by the app's `keyboard_while_typing`).
        .with_active(false)
        .with_inner_size([640.0, 620.0])
        .with_min_inner_size(MIN_SIZE);
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("rotation"),
            builder,
            |ui, _class| {
                if super::title_bar::show(ui, WINDOW_TITLE)
                    || ui.ctx().input(|i| i.viewport().close_requested())
                {
                    r.open = false;
                    return;
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    super::look::across(ui, |ui| contents(ui, r, f32::INFINITY))
                });
                super::title_bar::resize_edges(ui);
                r.typing = ui.ctx().text_edit_focused();
            },
        )
    });
    hold
}

/// A change asked for from a step's row.
enum RowChange {
    Up(usize),
    Down(usize),
    Remove(usize),
    Edited,
}

fn poisoned_label(p: Poisoned) -> &'static str {
    match p {
        Poisoned::Auto => "enemy Poisoned: as it is then",
        Poisoned::Yes => "enemy Poisoned: always",
        Poisoned::No => "enemy Poisoned: never",
    }
}

/// One step's row: its skill and settings, and buttons to move it.
fn step_row(
    ui: &mut Ui,
    i: usize,
    count: usize,
    step: &mut Step,
    skills: &[String],
    parts: &[String],
    pack: u32,
) -> Option<RowChange> {
    let mut change = None;
    stable(ui, ("rotation-step", i), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{}.", i + 1)).strong());
            let shown = step.skill.clone();
            let icon = super::gem_icons::size_for(ui, egui::TextStyle::Body);
            super::dropdown::combo(
                ui,
                ("rotation-skill", i),
                skills.len(),
                |c| c.selected_text((super::gem_icons::skill_atom(&shown, icon), shown.clone())),
                |ui, search| {
                    for s in skills {
                        if search
                            .skill_row(ui, step.skill == *s, s, s.as_str())
                            .is_some_and(|r| r.picked)
                            && step.skill != *s
                        {
                            *step = Step::new(s);
                            change = Some(RowChange::Edited);
                        }
                    }
                },
            );
            if parts.len() > 1 {
                let now = step.part.unwrap_or(1) as usize;
                egui::ComboBox::from_id_salt(("rotation-part", i))
                    .selected_text(parts.get(now - 1).cloned().unwrap_or_default())
                    .show_ui(ui, |ui| {
                        for (p, name) in parts.iter().enumerate() {
                            if ui.selectable_label(now == p + 1, name).clicked() {
                                step.part = Some(p as u32 + 1);
                                change = Some(RowChange::Edited);
                            }
                        }
                    });
            }
            if ui
                .small_button("-")
                .on_hover_text("Used once fewer in a row")
                .clicked()
                && step.times > 1
            {
                step.times -= 1;
                change = Some(RowChange::Edited);
            }
            ui.label(format!("x{}", step.times));
            if ui
                .small_button("+")
                .on_hover_text("Used once more in a row")
                .clicked()
            {
                step.times += 1;
                change = Some(RowChange::Edited);
            }
            if i > 0 && ui.small_button("Up").on_hover_text("Earlier").clicked() {
                change = Some(RowChange::Up(i));
            }
            if i + 1 < count && ui.small_button("Down").on_hover_text("Later").clicked() {
                change = Some(RowChange::Down(i));
            }
            if ui.small_button("Remove").clicked() {
                change = Some(RowChange::Remove(i));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_space(18.0);
            if ui
                .checkbox(&mut step.ambush, "Always Ambushing")
                .on_hover_text(
                    "Its hit is Ambushing whatever came before (without this, it Ambushes \
                     when an earlier step, such as Shroud, left Stealth for it)",
                )
                .changed()
            {
                change = Some(RowChange::Edited);
            }
            // Poisoned's symbol beside the words, in the box and the list
            // (Ches: every enemy debuff drawn with its symbol).
            let icon = super::gem_icons::size_for(ui, egui::TextStyle::Body);
            let poisoned = || super::gem_icons::debuff_atoms("Poisoned", icon);
            egui::ComboBox::from_id_salt(("rotation-poisoned", i))
                .selected_text((poisoned(), poisoned_label(step.poisoned)))
                .show_ui(ui, |ui| {
                    for p in [Poisoned::Auto, Poisoned::Yes, Poisoned::No] {
                        if ui
                            .selectable_label(step.poisoned == p, (poisoned(), poisoned_label(p)))
                            .clicked()
                        {
                            step.poisoned = p;
                            change = Some(RowChange::Edited);
                        }
                    }
                });
            if ui
                .checkbox(
                    &mut step.necrotic,
                    (
                        super::gem_icons::debuff_atoms("Necrotic Poison", icon),
                        "Turns poison Necrotic",
                    ),
                )
                .on_hover_text(
                    "As Viper's Bite: the target's regular poisons become Necrotic \
                     (no limit) and last again",
                )
                .changed()
            {
                change = Some(RowChange::Edited);
            }
            if ui
                .checkbox(&mut step.free, "Triggered")
                .on_hover_text("Another skill triggers it (Virulent Burst): it takes no time")
                .changed()
            {
                change = Some(RowChange::Edited);
            }
        });
        if pack > 1 && pack_row(ui, i, step, pack) {
            change = Some(RowChange::Edited);
        }
        if effects_row(ui, i, step) {
            change = Some(RowChange::Edited);
        }
    });
    change
}

/// "the whole pack" for 0, else the count.
fn enemies_label(n: u32, whole: &str) -> String {
    match n {
        0 => whole.to_owned(),
        1 => "1 enemy".to_owned(),
        n => format!("{n} enemies"),
    }
}

/// With a pack: how many enemies the step reaches, and spreads poison to.
fn pack_row(ui: &mut Ui, i: usize, step: &mut Step, pack: u32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_space(18.0);
        ui.label("Reaches")
            .on_hover_text("How many enemies of the pack its hit and ailments land on");
        egui::ComboBox::from_id_salt(("rotation-targets", i))
            .selected_text(enemies_label(step.targets, "the whole pack"))
            .show_ui(ui, |ui| {
                for n in (1..pack).chain([0]) {
                    let label = enemies_label(n, "the whole pack");
                    if ui.selectable_label(step.targets == n, label).clicked() {
                        step.targets = n;
                        changed = true;
                    }
                }
            });
        ui.label("Spreads poison to").on_hover_text(
            "As Pestilent Volley's gas: the main target's strongest poison lands on \
             other enemies as Necrotic Poison",
        );
        let now = match step.spread {
            None => "nobody".to_owned(),
            Some(n) => enemies_label(n, "the rest of the pack"),
        };
        egui::ComboBox::from_id_salt(("rotation-spread", i))
            .selected_text(now)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(step.spread.is_none(), "nobody")
                    .clicked()
                {
                    step.spread = None;
                    changed = true;
                }
                for n in (1..pack.saturating_sub(1)).chain([0]) {
                    let label = enemies_label(n, "the rest of the pack");
                    if ui.selectable_label(step.spread == Some(n), label).clicked() {
                        step.spread = Some(n);
                        changed = true;
                    }
                }
            });
    });
    changed
}

/// How long a condition lasts, as the window offers it.
const LASTS_CHOICES: &[Lasts] = &[
    Lasts::NextAttack,
    Lasts::Seconds(2.0),
    Lasts::Seconds(4.0),
    Lasts::Seconds(6.0),
    Lasts::Seconds(8.0),
    Lasts::AfterNextAttack(4.0),
];

/// What the step leaves for the steps after it: each condition, how long
/// it lasts, and one to add. True if anything changed.
fn effects_row(ui: &mut Ui, i: usize, step: &mut Step) -> bool {
    let mut changed = false;
    // One line per effect, so a long list never wraps a name away from its
    // dropdown.
    let mut gone = None;
    for (e, effect) in step.effects.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            let then = if e == 0 { "Then:" } else { "and:" };
            ui.label(RichText::new(then).color(MUTED))
                .on_hover_text("What this step leaves for the steps after it");
            super::gem_icons::debuff_label(
                ui,
                setting_label(&effect.setting),
                egui::TextStyle::Body,
            );
            egui::ComboBox::from_id_salt(("rotation-lasts", i, e))
                .selected_text(effect.lasts.label())
                .show_ui(ui, |ui| {
                    for l in LASTS_CHOICES {
                        if ui.selectable_label(effect.lasts == *l, l.label()).clicked() {
                            effect.lasts = *l;
                            changed = true;
                        }
                    }
                });
            if ui
                .small_button("x")
                .on_hover_text("It leaves this no more")
                .clicked()
            {
                gone = Some(e);
            }
        });
    }
    if let Some(e) = gone {
        step.effects.remove(e);
        changed = true;
    }
    ui.horizontal(|ui| {
        ui.add_space(18.0);
        if step.effects.is_empty() {
            ui.label(RichText::new("Then:").color(MUTED))
                .on_hover_text("What this step leaves for the steps after it");
        }
        egui::ComboBox::from_id_salt(("rotation-effect-add", i))
            .selected_text("leaves...")
            .show_ui(ui, |ui| {
                for (setting, label) in EFFECT_CHOICES {
                    if step.effects.iter().any(|e| e.setting == *setting) {
                        continue;
                    }
                    let icon = super::gem_icons::size_for(ui, egui::TextStyle::Body);
                    let row = (super::gem_icons::debuff_atoms(label, icon), *label);
                    if ui.selectable_label(false, row).clicked() {
                        step.effects.push(Effect {
                            setting: (*setting).to_owned(),
                            lasts: Lasts::Seconds(4.0),
                        });
                        changed = true;
                    }
                }
            });
    });
    changed
}

/// Which of the build's rotations to show next.
enum Switch {
    Pick(String),
    New,
    Remove,
}

/// The build's rotations: which is shown, its name, a new one, removing it.
fn rotations_row(ui: &mut Ui, r: &mut RotationWindow) {
    let names = r.names();
    let mut switch = None;
    ui.horizontal(|ui| {
        ui.label("Rotation:");
        egui::ComboBox::from_id_salt("rotation-pick")
            .selected_text(r.rotation.shown_name())
            .show_ui(ui, |ui| {
                for (i, name) in names.iter().enumerate() {
                    if ui.selectable_label(i == 0, name).clicked() && i > 0 {
                        switch = Some(Switch::Pick(name.clone()));
                    }
                }
            })
            .response
            .on_hover_text("Each character can keep several rotations (mapping, bossing...)");
        let id = ui.make_persistent_id("rotation-name");
        if !ui.memory(|m| m.has_focus(id)) {
            r.name_edit = r.rotation.shown_name();
        }
        let edit = ui.add(
            egui::TextEdit::singleline(&mut r.name_edit)
                .id(id)
                .desired_width(120.0)
                .hint_text("its name"),
        );
        if edit.changed() {
            // Taken while typing ("Rotation" on the way to "Rotation 2")
            // or empty: kept once it's a name of its own.
            let name = r.name_edit.trim().to_owned();
            let taken = names.iter().skip(1).any(|n| *n == name);
            if !name.is_empty() && !taken && name != r.rotation.shown_name() {
                r.rotation.name = name;
                r.keep();
            }
        }
        edit.on_hover_text("Rename it");
        if ui.button("New rotation").clicked() {
            switch = Some(Switch::New);
        }
        if (names.len() > 1 || !r.rotation.steps.is_empty())
            && ui
                .button("Delete rotation")
                .on_hover_text("Drop this rotation (the next one is shown)")
                .clicked()
        {
            switch = Some(Switch::Remove);
        }
    });
    if let Some(s) = switch {
        r.switch(s);
    }
}

pub fn contents(ui: &mut Ui, r: &mut RotationWindow, height: f32) {
    if let Some(problem) = &r.problem {
        ui.colored_label(BAD, problem);
        return;
    }
    let working = r.asking.is_some();
    let worked = match &r.info {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is working your rotation out...");
            });
            return;
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            if ui.button("Try again").clicked() {
                r.info = None;
                r.refresh();
            }
            return;
        }
        Some(Ok(w)) => w.clone(),
    };
    if let Some(whose) = &r.whose {
        ui.label(RichText::new(format!("The skill rotation of {whose}.")).color(MUTED));
    }
    rotations_row(ui, r);
    if let Some(m) = &r.mismatch {
        ui.colored_label(BAD, m);
    }
    if worked.build.dps.is_some() && worked.build.skills.is_empty() {
        ui.colored_label(BAD, "Path of Building lists no skills for this build.");
    }
    let skills: Vec<String> = worked.build.skills.iter().map(|s| s.name.clone()).collect();
    let mut edited = false;
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.label(
                RichText::new(
                    "Your skills in the order you use them; the rotation repeats. What a step \
                     leaves (Shroud: Stealth, so the next attack Ambushes) carries to the steps \
                     after it, and Path of Building works each use out under the conditions on \
                     then. Played out over time: cooldowns, the poison limit, Necrotic Poison.",
                )
                .small()
                .color(MUTED),
            );
            let count = r.rotation.steps.len();
            let mut change = None;
            for i in 0..count {
                let parts = worked.parts_of(&r.rotation.steps[i].skill).to_vec();
                // How many a step reaches and spreads to is set by count
                // only on a pack on one spot (kept before the grid): on a
                // layout each step's area decides.
                let pack = if r.rotation.layout.is_some() {
                    1
                } else {
                    r.rotation.pack()
                };
                if let Some(c) = step_row(
                    ui,
                    i,
                    count,
                    &mut r.rotation.steps[i],
                    &skills,
                    &parts,
                    pack,
                ) {
                    change = Some(c);
                }
                ui.add_space(2.0);
            }
            match change {
                Some(RowChange::Up(i)) => r.rotation.steps.swap(i, i - 1),
                Some(RowChange::Down(i)) => r.rotation.steps.swap(i, i + 1),
                Some(RowChange::Remove(i)) => {
                    let gone = r.rotation.steps.remove(i);
                    if !r.rotation.steps.iter().any(|s| s.skill == gone.skill) {
                        if r.rotation.filler.as_deref() == Some(gone.skill.as_str()) {
                            r.rotation.filler = None;
                        }
                        if r.rotation.filler_unpoisoned.as_deref() == Some(gone.skill.as_str()) {
                            r.rotation.filler_unpoisoned = None;
                        }
                    }
                }
                Some(RowChange::Edited) | None => {}
            }
            edited |= change.is_some();
            ui.horizontal(|ui| {
                super::dropdown::combo(
                    ui,
                    "rotation-add",
                    skills.len(),
                    |c| c.selected_text("Add a step..."),
                    |ui, search| {
                        for s in &skills {
                            if search
                                .skill_row(ui, false, s, s.as_str())
                                .is_some_and(|r| r.picked)
                            {
                                let step = Step::new(s);
                                r.rotation.steps.push(step);
                                edited = true;
                            }
                        }
                    },
                );
                if working {
                    ui.spinner();
                }
            });
            if !r.rotation.steps.is_empty() {
                ui.horizontal(|ui| {
                    ui.label("While a cooldown runs:");
                    let now = if r.rotation.wait {
                        "wait".to_owned()
                    } else {
                        match &r.rotation.filler {
                            Some(s) => format!("use {s}"),
                            None => "use the last step's skill".to_owned(),
                        }
                    };
                    let icon = super::gem_icons::size_for(ui, egui::TextStyle::Body);
                    // The skill the filler uses, for its icon: the one picked,
                    // else the last step's.
                    let filler_skill = (!r.rotation.wait)
                        .then(|| {
                            r.rotation
                                .filler
                                .clone()
                                .or_else(|| r.rotation.steps.last().map(|s| s.skill.clone()))
                        })
                        .flatten();
                    let combo = egui::ComboBox::from_id_salt("rotation-filler");
                    let combo = match &filler_skill {
                        Some(skill) => {
                            combo.selected_text((super::gem_icons::skill_atom(skill, icon), now))
                        }
                        None => combo.selected_text(now),
                    };
                    combo
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(
                                    !r.rotation.wait && r.rotation.filler.is_none(),
                                    "use the last step's skill",
                                )
                                .clicked()
                            {
                                r.rotation.wait = false;
                                r.rotation.filler = None;
                                edited = true;
                            }
                            let mut seen: Vec<&str> = Vec::new();
                            for s in &r.rotation.steps {
                                if seen.contains(&s.skill.as_str()) {
                                    continue;
                                }
                                seen.push(&s.skill);
                                let on = !r.rotation.wait
                                    && r.rotation.filler.as_deref() == Some(s.skill.as_str());
                                if ui
                                    .selectable_label(
                                        on,
                                        (
                                            super::gem_icons::skill_atom(&s.skill, icon),
                                            format!("use {}", s.skill),
                                        ),
                                    )
                                    .clicked()
                                {
                                    r.rotation.wait = false;
                                    r.rotation.filler = Some(s.skill.clone());
                                    edited = true;
                                }
                            }
                            if ui.selectable_label(r.rotation.wait, "wait").clicked() {
                                r.rotation.wait = true;
                                edited = true;
                            }
                        });
                });
                // A second filler for when the enemy isn't Poisoned (Ches's
                // play, 2026-12-19: Viper's Bite only on a Poisoned enemy,
                // Viper Strike when it isn't). Only while a filler is used.
                if !r.rotation.wait {
                    ui.horizontal(|ui| {
                        super::gem_icons::debuff_label(
                            ui,
                            "If the enemy isn't Poisoned:",
                            egui::TextStyle::Body,
                        )
                        .on_hover_text(
                            "While a cooldown runs, use this skill instead whenever the \
                             enemy's poisons have run out (say Viper Strike, to poison it \
                             again for Viper's Bite)",
                        );
                        let icon = super::gem_icons::size_for(ui, egui::TextStyle::Body);
                        let combo = egui::ComboBox::from_id_salt("rotation-filler-unpoisoned");
                        let combo = match &r.rotation.filler_unpoisoned {
                            Some(s) => combo.selected_text((
                                super::gem_icons::skill_atom(s, icon),
                                format!("use {s}"),
                            )),
                            None => combo.selected_text("the same"),
                        };
                        combo
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(
                                        r.rotation.filler_unpoisoned.is_none(),
                                        "the same",
                                    )
                                    .clicked()
                                {
                                    r.rotation.filler_unpoisoned = None;
                                    edited = true;
                                }
                                let mut seen: Vec<&str> = Vec::new();
                                for s in &r.rotation.steps {
                                    if seen.contains(&s.skill.as_str()) {
                                        continue;
                                    }
                                    seen.push(&s.skill);
                                    let on = r.rotation.filler_unpoisoned.as_deref()
                                        == Some(s.skill.as_str());
                                    if ui
                                        .selectable_label(
                                            on,
                                            (
                                                super::gem_icons::skill_atom(&s.skill, icon),
                                                format!("use {}", s.skill),
                                            ),
                                        )
                                        .clicked()
                                    {
                                        r.rotation.filler_unpoisoned = Some(s.skill.clone());
                                        edited = true;
                                    }
                                }
                            });
                    });
                }
                // Where the enemies stand (the pack layout, 2026-12-20):
                // a preset and its spacing, and a picture of it with a
                // step's area drawn round the main target.
                if super::pack_grid::picker(ui, &mut r.rotation) {
                    edited = true;
                }
                let layout = r.rotation.layout();
                if r.rotation.layout.is_some() && layout.count() > 1 {
                    // The steps with an area, from the last outcome: one is
                    // drawn (the one picked, else the first).
                    let areas: Vec<(String, f64)> = worked
                        .result
                        .iter()
                        .flat_map(|res| &res.steps)
                        .filter_map(|s| s.radius.map(|rad| (s.name.clone(), rad)))
                        .fold(Vec::new(), |mut v, (n, rad)| {
                            if !v.iter().any(|(m, _)| *m == n) {
                                v.push((n, rad));
                            }
                            v
                        });
                    let shown = areas
                        .iter()
                        .find(|(n, _)| Some(n) == r.area_of.as_ref())
                        .or(areas.first())
                        .cloned();
                    if !areas.is_empty() {
                        ui.horizontal(|ui| {
                            ui.label("Show the area of:");
                            egui::ComboBox::from_id_salt("rotation-area-of")
                                .selected_text(shown.as_ref().map_or("", |(n, _)| n.as_str()))
                                .show_ui(ui, |ui| {
                                    for (n, rad) in &areas {
                                        let on = shown.as_ref().is_some_and(|(m, _)| m == n);
                                        if ui
                                            .selectable_label(on, format!("{n} ({rad:.1} m)"))
                                            .clicked()
                                        {
                                            r.area_of = Some(n.clone());
                                        }
                                    }
                                });
                        });
                    }
                    super::pack_grid::picture(
                        ui,
                        layout,
                        shown.as_ref().map(|(n, rad)| (n.as_str(), *rad)),
                        r.rotation.tough_given().is_some(),
                    );
                }
                // Enemies that die (Ches, 2026-12-20: what Bursting Plague
                // does for a pack only shows when they do). Off: they never
                // die, as before. On: each has a life, PoB's normal monster
                // at its enemy level unless one is typed, and the outcome
                // says how fast a pack goes.
                ui.horizontal(|ui| {
                    let mut on = r.rotation.kills;
                    if ui
                        .checkbox(&mut on, "Enemies die")
                        .on_hover_text(
                            "Off: the enemies never die (a boss, a dummy). On: each has the life \
                             beside it and drops when the rotation's damage reaches it; once the \
                             whole pack is dead a fresh one stands there (mapping, no walk between \
                             packs). Bursting Plague's Plague Burst goes off only when an enemy \
                             dies, so it counts only with this on. The enemies are worked out as \
                             map monsters, not a boss.",
                        )
                        .changed()
                    {
                        r.rotation.kills = on;
                        edited = true;
                    }
                    if r.rotation.kills {
                        // PoB's life for a normal monster, from any step's
                        // answer (the build's, the same on every step).
                        let pob = worked
                            .numbers
                            .iter()
                            .flat_map(|a| &a.variants)
                            .find_map(|v| v.enemy_life)
                            .filter(|l| l.is_finite() && *l > 0.0);
                        let mut life = r.rotation.enemy_life.or(pob).unwrap_or(1000.0);
                        // Worked out before the DragValue borrows `life`
                        // mutably: a drag moves about 1% of the life a pixel,
                        // so a 1k and a 1M enemy both take a few hundred
                        // pixels to double.
                        let speed = (life * 0.01).max(1.0);
                        ui.label("each with");
                        let resp = ui
                            .add(
                                egui::DragValue::new(&mut life)
                                    .range(1.0..=100_000_000.0)
                                    .speed(speed)
                                    .max_decimals(0)
                                    .suffix(" life"),
                            )
                            .on_hover_text(
                                "Each enemy's life. Path of Building's own, until you change \
                                 it: a normal monster at the Configuration's enemy level (magic \
                                 and rare monsters, and the map's mods, have more)",
                            );
                        if resp.changed() {
                            r.rotation.enemy_life = Some(life.round().max(1.0));
                        }
                        // Worked out again once the number is set, not on
                        // every step of a drag (each is a round of PoB).
                        if (resp.changed() && !resp.dragged()) || resp.drag_stopped() {
                            edited = true;
                        }
                        if let (Some(_), Some(p)) = (r.rotation.enemy_life, pob)
                            && ui
                                .small_button("Path of Building's")
                                .on_hover_text(format!(
                                    "A normal monster at the Configuration's enemy level: {p:.0} life"
                                ))
                                .clicked()
                        {
                            r.rotation.enemy_life = None;
                            edited = true;
                        }
                    }
                });
                // One tougher enemy (Ches, 2026-12-21: "set up a tanky
                // rare or boss there also, so I can compare the skill
                // rotation DPS on a pack vs single target"). Only with
                // deaths on: without them life changes nothing. A multiple
                // of the others' life, as the game's rarity multipliers
                // aren't published nor in PoB: the player picks.
                if r.rotation.kills {
                    ui.horizontal(|ui| {
                        let whose = if layout.preset == Preset::BossAndAdds {
                            "The boss"
                        } else if layout.count() > 1 {
                            "One enemy (a rare)"
                        } else {
                            "The enemy"
                        };
                        let mut on = r.rotation.tough.is_some();
                        if ui
                            .checkbox(&mut on, format!("{whose} is tougher"))
                            .on_hover_text(
                                "Gives one enemy more life than the rest: the one nearest you,                                  struck first (on Boss + adds, the boss). The rest die fast and                                  it's left standing alone, as a rare's pack plays. The outcome                                  says how long it takes to die. Path of Building still works                                  every hit out against a map monster, so damage against Rare                                  or Unique enemies doesn't count on it.",
                            )
                            .changed()
                        {
                            // 5 times to start: a guess at a rare, to change.
                            r.rotation.tough = on.then_some(5.0);
                            edited = true;
                        }
                        if let Some(mut t) = r.rotation.tough {
                            ui.label("with");
                            // Worked out before the DragValue borrows `t`.
                            let speed = (t * 0.02).max(0.1);
                            let resp = ui
                                .add(
                                    egui::DragValue::new(&mut t)
                                        .range(1.0..=1000.0)
                                        .speed(speed)
                                        .max_decimals(1)
                                        .prefix("x")
                                        .suffix(" the life"),
                                )
                                .on_hover_text(
                                    "How many times the others' life it has. The game doesn't                                      publish rare or boss life, so pick it: a few times for a                                      rare, far more for a boss",
                                );
                            if resp.changed() {
                                r.rotation.tough = Some(t);
                            }
                            if (resp.changed() && !resp.dragged()) || resp.drag_stopped() {
                                edited = true;
                            }
                        }
                    });
                }
                // Viper's Bite's serpent hits in an area around the bitten
                // enemy: shown with a pack and a Bite step, for the rare
                // pack spread too wide for it to reach every enemy.
                let bites = r
                    .rotation
                    .steps
                    .iter()
                    .any(|s| SERPENT_PARTS.iter().any(|(k, _)| *k == s.skill));
                let pack = r.rotation.pack();
                if pack > 1 && bites && r.rotation.layout.is_none() {
                    ui.horizontal(|ui| {
                        ui.label("Viper's Bite's serpent reaches").on_hover_text(
                            "The serpent a Viper's Bite lures hits in an area around the \
                             bitten enemy (its area grows 5% for each enemy it kills there, \
                             up to 50%): how many of the pack it hits",
                        );
                        egui::ComboBox::from_id_salt("rotation-serpent-targets")
                            .selected_text(enemies_label(
                                r.rotation.serpent_targets,
                                "the whole pack",
                            ))
                            .show_ui(ui, |ui| {
                                for n in (1..pack).chain([0]) {
                                    let label = enemies_label(n, "the whole pack");
                                    if ui
                                        .selectable_label(r.rotation.serpent_targets == n, label)
                                        .clicked()
                                    {
                                        r.rotation.serpent_targets = n;
                                        edited = true;
                                    }
                                }
                            });
                    });
                }
                // Off by default: Ches's serpent comes on every Bite in game
                // (2026-12-20), where PoB's threshold (the configured
                // enemy's, a boss by default) kept it away half the time.
                if bites
                    && ui
                        .checkbox(
                            &mut r.rotation.serpent_threshold,
                            "Serpent only on a heavily Poisoned enemy",
                        )
                        .on_hover_text(
                            "The gem's rule: a Viper's Bite lures its serpent only when the \
                             poison on the enemy (Necrotic too) comes to 10% of its Ailment \
                             Threshold (Path of Building's, for the Configuration's enemy). \
                             Off: every Bite on a Poisoned enemy lures it",
                        )
                        .changed()
                {
                    edited = true;
                }
                let mut on = !r.rotation.no_triggers;
                if ui
                    .checkbox(&mut on, "Count skills the steps trigger by themselves")
                    .on_hover_text(
                        "Virulent Burst on the melee attacks after an Ambushing Viper Strike \
                         (3, 4 from gem level 10, 5 from 20), Viper's Bite's serpent (two \
                         hits) when a Bite stabs a heavily Poisoned enemy, \
                         Impaling Blade on its strike's hits when its cooldown is up, Cloud of \
                         Vipers biting in Pestilent Volley's gas cloud on a Poisoned target",
                    )
                    .changed()
                {
                    r.rotation.no_triggers = !on;
                    edited = true;
                }
            }
            super::look::separator(ui);
            outcome(ui, &worked, r.rotation.steps.is_empty());
        });
    if edited {
        r.edited();
    }
}

/// The rotation's damage and each step's share.
fn outcome(ui: &mut Ui, w: &RotationWorked, empty: bool) {
    if empty {
        ui.label(
            RichText::new("Add your skills in the order you use them, e.g. Shroud, Viper Strike, Pestilent Volley, Viper's Bite.")
                .color(MUTED),
        );
        return;
    }
    if let Some(p) = &w.problem {
        ui.colored_label(BAD, p);
    }
    let Some(r) = &w.result else {
        return;
    };
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{} DPS", dps_number(r.dps)))
                .size(20.0)
                .strong()
                .color(RISING),
        );
        ui.label(
            RichText::new(format!(
                "once built up · first cycle {} · a cycle every {:.2} s",
                dps_number(r.first_cycle_dps),
                r.cycle_seconds
            ))
            .color(MUTED),
        );
    });
    if r.pack > 1 {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{} DPS", dps_number(r.pack_dps)))
                    .size(16.0)
                    .strong()
                    .color(RISING),
            );
            ui.label(
                RichText::new(format!(
                    "to the pack of {} (all of it summed){}",
                    r.pack,
                    r.layout
                        .map(|l| format!(", standing as: {}", l.label()))
                        .unwrap_or_default()
                ))
                .color(MUTED),
            );
        });
    }
    if let Some(k) = &r.kills {
        let what = match k.pack_seconds {
            Some(s) if r.pack > 1 => format!("A pack of {} dies every {s:.2} s", r.pack),
            Some(s) => format!("An enemy dies every {s:.2} s"),
            // A tough one that never died: the others may have, but no
            // whole pack did.
            None if k.tough_life.is_some() && r.pack > 1 => "No whole pack dies".into(),
            None => "No enemy dies".into(),
        };
        let mut more = format!("{} life each", dps_number(k.life));
        if let Some(b) = k.bursts_per_pack.filter(|b| *b > 0.0) {
            more.push_str(&format!(" · {b:.1} Plague Bursts a pack"));
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(what).size(16.0).strong().color(RISING));
            ui.label(RichText::new(more).color(MUTED));
        });
        // The tough one: how long it stands in its pack.
        if let Some(life) = k.tough_life {
            let who = if r.layout.map(|l| l.preset) == Some(Preset::BossAndAdds) {
                "The boss"
            } else {
                "The tough one"
            };
            let text = match k.tough_seconds {
                Some(s) => format!("{who} dies {s:.2} s after its pack stands"),
                None => format!("{who} never died"),
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(text).strong().color(RISING));
                ui.label(RichText::new(format!("{} life", dps_number(life))).color(MUTED));
            });
        }
    }
    // A pack set beside the same rotation on its main enemy alone (the
    // tough one, when there is one), so pack and single target read
    // side by side without switching the layout back and forth.
    if let Some(one) = &r.one_target {
        let mut text = format!(
            "On one target alone: {} DPS (the same rotation, no pack)",
            dps_number(one.dps)
        );
        match (one.life, one.seconds) {
            (Some(l), Some(s)) => {
                text.push_str(&format!(" · {} life dies every {s:.2} s", dps_number(l)))
            }
            (Some(l), None) => text.push_str(&format!(" · {} life never died", dps_number(l))),
            _ => {}
        }
        ui.label(RichText::new(text).color(MUTED));
    }
    // Each ailment's DPS with its debuff's symbol before it.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let main = if r.pack > 1 { "Main target: " } else { "" };
        ui.label(format!("{main}Hits {}", dps_number(r.hit_dps)));
        for (kind, dps) in &r.ailment_dps {
            if *dps >= 0.05 {
                ui.label("·");
                super::gem_icons::debuff_label(
                    ui,
                    format!("{kind} {}", dps_number(*dps)),
                    egui::TextStyle::Body,
                );
            }
        }
    });
    if r.poisons_at_end.0 + r.poisons_at_end.1 > 0.0 {
        super::gem_icons::debuff_label(
            ui,
            RichText::new(format!(
                "On the target as a cycle ends: {:.1} Poison, {:.1} Necrotic Poison",
                r.poisons_at_end.0, r.poisons_at_end.1
            ))
            .small()
            .color(MUTED),
            egui::TextStyle::Small,
        );
    }
    ui.add_space(4.0);
    let pack = r.pack > 1;
    egui::Grid::new("rotation-outcome")
        .num_columns(if pack { 8 } else { 7 })
        .spacing([10.0, 2.0])
        .striped(true)
        .show(ui, |ui| {
            for h in [
                "Step",
                "Uses",
                "Time",
                "Hit per use",
                "Hit DPS",
                "Ailment DPS",
                "Pack DPS",
                "Under",
            ] {
                if h == "Pack DPS" && !pack {
                    continue;
                }
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for s in &r.steps {
                super::gem_icons::skill_label(ui, &s.name, &s.label);
                ui.label(format!("{:.1}", s.uses_per_cycle));
                let time = match (s.use_time, s.cooldown) {
                    (t, Some(cd)) if t > 0.0 => format!("{t:.2} s (cooldown {cd:.1} s)"),
                    (t, _) if t > 0.0 => format!("{t:.2} s"),
                    _ => "triggered".into(),
                };
                ui.label(time);
                ui.label(dps_number(s.hit));
                ui.label(dps_number(s.hit_dps));
                ui.label(dps_number(s.ailment_dps));
                if pack {
                    // On a layout, beside it how many its area reached a
                    // use.
                    if r.layout.is_some() {
                        ui.label(dps_number(s.pack_dps)).on_hover_text(format!(
                            "{:.1} enemies reached a use{}",
                            s.reached,
                            s.radius
                                .map(|rad| format!(", {rad:.1} m area"))
                                .unwrap_or_default()
                        ));
                    } else {
                        ui.label(dps_number(s.pack_dps));
                    }
                }
                super::gem_icons::debuff_label(
                    ui,
                    RichText::new(s.conditions.join(", ")).small().color(MUTED),
                    egui::TextStyle::Small,
                );
                ui.end_row();
            }
        });
    if !w.alone.is_empty() {
        // Each skill with its icon, wrapping as the words did.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new("Each used alone, over and over:").color(MUTED));
            for (i, (name, dps, on_pack)) in w.alone.iter().enumerate() {
                if i > 0 {
                    ui.label(RichText::new("·").color(MUTED));
                }
                let text = if pack {
                    format!(
                        "{name} {} (pack {})",
                        dps_number(*dps),
                        dps_number(*on_pack)
                    )
                } else {
                    format!("{name} {}", dps_number(*dps))
                };
                super::gem_icons::skill_label(ui, name, RichText::new(text).color(MUTED));
            }
        });
    }
    for note in &r.notes {
        ui.label(RichText::new(note).color(MUTED));
    }
    if !w.unknown_settings.is_empty() {
        ui.colored_label(
            BAD,
            format!(
                "This Path of Building has no setting {} (a patch turned off in the \
                 Configuration window?): those steps are worked out without it.",
                w.unknown_settings.join(", ")
            ),
        );
    }
    ui.label(
        RichText::new(
            "Path of Building's numbers are for one target: with a pack, each enemy a step \
             reaches takes the same hit and ailments, and a spread copies the main \
             target's strongest poison as Necrotic. A skill PoB doesn't model fully \
             (Pestilent Volley's own poison) counts only what PoB has.",
        )
        .small()
        .color(MUTED),
    );
}
