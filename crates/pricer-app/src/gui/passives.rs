//! The Next passives window: where to put the next passive points. Path
//! of Building (in the `pob-calc` helper) works out, for each passive the
//! build's tree reaches within a few points, what allocating it and the
//! passives on the way gives; the window lists them best per point first
//! (`pricer_core::passives`). It reads the PoB build only: the game's own
//! tree is never looked at, and nothing is allocated.
//!
//! The window asks; the app does: [`Passives::take_asks`] are the helper's
//! jobs, and their answers come back through [`Passives::answered`].

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::passives::{self, PassivesInfo, RankBy, ranked};
use serde_json::{Value, json};

use super::panel::{BAD, MUTED, RISING};
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Next passives";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const PASSIVES: u64 = 1 << 61;

/// A notable's name, a keystone's.
const NOTABLE: Color32 = Color32::from_rgb(232, 220, 120);
const KEYSTONE: Color32 = Color32::from_rgb(200, 120, 60);

/// The most passives listed.
const SHOWN: usize = 60;

pub struct Passives {
    pub open: bool,
    /// PoB's answer; why not, if it couldn't.
    info: Option<Result<PassivesInfo, String>>,
    /// The job being worked out.
    asking: Option<u64>,
    /// How many points away to look.
    pub depth: u32,
    pub by: RankBy,
    /// Small passives listed too.
    pub small: bool,
    /// The config's choice taken in, once.
    configured: bool,
    /// A new choice of what to rank by, for the app to keep
    /// (`passives_rank`).
    keep: Option<String>,
    /// The build or skill changed while PoB worked: its answer is stale.
    stale: bool,
    /// The skill PoB's numbers are for, as configured (`pob_skill`).
    skill: Option<String>,
    /// A skill picked in the window, for the app to keep (`pob_skill`).
    pub picked_skill: Option<String>,
    /// Whose build it is (`Poison Shadow's build "Poison Shadow"`), from
    /// the app.
    pub whose: Option<String>,
    /// The character playing has no build of their own, from the app.
    pub mismatch: Option<String>,
    /// The game's passive tree key, as configured (`passive_tree_key`).
    pub tree_key: String,
    /// A new tree key picked in the window, for the app to keep.
    keep_key: Option<String>,
    next: u64,
    asks: Vec<(u64, TraderAsk)>,
    /// Why the build can't be used (no PoB build...), from the app.
    pub problem: Option<String>,
}

impl Passives {
    pub fn new() -> Passives {
        Passives {
            open: false,
            info: None,
            asking: None,
            depth: passives::DEFAULT_DEPTH,
            by: RankBy::Both,
            small: false,
            configured: false,
            keep: None,
            stale: false,
            skill: None,
            picked_skill: None,
            whose: None,
            mismatch: None,
            tree_key: String::new(),
            keep_key: None,
            next: 0,
            asks: Vec::new(),
            problem: None,
        }
    }

    /// The config's choice of what to rank by, the first time.
    pub fn configure(&mut self, config: &pricer_core::Config) {
        self.tree_key = config.passive_tree_key.trim().to_uppercase();
        // Another skill picked (here, on the price panel or in the
        // simulator): PoB is asked again for it.
        let skill = config.pob_skill.trim().to_owned();
        if self.skill.as_ref().is_some_and(|s| *s != skill) {
            self.build_changed();
        }
        self.skill = Some(skill);
        if !std::mem::replace(&mut self.configured, true) {
            self.by = RankBy::parse(&config.passives_rank);
        }
    }

    /// What to rank by, when it was changed: for the config.
    pub fn take_keep(&mut self) -> Option<String> {
        self.keep.take()
    }

    /// The tree key, when it was changed in the window: for the config.
    pub fn take_keep_key(&mut self) -> Option<String> {
        self.keep_key.take()
    }

    /// PoB is asked again (the window was opened, the build changed, or
    /// the depth did): once at a time.
    pub fn refresh(&mut self) {
        if self.asking.is_some() {
            return;
        }
        self.next += 1;
        let id = crate::pob_calc::TRADER | PASSIVES | self.next;
        self.asking = Some(id);
        self.asks
            .push((id, TraderAsk::Passives { depth: self.depth }));
    }

    /// Whether PoB's answer is wanted and not yet asked for.
    pub fn wants_info(&self) -> bool {
        self.info.is_none() && self.asking.is_none() && self.problem.is_none()
    }

    pub fn build_changed(&mut self) {
        self.info = None;
        self.stale = self.asking.is_some();
        if self.open {
            self.refresh();
        }
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        std::mem::take(&mut self.asks)
    }

    /// PoB answered (or didn't): whether it was this window's job.
    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) -> bool {
        if self.asking != Some(id) {
            return id & PASSIVES != 0;
        }
        self.asking = None;
        if std::mem::take(&mut self.stale) {
            if self.open {
                self.refresh();
            }
            return true;
        }
        self.info = Some(match answer {
            Ok(TraderAnswer::Passives(info)) => Ok(info),
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        });
        // The depth was changed while PoB worked: asked again for it.
        if let Some(Ok(info)) = &self.info
            && info.depth.is_some_and(|d| d != self.depth)
            && self.open
        {
            self.refresh();
        }
        true
    }

    /// Whether nothing is being worked out (a harness's "ready").
    pub fn settled(&self) -> bool {
        self.asking.is_none()
            && self.asks.is_empty()
            && !(self.open && self.info.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness: the passives as listed.
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            "asking": self.asking.is_some(),
            "depth": self.depth,
            "by": self.by.word(),
            "small": self.small,
            "tree_key": self.tree_key,
            "whose": self.whose,
            "mismatch": self.mismatch,
            "problem": self.problem,
        });
        match &self.info {
            Some(Ok(info)) => {
                let list: Vec<Value> = ranked(info, &self.by, self.small)
                    .iter()
                    .take(SHOWN)
                    .map(|n| {
                        json!({
                            "name": n.name,
                            "kind": n.kind,
                            "points": n.points,
                            "rank": info.rank(n, &self.by),
                            "changes": info.changes(n, &self.by).into_iter().map(|c| c.0).collect::<Vec<_>>(),
                        })
                    })
                    .collect();
                v["stats"] = json!(info.stat_list.iter().map(|s| &s.stat).collect::<Vec<_>>());
                v["skill"] = json!(info.build.main_name());
                v["considered"] = json!(info.nodes.len());
                v["listed"] = json!(list);
            }
            Some(Err(e)) => v["error"] = json!(e),
            None => {}
        }
        v
    }
}

/// The window's least size, in points.
pub const MIN_SIZE: [f32; 2] = [420.0, 300.0];

/// Draws the window; a drag begun on its bar or an edge, for the app to
/// follow (it never takes the keyboard, so Windows won't move it).
pub fn window(ctx: &egui::Context, p: &mut Passives) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // Opened by the tree's key: the game keeps the keyboard.
        .with_active(false)
        .with_inner_size([620.0, 720.0])
        .with_min_inner_size(MIN_SIZE);
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("passives"),
            builder,
            |ui, _class| {
                if super::title_bar::show(ui, WINDOW_TITLE)
                    || ui.ctx().input(|i| i.viewport().close_requested())
                {
                    p.open = false;
                    return;
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    super::look::across(ui, |ui| contents(ui, p, f32::INFINITY))
                });
                super::title_bar::resize_edges(ui);
            },
        )
    });
    hold
}

/// The window's contents: in its window, or in the panel for a harness
/// run. The list is at most `height` tall.
pub fn contents(ui: &mut Ui, p: &mut Passives, height: f32) {
    if let Some(problem) = &p.problem {
        ui.colored_label(BAD, problem);
        return;
    }
    let working = p.asking.is_some();
    let info = match &p.info {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is working out each passive within reach...");
            });
            return;
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            if ui.button("Try again").clicked() {
                p.info = None;
                p.refresh();
            }
            return;
        }
        Some(Ok(info)) => info,
    };
    let skill = info.build.main_name().unwrap_or("the build's main skill");
    let minion = if info.build.minion { "'s minion" } else { "" };
    let build = p.whose.as_deref().unwrap_or("your PoB build");
    ui.label(
        RichText::new(format!(
            "Passives the tree of {build} reaches, by what Path of Building says each \
             (and the passives on the way) adds per point, for {skill}{minion}."
        ))
        .color(MUTED),
    );
    if let Some(m) = &p.mismatch {
        ui.colored_label(BAD, m);
    }
    let mut ask_again = false;
    ui.horizontal_wrapped(|ui| {
        ui.label("Rank by");
        let before = p.by.clone();
        let shown = match &p.by {
            RankBy::Stat(stat) => info.stat_label(stat).to_owned(),
            other => other.label().to_owned(),
        };
        egui::ComboBox::from_id_salt("passives-rank")
            .selected_text(shown)
            .height(400.0)
            .show_ui(ui, |ui| {
                for by in RankBy::MAIN {
                    let label = by.label().to_owned();
                    ui.selectable_value(&mut p.by, by, label);
                }
                ui.separator();
                // PoB's own stats: Poison DPS, Bleed DPS, Armour...
                for s in &info.stat_list {
                    ui.selectable_value(&mut p.by, RankBy::Stat(s.stat.clone()), &s.label);
                }
            })
            .response
            .on_hover_text(
                "Damage and defence: your skill's DPS and your effective hit pool. \
                 Below the line, any stat Path of Building counts that some passive \
                 changes, such as Poison DPS or Bleed DPS.",
            );
        if p.by != before {
            p.keep = Some(p.by.word().to_owned());
        }
        ui.label("within");
        let before = p.depth;
        egui::ComboBox::from_id_salt("passives-depth")
            .selected_text(format!("{} points", p.depth))
            .show_ui(ui, |ui| {
                for d in 1..=passives::MAX_DEPTH {
                    ui.selectable_value(&mut p.depth, d, format!("{d} points"));
                }
            });
        if p.depth != before {
            ask_again = true;
        }
        ui.checkbox(&mut p.small, "Small passives");
        // Picked from a list: the window never takes the keyboard.
        let key_now = p.tree_key.clone();
        let mut key = key_now.clone();
        egui::ComboBox::from_id_salt("passives-tree-key")
            .selected_text(if key.is_empty() {
                "Opens with the tree: off".to_owned()
            } else {
                format!("Opens with the tree ({key})")
            })
            .height(300.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut key, String::new(), "Off");
                let keys = ('A'..='Z')
                    .map(String::from)
                    .chain(('0'..='9').map(String::from))
                    .chain((1..=12).map(|n| format!("F{n}")));
                for k in keys {
                    let label = k.clone();
                    ui.selectable_value(&mut key, k, label);
                }
            })
            .response
            .on_hover_text(
                "The game's passive tree key (P): pressing it in game opens and closes \
                 this window with the tree; Esc or leaving the game closes it. The key is \
                 only watched, never taken from the game. A tree closed by its X button \
                 is missed until the next press.",
            );
        if key != key_now {
            p.tree_key = key.clone();
            p.keep_key = Some(key);
        }
        if working {
            ui.spinner();
        } else if ui
            .button("Work out again")
            .on_hover_text(
                "Ask Path of Building again (it does on its own when the build is saved)",
            )
            .clicked()
        {
            ask_again = true;
        }
    });
    if let Some(skill) = super::panel::skill_picker(ui, &info.build) {
        p.picked_skill = Some(skill);
    }
    if let Some(note) = info.missing_ailments_note() {
        ui.label(RichText::new(note).color(MUTED).small());
    }
    if let (Some(used), Some(level)) = (info.used, info.level) {
        ui.label(
            RichText::new(format!("{used} passive points spent; level {level}.")).color(MUTED),
        );
    }
    super::look::separator(ui);
    let list = ranked(info, &p.by, p.small);
    let what = match &p.by {
        RankBy::Stat(stat) => info.stat_label(stat).to_owned(),
        _ => format!("{skill}'s numbers"),
    };
    if list.is_empty() {
        ui.label(format!(
            "No passive within {} points changes {what}{}.",
            info.depth.unwrap_or(p.depth),
            if p.small {
                ""
            } else {
                " (small passives aside)"
            }
        ));
    }
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (i, n) in list.iter().take(SHOWN).enumerate() {
                let colour = match n.kind.as_str() {
                    "Keystone" => KEYSTONE,
                    "Notable" => NOTABLE,
                    _ => ui.visuals().text_color(),
                };
                let row = ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{}.", i + 1)).color(MUTED));
                    ui.label(RichText::new(&n.name).color(colour).strong());
                    ui.label(RichText::new(n.cost_text()).color(MUTED));
                    for (text, good) in info.changes(n, &p.by) {
                        ui.label(RichText::new(text).color(if good { RISING } else { BAD }));
                    }
                });
                row.response.on_hover_ui(|ui| {
                    ui.label(RichText::new(&n.name).color(colour).strong());
                    if !n.kind.is_empty() && n.kind != "Normal" {
                        ui.label(RichText::new(&n.kind).color(MUTED));
                    }
                    for s in &n.stats {
                        ui.label(s);
                    }
                    if !n.via.is_empty() {
                        super::look::separator(ui);
                        ui.label(RichText::new("On the way:").color(MUTED));
                        for v in n.via.iter().rev() {
                            ui.label(format!("  {}", v.name));
                        }
                    }
                    if let Some(text) = n.dps_before_after(&info.build) {
                        super::look::separator(ui);
                        ui.label(text);
                    }
                    if n.useful_lines().next().is_some() {
                        super::look::separator(ui);
                        ui.label(
                            RichText::new("Allocating it and the passives on the way gives:")
                                .color(MUTED),
                        );
                        for line in n.useful_lines() {
                            ui.label(RichText::new(&line.text).color(if line.good {
                                RISING
                            } else {
                                BAD
                            }));
                        }
                    }
                });
            }
        });
    // The old list stays until PoB's new answer comes.
    if ask_again {
        p.refresh();
    }
}
