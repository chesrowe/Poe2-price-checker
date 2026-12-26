//! The Skill rotation window: the skills you use in order (Shroud, an
//! Ambushing Viper Strike, Pestilent Volley, Viper's Bite...), and the
//! damage per second of the whole rotation, with what each step adds.
//! Path of Building (in the `pob-calc` helper) works out each step under
//! its own settings, and the rotation is played out over time (see
//! [`pricer_core::rotation`]). Each build's rotation is kept in the cache
//! (`pob-calc/rotations.json`, shared with `poe2-pricer rotation`).
//! Nothing is changed in the build.
//!
//! "Copy rotation" and "Paste rotation" send one to someone else's app as
//! text ([`pricer_core::rotation::Rotation::code`]).
//!
//! The window asks; the app does: [`RotationWindow::take_asks`] are the
//! helper's jobs, and their answers come back through
//! [`RotationWindow::answered`].

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, RichText, Ui};
use pricer_core::boss_times::{Average, Averages};
use pricer_core::pack_layout::Preset;
use pricer_core::pob::dps_number;
use pricer_core::rotation::{
    EFFECT_CHOICES, Effect, Enemy, FightLength, Kept, Lasts, Poisoned, Rotation, RotationResult,
    RotationWorked, SERPENT_PARTS, Step, setting_label,
};
use serde_json::{Value, json};

use super::craft::stable;
use super::panel::{BAD, MUTED, RISING};
use crate::build_asks::{About, Came, Queue};
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Skill rotation";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const ROTATION: u64 = 1 << 49;

pub const MIN_SIZE: [f32; 2] = [440.0, 320.0];

pub struct RotationWindow {
    pub open: bool,
    about: About<RotationWorked>,
    queue: Queue,
    pub problem: Option<String>,
    pub whose: Option<String>,
    pub mismatch: Option<String>,
    /// The rotation shown, for the build in use.
    pub rotation: Rotation,
    /// The build it is for (its file), and where rotations are kept.
    build: Option<PathBuf>,
    store: Option<PathBuf>,
    kept: Kept,
    /// When the kept file was last changed, as it was when read or
    /// written here, and when that was last looked at
    /// ([`RotationWindow::set_store`]).
    kept_changed: Option<SystemTime>,
    kept_looked: Option<Instant>,
    /// Times it was kept ([`RotationWindow::kept_times`]).
    kept_times: u64,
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
    /// The step whose card was clicked (by place in the rotation): its
    /// card is highlighted and the pack's grid shows that step, its area
    /// and the enemies it reaches (Ches, 2026-12-21). None: the first step
    /// with an area, else the first step.
    picked_step: Option<usize>,
    /// The steps whose settings are unfolded on their cards (by place in
    /// the rotation). Folded by default: Ches found the window unreadable
    /// with every step's four rows of settings showing at once
    /// (2026-12-21), the result pushed off the bottom; a folded card says
    /// in one line what's set ([`Step::summary`]).
    open_steps: BTreeSet<usize>,
    /// The name box shows (Rename clicked) in place of the picker. Before,
    /// the box sat beside the picker always, showing the same name twice.
    renaming: bool,
    /// What Copy rotation or Paste rotation wants of the clipboard. The app
    /// does it ([`RotationWindow::take_clip_ask`]): only it can tell the
    /// clipboard's watcher that a write is its own.
    clip_ask: Option<ClipAsk>,
    /// What came of the last copy or paste, shown beside the two buttons
    /// until the rotation is changed or another is shown.
    note: Option<Note>,
    /// The boss timer's averages, to show and to follow.
    averages: Averages,
    /// What the timer was last followed by ([`RotationWindow::follow_timer`]).
    followed: Option<(Averages, u64, PathBuf)>,
}

/// See [`RotationWindow::take_clip_ask`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipAsk {
    /// Put this on the clipboard, then say how it went
    /// ([`RotationWindow::copied`]).
    Copy(String),
    /// Read the clipboard's text ([`RotationWindow::pasted`]).
    Paste,
}

/// A line beside Copy rotation and Paste rotation.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Note {
    text: String,
    /// Something went wrong: drawn as every problem is.
    bad: bool,
}

/// When a file was last written (none: it isn't there).
fn changed_at(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl RotationWindow {
    pub fn new() -> RotationWindow {
        RotationWindow {
            open: false,
            about: About::new(),
            queue: Queue::new(ROTATION),
            problem: None,
            whose: None,
            mismatch: None,
            rotation: Rotation::default(),
            build: None,
            store: None,
            kept: Kept::default(),
            kept_changed: None,
            kept_looked: None,
            kept_times: 0,
            name_edit: String::new(),
            typing: false,
            keyboard: false,
            picked_step: None,
            open_steps: BTreeSet::new(),
            renaming: false,
            clip_ask: None,
            note: None,
            averages: Averages::default(),
            followed: None,
        }
    }

    /// Where the rotations are kept: read the first time, and again
    /// whenever something else wrote it (`poe2-pricer rotation --save`).
    /// This window writes every rotation it holds on any edit, so without
    /// the second read a rotation saved from the command line while the
    /// overlay ran didn't show, and was lost at the next edit here (found
    /// 2026-12-22, about to save Ches's bossing rotation that way).
    ///
    /// Called every frame: the file's time is looked at once a second.
    pub fn set_store(&mut self, path: PathBuf) {
        if self.store.as_ref() == Some(&path) {
            if self
                .kept_looked
                .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
            {
                return;
            }
            self.kept_looked = Some(Instant::now());
            if changed_at(&path) == self.kept_changed {
                return;
            }
        }
        self.reread(path);
    }

    /// The kept file read; the rotation shown is the build's picked one in
    /// it, worked out again if that isn't what was showing.
    fn reread(&mut self, path: PathBuf) {
        // The time first: a write between the two is then seen next time.
        self.kept_changed = changed_at(&path);
        self.kept_looked = Some(Instant::now());
        self.kept = crate::rotation::read_kept(&path);
        // Read again, not for the first time: something else kept a
        // rotation, so the passive tree's numbers are as old as after a
        // change made here.
        if self.store.is_some() {
            self.kept_times += 1;
        }
        self.store = Some(path);
        let Some(build) = &self.build else {
            return;
        };
        let now = self
            .kept
            .builds
            .get(&crate::rotation::build_key(build))
            .cloned()
            .unwrap_or_default();
        if now != self.rotation {
            self.rotation = now;
            self.open_steps.clear();
            self.picked_step = None;
            self.renaming = false;
            self.build_changed();
        }
    }

    /// The rotations of the build at `build` that have steps, the one
    /// picked here first (each is a goal of the optimizer's).
    pub fn rotations_for(&self, build: &Path) -> Vec<Rotation> {
        self.kept.with_steps(&crate::rotation::build_key(build))
    }

    /// Sets how long the fight of `build`'s rotation `name` lasts, from the
    /// optimizer's goal. Written to the rotation itself, so there is one
    /// such number and everything that counts by it agrees: how long a
    /// boss lives is a fact of the player's fights, not of one search.
    pub fn set_fight(&mut self, build: &Path, name: &str, fight: FightLength) {
        if self.build.as_deref() == Some(build) && self.rotation.shown_name() == name {
            self.rotation.set_fight_length(fight);
            self.edited();
            return;
        }
        let Some(store) = self.store.clone() else {
            return;
        };
        // Read before writing, as `catch_up` does: something else may have
        // kept a rotation since.
        self.reread(store.clone());
        if !self
            .kept
            .set_fight(&crate::rotation::build_key(build), name, fight)
        {
            return;
        }
        if let Err(e) = crate::rotation::write_kept(&store, &self.kept) {
            tracing::warn!(error = format!("{e:#}"), "the fight's length not kept");
        }
        self.kept_changed = changed_at(&store);
        self.kept_times += 1;
    }

    /// The boss timer's averages: the rotations of the build that follow it
    /// take them ([`Rotation::follow_timer`]), the one shown and the others,
    /// which the optimizer and Next passives can be going by.
    ///
    /// Called every frame, so it looks only when something it goes by has
    /// changed. `keep`: not on a run that must leave the user's files alone,
    /// which shows the averages and changes nothing by itself.
    pub fn follow_timer(&mut self, averages: Averages, keep: bool) {
        self.averages = averages;
        let Some(build) = self.build.clone().filter(|_| keep) else {
            return;
        };
        let by = (averages, self.kept_times, build);
        if self.followed.as_ref() == Some(&by) {
            return;
        }
        if self.rotation.follow_timer(&averages) {
            self.edited();
        }
        // Read before writing, as `keep` does.
        self.catch_up();
        let key = crate::rotation::build_key(&by.2);
        if self.kept.follow_timer(&key, &averages)
            && let Some(store) = &self.store
        {
            if let Err(e) = crate::rotation::write_kept(store, &self.kept) {
                tracing::warn!(error = format!("{e:#}"), "the timer's average not kept");
            }
            self.kept_changed = changed_at(store);
            self.kept_times += 1;
        }
        self.followed = Some((averages, self.kept_times, by.2));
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
        // What was unfolded, picked or being renamed was the old build's
        // rotation: a name typed for it would go to this one's.
        self.open_steps.clear();
        self.picked_step = None;
        self.renaming = false;
        // So was what was copied or pasted.
        self.note = None;
    }

    /// Something else's write since the last look ([`Self::set_store`]
    /// looks once a second) read before this window writes, so keeping
    /// this rotation doesn't drop one just saved. The rotation shown stays
    /// the picked one: if the write picked another, that one goes back
    /// among the others, rather than being written over.
    fn catch_up(&mut self) {
        let (Some(build), Some(store)) = (&self.build, &self.store) else {
            return;
        };
        let changed = changed_at(store);
        if changed == self.kept_changed {
            return;
        }
        self.kept_changed = changed;
        self.kept = crate::rotation::read_kept(store);
        self.kept.pick(
            &crate::rotation::build_key(build),
            &self.rotation.shown_name(),
        );
    }

    fn keep(&mut self) {
        self.catch_up();
        let (Some(build), Some(store)) = (&self.build, &self.store) else {
            return;
        };
        let key = crate::rotation::build_key(build);
        self.kept.set_picked(&key, &self.rotation);
        if let Err(e) = crate::rotation::write_kept(store, &self.kept) {
            tracing::warn!(error = format!("{e:#}"), "the rotation not kept");
        }
        // Its own write isn't news.
        self.kept_changed = changed_at(store);
        self.kept_times += 1;
    }

    /// How many times a rotation was kept (changed, renamed, picked,
    /// removed): the passive tree looks at it to know its numbers are old.
    pub fn kept_times(&self) -> u64 {
        self.kept_times
    }

    /// The build's rotations' names, the one shown first.
    pub fn names(&self) -> Vec<String> {
        match &self.build {
            Some(b) => self.kept.names(&crate::rotation::build_key(b)),
            None => vec![self.rotation.shown_name()],
        }
    }

    /// Another of the build's rotations shown (`New`: a new empty one;
    /// `Remove`: the shown one dropped; `Pasted`: someone else's, added),
    /// kept, and worked out.
    fn switch(&mut self, to: Switch) {
        // Before the switch: read after it, the file would undo it.
        self.catch_up();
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
            Switch::Pasted(rotation) => {
                self.kept.add_pasted(&key, rotation);
            }
        }
        self.rotation = self.kept.builds.get(&key).cloned().unwrap_or_default();
        // Another rotation's steps: what was unfolded was this one's.
        self.open_steps.clear();
        self.picked_step = None;
        self.renaming = false;
        self.about.info = None;
        self.edited();
    }

    /// Copy rotation: the one shown, as a code for the clipboard.
    fn copy(&mut self) {
        match self.rotation.code() {
            Ok(code) => self.clip_ask = Some(ClipAsk::Copy(code)),
            Err(e) => self.say(format!("This rotation can't be copied: {e}."), true),
        }
    }

    /// What Copy rotation or Paste rotation wants of the clipboard, once.
    pub fn take_clip_ask(&mut self) -> Option<ClipAsk> {
        self.clip_ask.take()
    }

    /// How putting the code on the clipboard went.
    pub fn copied(&mut self, done: Result<(), String>) {
        match done {
            Ok(()) => self.say(
                "Copied. Send it to someone, and they press Paste rotation in their app.".into(),
                false,
            ),
            Err(e) => self.say(format!("Couldn't copy the rotation: {e}"), true),
        }
    }

    /// The clipboard's text (none: it holds none), for Paste rotation: the
    /// rotation in it is added beside the build's others and shown, or a
    /// line says why there is none. Nothing kept changes then.
    pub fn pasted(&mut self, text: Option<&str>) {
        match Rotation::from_code(text.unwrap_or_default()) {
            Ok(rotation) => {
                self.switch(Switch::Pasted(rotation));
                self.say(
                    format!("Added {:?} to this build.", self.rotation.shown_name()),
                    false,
                );
            }
            Err(e) => self.say(e.to_string(), true),
        }
    }

    fn say(&mut self, text: String, bad: bool) {
        self.note = Some(Note { text, bad });
    }

    pub fn refresh(&mut self) {
        // An edit while PoB works makes that one old, as a change of the
        // build does: this rotation is asked once it's here.
        self.about.outdate();
        if !self.about.asking() {
            self.about
                .ask(&mut self.queue, TraderAsk::Rotation(self.rotation.clone()));
        }
    }

    pub fn wants_info(&self) -> bool {
        self.about.missing() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed.
    pub fn build_changed(&mut self) {
        if self.about.build_changed(self.open) {
            self.refresh();
        }
    }

    /// The rotation was changed here: kept, and worked out again.
    fn edited(&mut self) {
        // "Copied" would now be about an older version of it.
        self.note = None;
        self.rotation.forget_gone_fillers();
        self.keep();
        self.refresh();
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        self.queue.take()
    }

    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) {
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
        self.about.info = Some(match answer {
            Ok(TraderAnswer::Rotation(w)) => Ok(*w),
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        });
    }

    pub fn settled(&self) -> bool {
        !self.about.asking()
            && self.queue.is_empty()
            && !(self.open && self.about.info.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness.
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            "asking": self.about.asking(),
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
            "picked_step": self.picked_step,
            "serpent_targets": self.rotation.serpent_targets,
            "serpent_threshold": self.rotation.serpent_threshold,
            "kills": self.rotation.kills,
            "enemy_life": self.rotation.enemy_life,
            "tough": self.rotation.tough,
            "enemy": self.rotation.enemy,
            "fight": self.rotation.fight,
            "fight_timed": self.rotation.fight_timed,
            "opener": self.rotation.opener,
            "typing": self.typing,
            "note": self.note.as_ref().map(|n| &n.text),
            "note_bad": self.note.as_ref().is_some_and(|n| n.bad),
        });
        match &self.about.info {
            Some(Ok(w)) => {
                v["skills"] = json!(w.build.skills.iter().map(|s| &s.name).collect::<Vec<_>>());
                v["worked_problem"] = json!(w.problem);
                v["missing_skills"] = json!(self.rotation.missing_skills(&skill_names(w)));
                if let Some(r) = &w.result {
                    v["dps"] = json!(r.dps);
                    v["pack_dps"] = json!(r.pack_dps);
                    v["first_cycle_dps"] = json!(r.first_cycle_dps);
                    v["cycle_seconds"] = json!(r.cycle_seconds);
                    v["waiting"] = json!(r.waiting);
                    v["result_fight"] = json!(r.fight);
                    v["result_kills"] = json!(r.kills);
                    v["one_target"] = json!(r.one_target);
                    v["opener_first"] = json!(r.opener_first);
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

/// The build's skills, by name, as the steps' lists offer them.
fn skill_names(w: &RotationWorked) -> Vec<String> {
    w.build.skills.iter().map(|s| s.name.clone()).collect()
}

pub fn window(
    ctx: &egui::Context,
    r: &mut RotationWindow,
    fold: &mut super::title_bar::Fold,
) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard, but while the name box is typed in
        // (`typing`, acted on by the app's `keyboard_while_typing`).
        .with_active(false)
        .with_inner_size([640.0, 620.0])
        .with_min_inner_size(fold.least(MIN_SIZE));
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("rotation"),
            builder,
            |ui, _class| {
                let bar = super::title_bar::show(ui, WINDOW_TITLE, fold);
                if bar.closed {
                    r.open = false;
                    return;
                }
                if bar.folded {
                    // No box to type in: the game gets the keyboard back.
                    r.typing = false;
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
        Poisoned::Auto => "as it is then",
        Poisoned::Yes => "always",
        Poisoned::No => "never",
    }
}

/// How far a step's card is indented from the window's edge: Ches asked
/// (2026-12-21) for each step to be its own indented card, so the steps
/// read as a list under their heading.
const CARD_INDENT: f32 = 18.0;

/// The picked step's card edge: the gold of the grid's main-target ring.
const PICKED: egui::Color32 = egui::Color32::from_rgb(232, 196, 104);

/// One step's card: its number, skill (and part), times in a row, buttons
/// to move or remove it, and its settings, folded under "Settings" with a
/// line saying what's set ([`Step::summary`]). `open`: its settings show.
#[allow(clippy::too_many_arguments)]
fn step_card(
    ui: &mut Ui,
    i: usize,
    count: usize,
    step: &mut Step,
    open: &mut bool,
    picked: bool,
    clicked: &mut bool,
    skills: &[String],
    parts: &[String],
    pack: u32,
) -> Option<RowChange> {
    let mut change = None;
    // The picked card's edge in gold, as the grid's ring round the main
    // target, so the two read as one thing.
    let stroke = if picked {
        egui::Stroke::new(2.0, PICKED)
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke
    };
    // Indented by an outer margin, not by space in a `ui.horizontal`: a
    // frame inside a horizontal row lays its own contents out left to
    // right too, which put the card's lines side by side and squeezed
    // the summary into a column one letter wide (seen on the PC harness).
    let card = egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .stroke(stroke)
        .corner_radius(4.0)
        .inner_margin(8.0)
        .outer_margin(egui::Margin {
            left: CARD_INDENT as i8,
            ..Default::default()
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            stable(ui, ("rotation-step", i), |ui| {
                change = step_card_inside(ui, i, count, step, open, skills, parts, pack);
            });
        });
    // A click anywhere on the card picks it, its buttons and boxes
    // included (editing a step shows it on the grid too). Read from the
    // pointer rather than a click sense over the card: a sense added after
    // the card's widgets would sit on top of them and take their clicks.
    // Only a click on this window's own layer counts, not one on a
    // drop-down list open over the card. The click is copied out of
    // `ui.input` before `layer_id_at` is asked: `input` holds the
    // context's lock while its closure runs and `layer_id_at` takes it
    // again, which froze the window on the first click over a card.
    let rect = card.response.rect;
    let click = ui.input(|inp| {
        inp.pointer
            .primary_clicked()
            .then(|| inp.pointer.interact_pos())
            .flatten()
    });
    if let Some(p) = click
        && rect.contains(p)
        && ui.ctx().layer_id_at(p) == Some(ui.layer_id())
    {
        *clicked = true;
    }
    ui.add_space(4.0);
    change
}

/// The card's contents ([`step_card`] draws the card round them).
#[allow(clippy::too_many_arguments)]
fn step_card_inside(
    ui: &mut Ui,
    i: usize,
    count: usize,
    step: &mut Step,
    open: &mut bool,
    skills: &[String],
    parts: &[String],
    pack: u32,
) -> Option<RowChange> {
    let mut change = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{}.", i + 1)).strong());
        // The skill's icon on the box and each row of its list (Ches's
        // rule, 2026-12-21: a skill's icon wherever it's named).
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
        // A rotation pasted from someone else, or a gem taken out since:
        // the step stays as it was sent, and says why it counts for
        // nothing, rather than going or turning into another skill.
        if !skills.contains(&step.skill) {
            ui.colored_label(BAD, "not in your build");
        }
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
        // A toggle of our own, not a CollapsingHeader: the folded card
        // shows the summary on the same line as "Settings", which a
        // header can't hold beside it.
        let arrow = if *open { "▾" } else { "▸" };
        if ui
            .selectable_label(*open, format!("{arrow} Settings"))
            .on_hover_text(
                "This step's settings: Ambushing, Poisoned, how far the enemy is, what it \
                 reaches and leaves",
            )
            .clicked()
        {
            *open = !*open;
        }
        if !*open {
            let summary = step.summary(pack);
            let text = if summary.is_empty() {
                "as Path of Building has it".to_owned()
            } else {
                summary
            };
            ui.label(RichText::new(text).color(MUTED));
        }
    });
    if !*open {
        return change;
    }
    ui.horizontal_wrapped(|ui| {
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
        if ui
            .checkbox(
                &mut step.necrotic,
                (
                    super::gem_icons::debuff_atoms(
                        "Necrotic Poison",
                        super::gem_icons::size_for(ui, egui::TextStyle::Body),
                    ),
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
    ui.horizontal(|ui| {
        super::gem_icons::debuff_label(ui, "Enemy Poisoned:", egui::TextStyle::Body).on_hover_text(
            "As it is then: as the rotation has played out by this use. \
             Always or never: whatever came before",
        );
        egui::ComboBox::from_id_salt(("rotation-poisoned", i))
            .selected_text(poisoned_label(step.poisoned))
            .show_ui(ui, |ui| {
                for p in [Poisoned::Auto, Poisoned::Yes, Poisoned::No] {
                    if ui
                        .selectable_label(step.poisoned == p, poisoned_label(p))
                        .clicked()
                    {
                        step.poisoned = p;
                        change = Some(RowChange::Edited);
                    }
                }
            });
    });
    if distance_row(ui, i, step) {
        change = Some(RowChange::Edited);
    }
    if pack > 1 && pack_row(ui, i, step, pack) {
        change = Some(RowChange::Edited);
    }
    if effects_row(ui, i, step) {
        change = Some(RowChange::Edited);
    }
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

/// The distances the window offers, in metres: every one up to 8, where
/// supports change (Close Combat fades from 1 to 3.5 metres, Longshot grows
/// from 3.5 to 7), then up to 12, where accuracy stops falling. A short list
/// rather than a slider, as nobody measures a throw closer than this; the
/// command line takes any.
const DISTANCES: &[f64] = &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 10.0, 12.0];

/// "7 m", or where the distance comes from when the step has none.
fn distance_label(distance: Option<f64>) -> String {
    match distance {
        Some(d) => format!("{d} m"),
        None => "As in Configuration".to_owned(),
    }
}

/// How far the enemy is when the step is used. True if it changed.
fn distance_row(ui: &mut Ui, i: usize, step: &mut Step) -> bool {
    let was = step.distance;
    ui.horizontal(|ui| {
        ui.label("Distance to enemy:").on_hover_text(
            "How far away the enemy is when you use this skill. Supports such as Longshot \
             and Close Combat depend on it, and so does your accuracy. As in Configuration: \
             2 m, unless you set \"Distance to enemy\" there",
        );
        egui::ComboBox::from_id_salt(("rotation-distance", i))
            .selected_text(distance_label(was))
            // Tall enough for the whole list, so no choice is hidden.
            .height(320.0)
            .show_ui(ui, |ui| {
                for d in std::iter::once(None).chain(DISTANCES.iter().copied().map(Some)) {
                    ui.selectable_value(&mut step.distance, d, distance_label(d));
                }
            });
    });
    step.distance != was
}

/// With a pack: how many enemies the step reaches, and spreads poison to.
fn pack_row(ui: &mut Ui, i: usize, step: &mut Step, pack: u32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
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
    Pasted(Rotation),
}

/// The room kept in the rotations' row for what follows the picker:
/// Rename, New and Delete, and some of whose build it is.
const BESIDE_THE_PICKER: f32 = 290.0;

/// The build's rotations: which is shown, renaming it, a new one,
/// removing it, and whose build it is (right, muted).
fn rotations_row(ui: &mut Ui, r: &mut RotationWindow) {
    let names = r.names();
    let mut switch = None;
    ui.horizontal(|ui| {
        ui.label("Rotation:");
        let id = ui.make_persistent_id("rotation-name");
        if r.renaming {
            // The name box takes the picker's place while renaming, so the
            // name isn't shown twice (Ches, 2026-12-21: the row read as a
            // mess); it gets the keyboard at once, and Enter, a click
            // elsewhere or Done ends it.
            let edit = ui.add(
                egui::TextEdit::singleline(&mut r.name_edit)
                    .id(id)
                    .desired_width(160.0)
                    .hint_text("its name"),
            );
            if edit.changed() {
                // Taken while typing ("Rotation" on the way to "Rotation 2")
                // or empty: kept once it's a name of its own.
                let name = r.name_edit.trim().to_owned();
                let taken = names.iter().skip(1).any(|n| *n == name);
                if !name.is_empty() && !taken && name != r.rotation.shown_name() {
                    r.rotation.name = name;
                    r.note = None;
                    r.keep();
                }
            }
            if edit.lost_focus() || ui.button("Done").clicked() {
                r.renaming = false;
            }
        } else {
            // A long name is cut short (whole on hover, and in the list),
            // so the buttons beside it and whose build it is keep their
            // room: the picker used to grow with the name until the
            // build's name lay over Delete and took its clicks (seen
            // 2026-12-25). In a scope of its own, as a drop-down cuts its
            // text at the room the ui has, not at a width asked for.
            let shown = r.rotation.shown_name();
            let room = (ui.available_width() - BESIDE_THE_PICKER).max(100.0);
            ui.scope(|ui| {
                ui.set_max_width(room);
                egui::ComboBox::from_id_salt("rotation-pick")
                    .selected_text(shown.as_str())
                    .truncate()
                    .show_ui(ui, |ui| {
                        for (i, name) in names.iter().enumerate() {
                            if ui.selectable_label(i == 0, name).clicked() && i > 0 {
                                switch = Some(Switch::Pick(name.clone()));
                            }
                        }
                    })
                    .response
                    .on_hover_text(format!(
                        "{shown}\nEach character can keep several rotations (mapping, bossing...)"
                    ));
            });
            if ui.button("Rename").clicked() {
                r.name_edit = r.rotation.shown_name();
                r.renaming = true;
                // Typing goes straight in, without a second click.
                ui.memory_mut(|m| m.request_focus(id));
            }
        }
        if ui
            .button("New")
            .on_hover_text("Start a new, empty rotation")
            .clicked()
        {
            switch = Some(Switch::New);
        }
        if (names.len() > 1 || !r.rotation.steps.is_empty())
            && ui
                .button("Delete")
                .on_hover_text("Drop this rotation (the next one is shown)")
                .clicked()
        {
            switch = Some(Switch::Remove);
        }
        if let Some(whose) = &r.whose {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Cut to the room that's left (egui shows it whole on
                // hover), never drawn over the buttons.
                ui.add(egui::Label::new(RichText::new(whose).small().color(MUTED)).truncate());
            });
        }
    });
    if let Some(s) = switch {
        r.switch(s);
    }
    share_row(ui, r);
}

/// Copy rotation and Paste rotation, and what came of the last one. A row
/// of their own, with the words spelled out: beside Rename, New and Delete
/// a bare "Copy" would read as making a second one here. Paste reads the
/// clipboard itself, with no box to paste into: the window leaves the
/// keyboard with the game, and one press is all there is to do.
fn share_row(ui: &mut Ui, r: &mut RotationWindow) {
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                !r.rotation.steps.is_empty(),
                egui::Button::new("Copy rotation"),
            )
            .on_hover_text("Copy this rotation as text, to send to someone who has the app")
            .on_disabled_hover_text("Add a step first")
            .clicked()
        {
            r.copy();
        }
        if ui
            .button("Paste rotation")
            .on_hover_text(
                "Add a rotation someone sent you: copy their text, then press this. \
                 Your own rotations stay as they are",
            )
            .clicked()
        {
            r.clip_ask = Some(ClipAsk::Paste);
        }
        if r.clip_ask.is_some() {
            // The app looks at it as the next frame starts.
            ui.ctx().request_repaint();
        }
        if let Some(note) = &r.note {
            let color = if note.bad { BAD } else { MUTED };
            ui.label(RichText::new(&note.text).color(color));
        }
    });
}

/// Said in place of the damage when the build lacks skills the steps use:
/// which, and what to do. Path of Building's own answer names only the
/// first one.
fn missing_line(ui: &mut Ui, missing: &[&str]) {
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(BAD, "Your build doesn't have:");
        for skill in missing {
            super::gem_icons::skill_label(ui, skill, RichText::new(*skill).color(BAD));
        }
    });
    ui.label(
        "The damage can't be worked out without every skill. Add what's missing in the Skills \
         window, or pick another skill on its card.",
    );
}

pub fn contents(ui: &mut Ui, r: &mut RotationWindow, height: f32) {
    if let Some(problem) = &r.problem {
        super::no_build::show(ui, problem);
        return;
    }
    let working = r.about.asking();
    let worked = match &r.about.info {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is working your rotation out...");
            });
            return;
        }
        Some(Err(e)) => {
            let e = e.clone();
            // The rotations stay in reach: if it's this one that Path of
            // Building can't work out, picking another or deleting it is
            // the way on (without them the window was stuck on it).
            rotations_row(ui, r);
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            if ui.button("Try again").clicked() {
                r.about.info = None;
                r.refresh();
            }
            return;
        }
        Some(Ok(w)) => w.clone(),
    };
    rotations_row(ui, r);
    if let Some(m) = &r.mismatch {
        ui.colored_label(BAD, m);
    }
    if worked.build.dps.is_some() && worked.build.skills.is_empty() {
        ui.colored_label(BAD, "Path of Building lists no skills for this build.");
    }
    let skills = skill_names(&worked);
    let mut edited = false;
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            // The result first (Ches, 2026-12-21: below the steps and the
            // fight's settings it was off the bottom of the window, "not
            // seeing it"), so it stays in sight while the steps are edited.
            let shown_step = shown_step(&r.rotation, r.picked_step, &worked);
            outcome(ui, &worked, &r.rotation, shown_step, working);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Steps").strong().size(16.0));
                ui.label(
                    RichText::new("in the order you use them; the rotation repeats").color(MUTED),
                );
            });
            let count = r.rotation.steps.len();
            // How many a step reaches and spreads to is set by count only
            // on a pack on one spot (kept before the grid): on a layout
            // each step's area decides.
            let pack = if r.rotation.layout.is_some() {
                1
            } else {
                r.rotation.pack()
            };
            let mut change = None;
            for i in 0..count {
                let parts = worked.parts_of(&r.rotation.steps[i].skill).to_vec();
                let mut open = r.open_steps.contains(&i);
                let mut clicked = false;
                if let Some(c) = step_card(
                    ui,
                    i,
                    count,
                    &mut r.rotation.steps[i],
                    &mut open,
                    shown_step == Some(i),
                    &mut clicked,
                    &skills,
                    &parts,
                    pack,
                ) {
                    change = Some(c);
                }
                if clicked {
                    r.picked_step = Some(i);
                }
                if open {
                    r.open_steps.insert(i);
                } else {
                    r.open_steps.remove(&i);
                }
            }
            // The unfolded steps follow their steps when moved or removed.
            let swap = |set: &mut BTreeSet<usize>, a: usize, b: usize| {
                let (has_a, has_b) = (set.remove(&a), set.remove(&b));
                if has_a {
                    set.insert(b);
                }
                if has_b {
                    set.insert(a);
                }
            };
            match change {
                Some(RowChange::Up(i)) => {
                    r.rotation.steps.swap(i, i - 1);
                    swap(&mut r.open_steps, i, i - 1);
                    r.picked_step = Some(i - 1);
                }
                Some(RowChange::Down(i)) => {
                    r.rotation.steps.swap(i, i + 1);
                    swap(&mut r.open_steps, i, i + 1);
                    r.picked_step = Some(i + 1);
                }
                Some(RowChange::Remove(i)) => {
                    r.rotation.steps.remove(i);
                    r.picked_step = None;
                    r.open_steps = r
                        .open_steps
                        .iter()
                        .filter(|&&j| j != i)
                        .map(|&j| if j > i { j - 1 } else { j })
                        .collect();
                }
                Some(RowChange::Edited) | None => {}
            }
            edited |= change.is_some();
            ui.horizontal(|ui| {
                ui.add_space(CARD_INDENT);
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
            });
            if !r.rotation.steps.is_empty() {
                super::look::separator(ui);
                let summary = fight_summary(&r.rotation);
                let header =
                    egui::CollapsingHeader::new(RichText::new("The fight").strong().size(16.0))
                        .id_salt("rotation-fight")
                        .show(ui, |ui| fight(ui, r, &worked));
                if header.body_returned == Some(true) {
                    edited = true;
                }
                if header.body_returned.is_none() {
                    ui.label(RichText::new(summary).color(MUTED));
                }
            }
            if !worked.unknown_settings.is_empty() {
                ui.colored_label(
                    BAD,
                    format!(
                        "This Path of Building has no setting {} (a patch turned off in the \
                         Configuration window?): those steps are worked out without it.",
                        worked.unknown_settings.join(", ")
                    ),
                );
            }
        });
    if edited {
        r.edited();
    }
}

/// A sub-heading inside "The fight": a muted, small-caps word or two over
/// the settings it groups, so the list reads as a few short groups rather
/// than one long column of controls.
fn group(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).strong().color(MUTED));
}

/// A one-line summary of the fight's settings, shown beside "The fight"
/// while it's folded: where the enemies stand, whether they die, the
/// tougher one, and what fills a cooldown. Only what's set, in the words
/// the controls use.
fn fight_summary(r: &Rotation) -> String {
    let mut parts = Vec::new();
    parts.push(match r.layout {
        Some(l) => format!("{} ({})", l.preset.label(), enemies_label(r.pack(), "")),
        None if r.pack() > 1 => format!("{} enemies on one spot", r.pack()),
        None => "one enemy".to_owned(),
    });
    if r.kills {
        parts.push(match r.enemy_life {
            Some(l) => format!("enemies die ({} life)", dps_number(l)),
            None => "enemies die".to_owned(),
        });
        if let Some(t) = r.tough {
            parts.push(format!("a tougher one (x{t:.1} life)"));
        }
    }
    if let Some(s) = r.fight_given() {
        parts.push(format!("bosses die in about {s:.0} s"));
    }
    if let Some(o) = r.opener_given() {
        parts.push(format!("set before the fight: {}", o.label()));
    }
    if let Some(e) = r.enemy {
        parts.push(format!("against: {}", e.label().to_lowercase()));
    }
    parts.push(if r.wait {
        "waits out cooldowns".to_owned()
    } else {
        match &r.filler {
            Some(s) => format!("{s} while a cooldown runs"),
            None => "the last step's skill while a cooldown runs".to_owned(),
        }
    });
    if r.no_triggers {
        parts.push("triggered skills not counted".to_owned());
    }
    parts.join(" · ")
}

/// "Fighting:": the kind of enemy the rotation is worked out against
/// ([`Rotation::enemy`]). True if another was picked.
fn enemy_row(ui: &mut Ui, rotation: &mut Rotation) -> bool {
    // With none picked, what it comes to depends on "Enemies die"
    // (Rotation::played_with), so the choice says which it is now.
    let unset = if rotation.kills {
        "Normal monsters (as they die)"
    } else {
        "As in Configuration"
    };
    let label = |e: Option<Enemy>| e.map_or(unset, Enemy::label);
    let before = rotation.enemy;
    ui.horizontal(|ui| {
        ui.label("Fighting:");
        egui::ComboBox::from_id_salt("rotation-enemy")
            .selected_text(label(rotation.enemy))
            .show_ui(ui, |ui| {
                for e in std::iter::once(None).chain(Enemy::ALL.into_iter().map(Some)) {
                    ui.selectable_value(&mut rotation.enemy, e, label(e));
                }
            })
            .response
            .on_hover_text(
                "What every step is worked out against. Damage against Rare and Unique \
                 enemies (Honed Blade) counts for all but a normal monster. A boss is taken \
                 at your own level, a pinnacle boss at level 82 with more armour and \
                 resistances. Next passives and the tree's Power follow it when they rank by \
                 this rotation.",
            );
    });
    rotation.enemy != before
}

/// How long the player's bosses last ([`Rotation::fight`]): here and with
/// the optimizer's goal, the same number, typed or the boss timer's
/// `average` of the bosses this rotation fights. True once a change is
/// made: not at every step of a drag or key typed, as each is a round of
/// PoB.
pub fn fight_length(ui: &mut Ui, fight: &mut FightLength, average: Option<Average>) -> bool {
    use pricer_core::rotation::{FIGHT_RANGE, FIGHT_START};
    let average = average.filter(Average::enough);
    let mut done = false;
    ui.horizontal(|ui| {
        let mut on = fight.seconds.is_some();
        if ui
            .checkbox(&mut on, "My bosses die in about")
            .on_hover_text(
                "On: damage is counted over a fight this long, from its first second. \
                 Damage that comes late, like long poisons, counts only as far as it's dealt \
                 before the boss dies. Fights a quarter shorter to a quarter longer are \
                 averaged.\n\
                 Off: damage is counted once everything has built up, as on a boss that lives \
                 for minutes.\n\
                 Kept with the rotation: everything that ranks by it follows.",
            )
            .changed()
        {
            *fight = match (&average, on) {
                (_, false) => FightLength::default(),
                // A measured time beats a guess.
                (Some(a), true) => FightLength::of(a),
                (None, true) => FightLength {
                    seconds: Some(FIGHT_START),
                    timed: false,
                },
            };
            done = true;
        }
        if let Some(seconds) = &mut fight.seconds {
            let resp = ui.add(
                egui::DragValue::new(seconds)
                    .range(FIGHT_RANGE.0..=FIGHT_RANGE.1)
                    .speed(0.1)
                    .max_decimals(0)
                    .update_while_editing(false)
                    .suffix(" seconds"),
            );
            if resp.changed() {
                // Set by hand: the timer's next average mustn't undo it.
                fight.timed = false;
            }
            done |= (resp.changed() && !resp.dragged()) || resp.drag_stopped();
        } else {
            ui.label(RichText::new("(off: counted as a long fight)").color(MUTED));
        }
    });
    if fight.seconds.is_none() {
        return done;
    }
    ui.horizontal(|ui| {
        ui.add_space(20.0);
        let Some(a) = average else {
            let text = if fight.timed {
                "Follows your boss timer once 3 kills are timed"
            } else {
                "Time 3 bosses with the hourglass to use your own average"
            };
            ui.label(RichText::new(text).color(MUTED));
            return;
        };
        let mut timed = fight.timed;
        if ui
            .checkbox(
                &mut timed,
                format!("Use my boss timer ({})", average_words(&a)),
            )
            .on_hover_text(
                "The length is your own average over your last 20 timed kills, and keeps up \
                 with it as you time more. A rotation against a pinnacle boss goes by your \
                 pinnacle kills, any other by the rest.",
            )
            .changed()
        {
            if timed {
                *fight = FightLength::of(&a);
            } else {
                fight.timed = false;
            }
            done = true;
        }
    });
    done
}

/// `average 9.4 s over 12 kills`.
fn average_words(a: &Average) -> String {
    format!(
        "average {} over {} kills",
        pricer_core::boss_times::shown(a.seconds),
        a.kills
    )
}

/// The traps set before the boss wakes ([`Opener`]): the switch, and how many
/// of each trap the build throws. Nothing for a build without a trap, which
/// would only be one more control that does nothing. True once a change is
/// made.
fn opener_row(ui: &mut Ui, rotation: &mut Rotation, worked: &RotationWorked) -> bool {
    use pricer_core::rotation::{OPENER_MAX, Opener, THROWN_TRAPS};
    let kept = |skill: &str| {
        let opener = rotation.opener.as_ref();
        opener.is_some_and(|o| o.count(skill) > 0)
    };
    let traps: Vec<&str> = THROWN_TRAPS
        .iter()
        .copied()
        .filter(|t| worked.build.skill_named(t).is_some() || kept(t))
        .collect();
    if traps.is_empty() {
        return false;
    }
    let mut done = false;
    ui.horizontal_wrapped(|ui| {
        let mut on = rotation.opener.as_ref().is_some_and(|o| !o.off);
        let timed = rotation.fight.is_some();
        if ui
            .add_enabled(
                timed,
                egui::Checkbox::new(&mut on, "Traps set before the boss wakes"),
            )
            .on_hover_text(
                "Traps thrown during the boss's intro, all going off as it becomes active. \
                 They cost no fight time. Set how many you get down: a short intro leaves time \
                 for one, or none.\n\
                 The result shows the DPS with and without them. Poison Trap's clouds keep only \
                 one Poison between them on an enemy, so a second one adds little.\n\
                 Kept with the rotation: everything that ranks by it follows.",
            )
            .on_disabled_hover_text(
                "Needs \"My bosses die in about\" above: traps thrown once are worth nothing \
                 in an endless fight.",
            )
            .changed()
        {
            match &mut rotation.opener {
                Some(o) => o.off = !on,
                // One of each to start: how many depends on the boss's
                // intro, so the least that shows what they do.
                None => {
                    let mut o = Opener::default();
                    for t in &traps {
                        o.set(t, 1);
                    }
                    rotation.opener = Some(o);
                }
            }
            done = true;
        }
        if !on || !timed {
            return;
        }
        let Some(opener) = &mut rotation.opener else {
            return;
        };
        for t in &traps {
            let mut count = opener.count(t);
            super::gem_icons::skill_label(ui, t, *t);
            let resp = ui.add(
                egui::DragValue::new(&mut count)
                    .range(0..=OPENER_MAX)
                    .speed(0.05)
                    .update_while_editing(false),
            );
            if resp.changed() {
                opener.set(t, count);
            }
            done |= (resp.changed() && !resp.dragged()) || resp.drag_stopped();
        }
        // Which goes first matters to Careful Planning and the like; with
        // one kind there's nothing to pick.
        let kinds: Vec<String> = traps
            .iter()
            .filter(|t| opener.count(t) > 0)
            .map(|t| (*t).to_owned())
            .collect();
        if kinds.len() > 1 {
            ui.label(RichText::new("·").color(MUTED));
            for t in &kinds {
                let first = opener.traps.first().is_some_and(|x| x.skill == *t);
                super::gem_icons::paint_skill(ui, t, ui.text_style_height(&egui::TextStyle::Body));
                if ui
                    .selectable_label(first, format!("{t} first"))
                    .on_hover_text(
                        "Traps go off in the order you placed them, one of each kind in turn. \
                         Careful Planning, Prospero's Pact and Devastating Devices give the \
                         first, second and third a bonus each. The DPS of each order is shown \
                         with the result.",
                    )
                    .clicked()
                    && !first
                {
                    opener.throw_first(t);
                    done = true;
                }
            }
        }
        // Past the limit the oldest go, which the notes say too; here so it
        // shows beside the numbers.
        let limit = worked
            .numbers
            .iter()
            .flat_map(|a| &a.variants)
            .filter_map(|v| v.trap_limit)
            .reduce(f64::max);
        if let Some(limit) = limit {
            let (total, over) = (opener.total(), f64::from(opener.total()) > limit);
            let text = format!("{total} of {limit:.0} (your Trap Limit)");
            ui.label(RichText::new(text).color(if over { BAD } else { MUTED }));
        }
    });
    done
}

/// The DPS with each kind of trap thrown first, side by side, the better one
/// standing out (Ches, 2026-12-26: which to throw first). Said in words when
/// it makes no difference: two equal numbers would look like a fault.
fn opener_orders(ui: &mut Ui, r: &RotationResult) {
    let Some(best) = r.opener_first.iter().map(|(_, d)| *d).reduce(f64::max) else {
        return;
    };
    if r.opener_makes_no_difference() {
        ui.label(
            RichText::new("Whichever trap you throw first, the DPS is the same.").color(MUTED),
        );
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for (i, (trap, dps)) in r.opener_first.iter().enumerate() {
            if i > 0 {
                ui.label(RichText::new("·").color(MUTED));
            }
            let better = *dps >= best;
            super::gem_icons::skill_label(
                ui,
                trap,
                RichText::new(format!("{trap} first: {} DPS", dps_number(*dps))).color(if better {
                    RISING
                } else {
                    MUTED
                }),
            );
        }
    });
}

/// "The fight": everything about the enemies and the time between steps,
/// the same for every step (where they stand, whether they die, what
/// fills a cooldown, the serpent, triggered skills). Folded by default
/// with [`fight_summary`] beside it, as these are set once and then left:
/// shown open they filled half the window (Ches, 2026-12-21). True if
/// anything changed.
fn fight(ui: &mut Ui, r: &mut RotationWindow, worked: &RotationWorked) -> bool {
    let mut edited = false;
    group(ui, "Enemies");
    // Where the enemies stand (the pack layout, 2026-12-20):
    // a preset and its spacing, and a picture of it with a
    // step's area drawn round the main target.
    if super::pack_grid::picker(ui, &mut r.rotation) {
        edited = true;
    }
    if enemy_row(ui, &mut r.rotation) {
        edited = true;
    }
    // The grid itself is drawn with the result, always (Ches,
    // 2026-12-21), showing the step whose card was clicked.
    let layout = r.rotation.layout();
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
                 map monsters unless \"Fighting\" says otherwise.",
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
                    "Each enemy's life, on average: the outcome is averaged over \
                     enemies with half to one and a half times it. Path of Building's \
                     own, until you change it: a normal monster at the Configuration's enemy level (magic \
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
    // Enemies that die are fought from the start already.
    if !r.rotation.kills {
        let mut length = r.rotation.fight_length();
        edited |= fight_length(ui, &mut length, r.averages.of(r.rotation.boss_kind()));
        r.rotation.set_fight_length(length);
    }
    if !r.rotation.kills && opener_row(ui, &mut r.rotation, worked) {
        edited = true;
    }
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
                    "Gives one enemy more life than the rest: the one nearest you, struck first (on Boss + adds, the boss). The rest die fast and it's left standing alone, as a rare's pack plays. The outcome says how long it takes to die. Path of Building still works every hit out against the kind of enemy picked in \"Fighting\", so damage against Rare or Unique enemies counts on all of them or none.",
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
                        "How many times the others' life it has. The game doesn't publish rare or boss life, so pick it: a few times for a rare, far more for a boss",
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
    group(ui, "While a cooldown runs");
    ui.horizontal(|ui| {
        // "Use:" under the group's heading, which already says when.
        ui.label("Use:");
        let now = if r.rotation.wait {
            "wait".to_owned()
        } else {
            match &r.rotation.filler {
                Some(s) => format!("use {s}"),
                None => "use the last step's skill".to_owned(),
            }
        };
        let icon = super::gem_icons::size_for(ui, egui::TextStyle::Body);
        // The skill the filler uses, for its icon: the one picked, else
        // the last step's.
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
            Some(skill) => combo.selected_text((super::gem_icons::skill_atom(skill, icon), now)),
            None => combo.selected_text(now),
        };
        combo.show_ui(ui, |ui| {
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
                let on = !r.rotation.wait && r.rotation.filler.as_deref() == Some(s.skill.as_str());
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
                Some(s) => {
                    combo.selected_text((super::gem_icons::skill_atom(s, icon), format!("use {s}")))
                }
                None => combo.selected_text("the same"),
            };
            combo.show_ui(ui, |ui| {
                if ui
                    .selectable_label(r.rotation.filler_unpoisoned.is_none(), "the same")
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
                    let on = r.rotation.filler_unpoisoned.as_deref() == Some(s.skill.as_str());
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
                .selected_text(enemies_label(r.rotation.serpent_targets, "the whole pack"))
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
             Vipers biting in Pestilent Volley's gas cloud on a Poisoned target, \
             Engage's and Gladiator's Prowess's explosions, Cyclone's blood waves \
             and sand disks for its first 6 s after Gladiator's Prowess, and \
             Intimidate's shockwaves",
        )
        .changed()
    {
        r.rotation.no_triggers = !on;
        edited = true;
    }
    edited
}

/// The rotation's damage, first in the window: the headline numbers in a
/// box of their own, and the details (each step's share, each skill used
/// alone, the notes) folded under "Breakdown", which most looks don't need.
/// `working`: Path of Building is working a change out (the numbers shown
/// are the last ones until it answers).
fn outcome(
    ui: &mut Ui,
    w: &RotationWorked,
    rotation: &Rotation,
    shown_step: Option<usize>,
    working: bool,
) {
    if rotation.steps.is_empty() {
        ui.label(
            RichText::new("Add your skills in the order you use them, e.g. Shroud, Viper Strike, Pestilent Volley, Viper's Bite.")
                .color(MUTED),
        );
        return;
    }
    let skills = skill_names(w);
    let missing = rotation.missing_skills(&skills);
    if !missing.is_empty() {
        missing_line(ui, &missing);
    } else if let Some(p) = &w.problem {
        ui.colored_label(BAD, p);
    }
    let Some(r) = &w.result else {
        if working {
            ui.spinner();
        }
        return;
    };
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(4.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            headline(ui, r, working);
            ui.add_space(6.0);
            grid(ui, rotation, shown_step, r);
            egui::CollapsingHeader::new("Breakdown")
                .id_salt("rotation-breakdown")
                .show(ui, |ui| breakdown(ui, w, r));
        });
}

/// The step the grid shows and whose card is highlighted: the one
/// clicked, else the first with an area (the grid's circle says the most
/// then), else the first.
fn shown_step(rotation: &Rotation, picked: Option<usize>, w: &RotationWorked) -> Option<usize> {
    let count = rotation.steps.len();
    if let Some(i) = picked.filter(|i| *i < count) {
        return Some(i);
    }
    let has_area = |i: &usize| {
        let skill = &rotation.steps[*i].skill;
        w.result
            .iter()
            .flat_map(|res| &res.steps)
            .any(|s| s.name == *skill && s.radius.is_some())
    };
    (0..count).find(has_area).or((count > 0).then_some(0))
}

/// The pack's grid, always drawn (Ches, 2026-12-21: it had been folded
/// away with the fight's settings), with the shown step on it: its area
/// round the main target and the enemies inside lit; beside it that
/// step's numbers (how many it reached a use, its damage, what it was
/// worked out under).
fn grid(ui: &mut Ui, rotation: &Rotation, shown: Option<usize>, r: &RotationResult) {
    // The step's row of the outcome: by its skill, the first such row
    // (a skill used in two steps is worked out the same way in both).
    let row = shown
        .and_then(|i| rotation.steps.get(i))
        .and_then(|st| r.steps.iter().find(|s| s.name == st.skill));
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_max_width(super::pack_grid::SIDE);
            super::pack_grid::picture(
                ui,
                rotation.layout(),
                row.and_then(|s| s.radius.map(|rad| (s.name.as_str(), rad))),
                row.map(|s| s.reached),
                rotation.tough_given().is_some(),
            );
        });
        ui.vertical(|ui| {
            if let (Some(i), Some(s)) = (shown, row) {
                super::gem_icons::skill_label(
                    ui,
                    &s.name,
                    RichText::new(format!("{}. {}", i + 1, s.label)).strong(),
                );
                if r.pack > 1 {
                    let area = s
                        .radius
                        .map(|rad| format!(" ({rad:.1} m round the main target)"))
                        .unwrap_or_default();
                    ui.label(format!(
                        "Reaches {:.1} of {} enemies a use{area}",
                        s.reached, r.pack
                    ));
                }
                let mut damage = format!(
                    "Hit {} · Hit DPS {} · Ailment DPS {}",
                    dps_number(s.hit),
                    dps_number(s.hit_dps),
                    dps_number(s.ailment_dps)
                );
                if r.pack > 1 {
                    damage.push_str(&format!(" · Pack DPS {}", dps_number(s.pack_dps)));
                }
                ui.label(damage);
                if !s.conditions.is_empty() {
                    super::gem_icons::debuff_label(
                        ui,
                        RichText::new(format!("Worked out with: {}", s.conditions.join(", ")))
                            .small()
                            .color(MUTED),
                        egui::TextStyle::Small,
                    );
                }
            }
            ui.label(
                RichText::new("Click a step's card to show it here.")
                    .small()
                    .color(MUTED),
            );
        });
    });
}

/// The numbers that answer "how good is it": with a pack, the whole
/// pack's DPS first (what mapping is about), then the main target's; how
/// fast a pack dies, the tough one, and the same rotation on one target.
fn headline(ui: &mut Ui, r: &RotationResult, working: bool) {
    // What the numbers are over, said beside them.
    let over = match r.fight {
        Some(f) => format!("over a fight of about {:.0} s", f.seconds),
        None => "once built up".to_owned(),
    };
    let big = |text: String| RichText::new(text).size(20.0).strong().color(RISING);
    if r.pack > 1 {
        ui.horizontal_wrapped(|ui| {
            ui.label(big(format!("{} DPS", dps_number(r.pack_dps))));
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
            if working {
                ui.spinner();
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("{} DPS", dps_number(r.dps)))
                    .size(16.0)
                    .strong()
                    .color(RISING),
            );
            ui.label(RichText::new(format!("on the main target, {over}")).color(MUTED));
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.label(big(format!("{} DPS", dps_number(r.dps))));
            ui.label(RichText::new(over).color(MUTED));
            if working {
                ui.spinner();
            }
        });
    }
    if let Some(without) = r.fight.and_then(|f| f.no_opener_dps) {
        ui.label(
            RichText::new(format!(
                "{} DPS without the traps set before the fight",
                dps_number(without)
            ))
            .color(MUTED),
        );
    }
    opener_orders(ui, r);
    if let Some(long) = r.fight.and_then(|f| f.long_dps) {
        ui.label(RichText::new(format!("{} DPS in a long fight", dps_number(long))).color(MUTED));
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
        // Said as a range, or a life typed in would seem to be the only
        // one played, and the seconds not to follow from it.
        let mut more = match k.lives {
            Some((least, most)) => format!(
                "{} life on average ({} to {})",
                dps_number(k.life),
                dps_number(least),
                dps_number(most)
            ),
            None => format!("{} life each", dps_number(k.life)),
        };
        if let Some(b) = k.bursts_per_pack.filter(|b| *b > 0.0) {
            more.push_str(&format!(" · {b:.1} Plague Bursts a pack"));
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(what).size(16.0).strong().color(RISING));
            let more = ui.label(RichText::new(more).color(MUTED));
            if k.lives.is_some() {
                more.on_hover_text(
                    "A kill takes whole uses of a skill, so at any one life a little more \
                     damage does nothing or saves a whole use. Every number here is \
                     averaged over enemies with half to one and a half times this life, \
                     and so are the scores of passives, gems and items by this rotation.",
                );
            }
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
    ui.label(
        RichText::new(format!(
            "First cycle {} DPS · a cycle every {:.2} s",
            dps_number(r.first_cycle_dps),
            r.cycle_seconds
        ))
        .small()
        .color(MUTED),
    );
}

/// The details under "Breakdown": hits and each ailment on the main
/// target, the poisons left as a cycle ends, each step's share, each skill
/// used alone, and the notes on what Path of Building can't count.
fn breakdown(ui: &mut Ui, w: &RotationWorked, r: &RotationResult) {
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
        .num_columns(if pack { 7 } else { 6 })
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
            ] {
                if h == "Pack DPS" && !pack {
                    continue;
                }
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for s in &r.steps {
                // What the step was worked out under (Ambushing, enemy
                // Poisoned...) on a hover over its name: as a column it was
                // the widest of all and ran past the window's edge.
                let name = super::gem_icons::skill_label(ui, &s.name, &s.label);
                if !s.conditions.is_empty() {
                    name.on_hover_text(format!("Worked out with: {}", s.conditions.join(", ")));
                }
                // Thrown once a fight, not once a cycle.
                ui.label(match s.before_fight {
                    0 => format!("{:.1}", s.uses_per_cycle),
                    n => n.to_string(),
                });
                let time = match (s.use_time, s.cooldown) {
                    (t, Some(cd)) if t > 0.0 => format!("{t:.2} s (cooldown {cd:.1} s)"),
                    (t, _) if t > 0.0 => format!("{t:.2} s"),
                    _ if s.before_fight > 0 => "before the fight".into(),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A rotation saved by something else while the window holds the
    /// build's rotations (the command line, 2026-12-22): it is shown at
    /// the next look, and an edit made before that look doesn't drop it.
    #[test]
    fn a_rotation_saved_elsewhere_is_picked_up_and_not_lost() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::rotation::store(dir.path());
        let build = Path::new("Poison Shadow.xml");
        let key = crate::rotation::build_key(build);
        let named = |name: &str| Rotation {
            name: name.into(),
            steps: vec![Step::new("Viper Strike")],
            ..Rotation::default()
        };
        let mut kept = Kept::default();
        kept.set_picked(&key, &named("Mapping"));
        crate::rotation::write_kept(&store, &kept).unwrap();
        let mut w = RotationWindow::new();
        w.set_store(store.clone());
        w.set_build(build);

        // Saved elsewhere, and picked there. File times can be coarse, so
        // the write is given one of its own rather than slept for.
        let elsewhere = |name: &str, ahead: u64| {
            let mut kept = crate::rotation::read_kept(&store);
            kept.add(&key);
            kept.set_picked(&key, &named(name));
            crate::rotation::write_kept(&store, &kept).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&store)
                .unwrap()
                .set_modified(SystemTime::now() + Duration::from_secs(ahead))
                .unwrap();
        };
        elsewhere("Bossing", 10);
        // An edit before the next look: Mapping stays the one shown, and
        // Bossing is still there.
        w.rotation.wait = true;
        w.edited();
        assert_eq!(w.names(), ["Mapping", "Bossing"]);
        let kept = crate::rotation::read_kept(&store);
        assert_eq!(kept.names(&key), ["Mapping", "Bossing"]);
        assert!(kept.builds[&key].wait);

        // A look with nothing edited shows what was picked elsewhere.
        elsewhere("Third", 20);
        w.kept_looked = None;
        w.set_store(store.clone());
        assert_eq!(w.rotation.name, "Third");
        assert_eq!(w.names().len(), 3);
        // The passive tree is told: one edit here, one write elsewhere.
        assert_eq!(w.kept_times(), 2);

        // The optimizer sets a fight's length: of the one shown, and of
        // another (picking neither), a write since the last look kept.
        let given = |seconds| FightLength {
            seconds: Some(seconds),
            timed: false,
        };
        w.set_fight(build, "Third", given(10.0));
        assert_eq!(w.rotation.fight, Some(10.0));
        elsewhere("Fourth", 30);
        w.set_fight(build, "Mapping", given(25.0));
        let kept = crate::rotation::read_kept(&store);
        assert_eq!(kept.names(&key)[0], "Fourth");
        let of = |name: &str| kept.named(&key, Some(name)).unwrap().fight;
        assert_eq!((of("Third"), of("Mapping")), (Some(10.0), Some(25.0)));
        assert_eq!(of("Fourth"), None);

        // The boss timer's average: for the ones that follow it, shown
        // ("Fourth", picked up from elsewhere just now) or not, and kept.
        // "Third", typed by hand, stays.
        assert_eq!(w.rotation.name, "Fourth");
        let timed = FightLength {
            seconds: Some(10.0),
            timed: true,
        };
        w.set_fight(build, "Fourth", timed);
        w.set_fight(build, "Mapping", timed);
        let averages = Averages {
            map: Some(Average {
                seconds: 7.2,
                kills: 4,
                fastest: 6.0,
                slowest: 9.0,
            }),
            pinnacle: None,
        };
        // Not on a run that must leave the files alone.
        w.follow_timer(averages, false);
        assert_eq!(w.rotation.fight, Some(10.0));
        w.follow_timer(averages, true);
        assert_eq!(w.rotation.fight, Some(7.0));
        let kept = crate::rotation::read_kept(&store);
        let of = |name: &str| kept.named(&key, Some(name)).unwrap().fight;
        assert_eq!((of("Fourth"), of("Mapping")), (Some(7.0), Some(7.0)));
        assert_eq!(of("Third"), Some(10.0));
        // And no write a frame.
        let times = w.kept_times();
        w.follow_timer(averages, true);
        assert_eq!(w.kept_times(), times);
    }

    /// What was unfolded, picked or being renamed was the old build's
    /// rotation: left on, the name typed for it went to the new build's.
    #[test]
    fn another_build_starts_with_its_steps_folded_and_no_rename() {
        let mut w = RotationWindow::new();
        w.set_build(Path::new("a.xml"));
        w.open_steps.insert(3);
        w.picked_step = Some(3);
        w.renaming = true;
        w.set_build(Path::new("b.xml"));
        assert!(w.open_steps.is_empty() && w.picked_step.is_none() && !w.renaming);
    }

    /// Audit (2026-12-26): the skill of a step picked anew, with the old one
    /// named as what fills cooldowns: the fight went on saying "use Viper
    /// Strike", which no step used any more, and was worked out waiting.
    /// (Removing the step did clear it.)
    #[test]
    fn a_filler_goes_with_the_last_step_that_uses_it() {
        let mut w = RotationWindow::new();
        w.rotation.steps = vec![Step::new("Viper Strike"), Step::new("Shroud")];
        w.rotation.filler = Some("Viper Strike".into());
        w.rotation.filler_unpoisoned = Some("Shroud".into());
        w.rotation.steps[0] = Step::new("Viper's Bite");
        w.edited();
        assert_eq!(w.rotation.filler, None, "the last step's skill then");
        assert_eq!(w.rotation.filler_unpoisoned.as_deref(), Some("Shroud"));
        assert!(w.rotation.filler_step().is_some());
    }

    /// Copied from one app and pasted into another: added beside the
    /// build's own rotation of that name, which stays as it was, and shown.
    #[test]
    fn a_pasted_rotation_is_added_and_never_replaces_one() {
        let dir = tempfile::tempdir().unwrap();
        let window = |file: &str, skill: &str| {
            let mut w = RotationWindow::new();
            w.set_store(dir.path().join(file));
            w.set_build(Path::new("build.xml"));
            w.rotation = Rotation {
                name: "Bossing".into(),
                steps: vec![Step::new(skill)],
                ..Rotation::default()
            };
            w.edited();
            w
        };
        let mut from = window("friend.json", "Cyclone");
        from.copy();
        let Some(ClipAsk::Copy(code)) = from.take_clip_ask() else {
            panic!("nothing to copy: {:?}", from.note);
        };
        from.copied(Ok(()));
        assert!(from.note.as_ref().is_some_and(|n| !n.bad));

        let mut to = window("mine.json", "Viper Strike");
        to.pasted(Some(&code));
        assert_eq!(to.names(), ["Bossing 2", "Bossing"]);
        assert_eq!(to.rotation.steps[0].skill, "Cyclone");
        assert!(
            to.note
                .as_ref()
                .is_some_and(|n| n.text.contains("Bossing 2"))
        );
        // Kept on disk, both of them.
        let kept = crate::rotation::read_kept(&dir.path().join("mine.json"));
        let key = crate::rotation::build_key(Path::new("build.xml"));
        assert_eq!(kept.others[&key][0].steps[0].skill, "Viper Strike");

        // Something else on the clipboard, or nothing: said, and nothing
        // changes.
        for text in [Some("Rarity: Rare"), None] {
            to.pasted(text);
            assert!(to.note.as_ref().is_some_and(|n| n.bad));
            assert_eq!(to.names(), ["Bossing 2", "Bossing"]);
        }
    }

    /// Closed while Path of Building worked, and the build changed: the
    /// numbers that come are the old build's. They were kept, and shown
    /// when the window was opened again.
    #[test]
    fn a_closed_window_keeps_no_numbers_of_the_build_before() {
        let mut r = RotationWindow::new();
        r.open = true;
        r.refresh();
        let (id, _) = r.take_asks().pop().expect("the rotation asked for");
        r.open = false;
        r.build_changed();
        r.answered(id, Err("the old build's".into()));
        assert!(r.wants_info(), "asked again when it opens");
    }
}
