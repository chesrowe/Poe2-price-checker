//! Support gems, the skill gem planner: the build optimizer window's
//! "Support gems" tab. How each support gem would change one skill's
//! group. Path of Building (in the `pob-calc` helper) tries every support
//! gem that can support the skill in each support's place and in a socket
//! of its own, and works out what each support there now adds
//! (`pricer_core::gems`). Trying changes nothing; "Put in" makes the change
//! as a plan edit (`Change::AddGem`, in a support's place or a new
//! socket), which the optimizer window sends with its own plan edits.
//!
//! Why it lives in the optimizer (Ches, 2026-12-18): both answer "what
//! should I change in my build?", so they're one window with two tabs. The
//! optimizer's own tab searches the whole build for minutes; this one
//! ranks every support for one skill in seconds, for browsing. It used to
//! sit beside the Skills window's groups; the Skills window's "Compare
//! supports" now opens this tab on the group picked there.
//!
//! The list asks; the app does: [`Gems::take_asks`] are the helper's
//! jobs, and their answers come back through [`Gems::answered`].

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::gems::{self, Filter, GemsInfo, Place};
use pricer_core::passives::RankBy;
use pricer_core::pob::Change;
use serde_json::{Value, json};

use super::panel::{BAD, MUTED, RISING};
use crate::pob_calc::{TraderAnswer, TraderAsk};

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const GEMS: u64 = 1 << 60;

/// A lineage support's name.
const LINEAGE: Color32 = Color32::from_rgb(200, 120, 60);

/// The most gems listed.
const SHOWN: usize = 60;

pub struct Gems {
    /// Shown (the build optimizer is open on its Support gems tab).
    pub open: bool,
    /// The group (from 1) whose skill is tried: picked in the tab, or the
    /// group the Skills window's "Compare supports" was clicked on;
    /// `None`, the main skill (the one PoB's numbers are for).
    group: Option<u32>,
    /// PoB's answer; why not, if it couldn't.
    info: Option<Result<GemsInfo, String>>,
    /// The job being worked out.
    asking: Option<u64>,
    /// The list being worked out again over the skill rotation (the list
    /// is shown, and usable, meanwhile).
    rotating: Option<u64>,
    pub by: RankBy,
    /// Where the listed gems go.
    pub place: Place,
    pub filter: Filter,
    /// The config's choice taken in, once.
    configured: bool,
    /// A new choice of what to rank by, for the app to keep (`gems_rank`).
    keep: Option<String>,
    next: u64,
    asks: Vec<(u64, TraderAsk)>,
    /// Why the build can't be used (no PoB build...), from the app.
    pub problem: Option<String>,
    /// The build or skill changed while PoB worked: its answer is stale.
    stale: bool,
    /// The skill PoB's numbers are for, as configured (`pob_skill`).
    skill: Option<String>,
}

impl Gems {
    pub fn new() -> Gems {
        Gems {
            open: false,
            group: None,
            info: None,
            asking: None,
            rotating: None,
            by: RankBy::Damage,
            place: Place::Best,
            filter: Filter::default(),
            configured: false,
            keep: None,
            next: 0,
            asks: Vec::new(),
            problem: None,
            stale: false,
            skill: None,
        }
    }

    /// The config's choice of what to rank by, the first time.
    pub fn configure(&mut self, config: &pricer_core::Config) {
        // Another skill picked (here, on the price panel, in Next passives
        // or the simulator): PoB is asked again for it.
        let skill = config.pob_skill.trim().to_owned();
        if self.skill.as_ref().is_some_and(|s| *s != skill) {
            self.build_changed();
        }
        self.skill = Some(skill);
        if !std::mem::replace(&mut self.configured, true) {
            self.by = rank_from(&config.gems_rank);
        }
    }

    /// What to rank by, when it was changed: for the config.
    pub fn take_keep(&mut self) -> Option<String> {
        self.keep.take()
    }

    /// PoB is asked again: once at a time.
    pub fn refresh(&mut self) {
        if self.asking.is_some() {
            return;
        }
        // A rotation answer for the old list is no longer wanted.
        self.rotating = None;
        self.next += 1;
        let id = crate::pob_calc::TRADER | GEMS | self.next;
        self.asking = Some(id);
        self.asks.push((id, TraderAsk::Gems { group: self.group }));
    }

    /// The group whose skill is tried (picked in the tab, or sent from
    /// the Skills window). A new group means a new list from PoB.
    pub fn set_group(&mut self, group: Option<u32>) {
        if self.group != group {
            self.group = group;
            self.place = Place::Best;
            self.info = None;
            self.stale = self.asking.is_some();
            if self.open {
                self.refresh();
            }
        }
    }

    /// Whether PoB's answer is wanted and not yet asked for.
    pub fn wants_info(&self) -> bool {
        self.info.is_none() && self.asking.is_none() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed. The old list
    /// stays shown (greyed, nothing put in from it) until the new one comes.
    pub fn build_changed(&mut self) {
        self.stale = self.asking.is_some();
        // The supports' places are the old build's.
        self.place = Place::Best;
        if self.open {
            self.refresh();
        } else {
            self.info = None;
        }
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        std::mem::take(&mut self.asks)
    }

    /// PoB answered (or didn't).
    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) {
        if self.rotating == Some(id) {
            self.rotating = None;
            // Without the rotation's numbers, the list stays as it was.
            if let (Ok(TraderAnswer::Gems(info)), Some(Ok(_))) = (answer, &self.info) {
                self.info = Some(Ok(info));
            }
            return;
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
            Ok(TraderAnswer::Gems(info)) => Ok(info),
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        });
        // A place that's no longer there.
        if let (Some(Ok(info)), Place::Replacing(i)) = (&self.info, self.place)
            && info.support_at(i).is_none()
        {
            self.place = Place::Best;
        }
        // Then the most promising gems over the skill rotation, if the
        // build's kept rotation uses this skill (a quick no otherwise).
        if let Some(Ok(info)) = &self.info {
            self.next += 1;
            let id = crate::pob_calc::TRADER | GEMS | self.next;
            self.rotating = Some(id);
            self.asks
                .push((id, TraderAsk::GemsRotation(Box::new(info.clone()))));
        }
    }

    /// Whether nothing is being worked out (a harness's "ready").
    pub fn settled(&self) -> bool {
        self.asking.is_none()
            && self.rotating.is_none()
            && self.asks.is_empty()
            && !(self.open && self.info.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness: the gems as listed.
    pub fn state(&self) -> Value {
        let place = match self.place {
            Place::Best => json!("best"),
            Place::NewSocket => json!("new"),
            Place::Replacing(i) => json!(i),
        };
        let mut v = json!({
            "open": self.open,
            "group": self.group,
            "asking": self.asking.is_some(),
            "rotating": self.rotating.is_some(),
            "by": self.by.word(),
            "place": place,
            "above_level": self.filter.above_level,
            "used_elsewhere": self.filter.used_elsewhere,
            "retired": self.filter.retired,
            "losses": self.filter.losses,
            "problem": self.problem,
        });
        match &self.info {
            Some(Ok(info)) => {
                let list: Vec<Value> = gems::ranked(info, &self.by, self.place, self.filter)
                    .iter()
                    .take(SHOWN)
                    .map(|(c, t)| {
                        json!({
                            "name": c.name,
                            "target": t.target,
                            "gain": info.gain(&t.outcome, &self.by),
                            "changes": info.changes(&t.outcome, &self.by)
                                .into_iter().map(|c| c.0).collect::<Vec<_>>(),
                        })
                    })
                    .collect();
                let supports: Vec<Value> = info
                    .supports
                    .iter()
                    .map(|s| {
                        json!({
                            "name": s.name,
                            "index": s.index,
                            "enabled": s.enabled,
                            "worth": info.worth(s, &self.by),
                        })
                    })
                    .collect();
                v["skill"] = json!(info.build.main_name());
                v["stats"] = json!(info.stat_list.iter().map(|s| &s.stat).collect::<Vec<_>>());
                v["supports"] = json!(supports);
                v["considered"] = json!(info.candidates.len());
                v["listed"] = json!(list);
            }
            Some(Err(e)) => v["error"] = json!(e),
            None => {}
        }
        v
    }
}

/// What to rank by, from the config: damage when empty.
fn rank_from(word: &str) -> RankBy {
    if word.trim().is_empty() {
        RankBy::Damage
    } else {
        RankBy::parse(word)
    }
}

fn signed_pct(v: f64) -> String {
    format!("{}{:.1}%", if v >= 0.0 { "+" } else { "-" }, v.abs())
}

/// The skill whose group the list is for: every group with an active
/// skill, once each (a group's supports serve all its skills, so the list
/// is per group, named by its first skill). Picking one asks PoB again.
fn group_picker(ui: &mut Ui, g: &mut Gems, info: &GemsInfo) {
    let mut groups: Vec<(u32, &str)> = Vec::new();
    for s in &info.build.skills {
        if !groups.iter().any(|(at, _)| *at == s.at.group) {
            groups.push((s.at.group, &s.name));
        }
    }
    // One group: nothing to pick.
    if groups.len() < 2 {
        return;
    }
    let shown = info
        .group
        .and_then(|at| groups.iter().find(|(g, _)| *g == at))
        .map_or_else(
            || {
                info.build
                    .main_name()
                    .unwrap_or("the main skill")
                    .to_owned()
            },
            |(_, name)| (*name).to_owned(),
        );
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.label("Supports for");
        let icon = super::gem_icons::size_for(ui, egui::TextStyle::Body);
        super::dropdown::combo(
            ui,
            "gems-group",
            groups.len(),
            |c| {
                c.selected_text((super::gem_icons::skill_atom(&shown, icon), shown.clone()))
                    .height(400.0)
            },
            |ui, search| {
                for (at, name) in &groups {
                    if search
                        .skill_row(ui, info.group == Some(*at), name, *name)
                        .is_some_and(|r| r.picked)
                    {
                        picked = Some(*at);
                    }
                }
            },
        )
        .response
        .on_hover_text(
            "The skill whose support gems are tried. This doesn't change the skill the \
                 rest of the app's numbers are for.",
        );
    });
    if let Some(at) = picked {
        g.set_group(Some(at));
    }
}

/// The support gems for one skill's group (the Support gems tab). The
/// list is at most `height` tall. `hold`: a plan edit is on its way, so
/// nothing more is put in yet. A gem put in, as the change to make (the
/// optimizer window sends it as a plan edit).
pub fn contents(ui: &mut Ui, g: &mut Gems, height: f32, hold: bool) -> Option<Change> {
    if let Some(problem) = &g.problem {
        // The optimizer's own tab says it at length; here, one line.
        ui.colored_label(BAD, problem);
        return None;
    }
    let working = g.asking.is_some();
    let busy = working || hold;
    let info = match &g.info {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is trying each support gem on this skill...");
            });
            return None;
        }
        Some(Err(e)) => {
            ui.label(RichText::new(format!("No support gems: {e}.")).color(MUTED));
            if ui.button("Try again").clicked() {
                g.info = None;
                g.refresh();
            }
            return None;
        }
        Some(Ok(info)) => info.clone(),
    };
    // Cloned (a few hundred gems): the picker below changes `g` and may
    // drop its answer while the list is still drawn from it.
    let info = &info;
    // A gem goes in only where PoB lets the group be changed: not a
    // unique's granted skill. (Nor while PoB works or an edit is on its
    // way: `busy`, below, since the places shown may be the old build's.)
    let editable = info.group.is_some() && !info.from_item;
    let mut put = None;
    let skill = info.build.main_name().unwrap_or("the skill");
    let minion = if info.build.minion { "'s minion" } else { "" };
    group_picker(ui, g, info);
    if info.from_item {
        ui.label(
            RichText::new(
                "An item grants this skill: Path of Building doesn't let its gems be \
                 changed, so nothing can be put in.",
            )
            .small()
            .color(MUTED),
        );
    }
    super::gem_icons::skill_label_small(
        ui,
        skill,
        RichText::new(format!(
            "How each support gem would change {skill}{minion}, by Path of Building's numbers."
        ))
        .small()
        .color(MUTED),
    );
    let mut ask_again = false;
    ui.horizontal_wrapped(|ui| {
        ui.label("Rank by");
        let before = g.by.clone();
        let shown = match &g.by {
            RankBy::Stat(stat) => info.stat_label(stat).to_owned(),
            other => other.label().to_owned(),
        };
        egui::ComboBox::from_id_salt("gems-rank")
            .selected_text(shown)
            .height(400.0)
            .show_ui(ui, |ui| {
                for by in [RankBy::Damage, RankBy::Both, RankBy::Defence] {
                    let label = by.label().to_owned();
                    ui.selectable_value(&mut g.by, by, label);
                }
                ui.separator();
                for s in &info.stat_list {
                    ui.selectable_value(&mut g.by, RankBy::Stat(s.stat.clone()), &s.label);
                }
            })
            .response
            .on_hover_text(
                "Damage: your skill's DPS. Below the line, any stat Path of Building counts \
                 that some support gem changes, such as Poison DPS or Bleed DPS, and your \
                 Skill rotation's DPS when the rotation uses this skill.",
            );
        if g.by != before {
            g.keep = Some(g.by.word().to_owned());
        }
        if g.by == RankBy::Stat(gems::ROTATION_DPS.to_owned()) {
            ui.label(RichText::new("(?)").color(MUTED))
                .on_hover_text(format!(
                    "Your Skill rotation's DPS with each gem in place, worked out again for the \
                 {} gems that add most to the skill itself (others show 0)",
                    gems::ROTATION_SHORTLIST
                ));
        }
        ui.label("put");
        let place_text = |place: Place| match place {
            Place::Best => "where each does best".to_owned(),
            Place::NewSocket => "in a new socket".to_owned(),
            Place::Replacing(i) => info.place_text(i),
        };
        egui::ComboBox::from_id_salt("gems-place")
            .selected_text(place_text(g.place))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut g.place, Place::Best, place_text(Place::Best));
                for s in info.supports.iter().filter(|s| s.enabled) {
                    let p = Place::Replacing(s.index);
                    ui.selectable_value(&mut g.place, p, place_text(p));
                }
                ui.selectable_value(&mut g.place, Place::NewSocket, place_text(Place::NewSocket));
            })
            .response
            .on_hover_text(
                "Where each gem is tried: in place of one of your supports, or in a socket \
                 of its own (if your skill gem has one free). A gem of the same family as \
                 one of your supports (Brutality I and II) only goes in its place.",
            );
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
        if g.rotating.is_some() {
            ui.spinner();
            ui.label(
                RichText::new("working out your Skill rotation with the best gems...").color(MUTED),
            );
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut g.filter.above_level, "Above your level")
            .on_hover_text("Gems that need a higher character level than the build's");
        ui.checkbox(&mut g.filter.used_elsewhere, "Lineage on other skills")
            .on_hover_text(
                "Lineage supports another of your skills has: a Lineage support goes in one \
                 skill only, so taking it means moving it (other supports can be in several)",
            );
        ui.checkbox(&mut g.filter.retired, "Retired gems")
            .on_hover_text(
                "Supports no longer obtainable in 1.0 that Path of Building still knows \
             (Bleed I to IV, Poison I to III...)",
            );
        ui.checkbox(&mut g.filter.losses, "Losses too")
            .on_hover_text("Gems that make it worse are listed too, last");
    });
    super::look::separator(ui);
    // The supports now, and what each adds.
    let weak = gems::weakest_first(info, &g.by);
    if !info.supports.is_empty() {
        ui.label(RichText::new("Your supports, and what each adds now").strong());
        for s in &info.supports {
            ui.horizontal_wrapped(|ui| {
                let colour = if s.lineage {
                    LINEAGE
                } else {
                    ui.visuals().text_color()
                };
                super::gem_icons::show(ui, &s.name, super::skills::ICON);
                ui.label(RichText::new(&s.name).color(colour));
                if !s.enabled {
                    ui.label(RichText::new("turned off in PoB").color(MUTED));
                    return;
                }
                match weak.iter().find(|(w, _)| w.index == s.index) {
                    Some((_, worth)) => {
                        ui.label(RichText::new(signed_pct(*worth)).color(if *worth >= 0.0 {
                            RISING
                        } else {
                            BAD
                        }));
                    }
                    None => {
                        ui.label(RichText::new("not worked out").color(MUTED));
                    }
                }
                if weak.len() > 1 && weak.first().is_some_and(|(w, _)| w.index == s.index) {
                    ui.label(RichText::new("the least").color(MUTED))
                        .on_hover_text("The first to swap out, by what you rank by");
                }
            });
        }
        super::look::separator(ui);
    }
    let list = gems::ranked(info, &g.by, g.place, g.filter);
    if list.is_empty() {
        ui.label(format!(
            "No support gem {} adds to {skill} by what you rank by{}.",
            match g.place {
                Place::Best => "tried".to_owned(),
                Place::NewSocket => "in a new socket".to_owned(),
                Place::Replacing(i) => info.place_text(i),
            },
            if g.filter.above_level && g.filter.used_elsewhere && g.filter.retired {
                ""
            } else {
                " (with these filters)"
            }
        ));
    }
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (i, (c, t)) in list.iter().take(SHOWN).enumerate() {
                let colour = if c.lineage {
                    LINEAGE
                } else {
                    ui.visuals().text_color()
                };
                let row = ui.horizontal_wrapped(|ui| {
                    let can = editable && !busy;
                    let r = super::craft::stable(ui, ("gems-put", &c.name), |ui| {
                        ui.add_enabled(can, egui::Button::new("Put in").small())
                    });
                    let r = r.on_hover_text(if t.target == info.new_socket.unwrap_or(0) {
                        format!("Add {} to the group, as a plan", c.name)
                    } else {
                        format!("{}: {}, as a plan", c.name, info.place_text(t.target))
                    });
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            can,
                            format!("Put in {}", c.name),
                        )
                    });
                    if r.clicked()
                        && let Some(group) = info.group
                    {
                        put = Some(Change::AddGem {
                            group,
                            name: c.name.clone(),
                            replace: (Some(t.target) != info.new_socket).then_some(t.target),
                        });
                    }
                    ui.label(RichText::new(format!("{}.", i + 1)).color(MUTED));
                    super::gem_icons::show(ui, &c.name, super::skills::ICON);
                    ui.label(RichText::new(&c.name).color(colour).strong());
                    if g.place == Place::Best {
                        ui.label(RichText::new(info.place_text(t.target)).color(MUTED));
                    }
                    for (text, good) in info.changes(&t.outcome, &g.by) {
                        ui.label(RichText::new(text).color(if good { RISING } else { BAD }));
                    }
                    if let Some(other) = &c.used_by {
                        ui.label(RichText::new(format!("on {other}")).small().color(MUTED));
                    }
                    if let Some(l) = c
                        .level_required
                        .filter(|l| info.level.is_some_and(|me| *l > me))
                    {
                        ui.label(RichText::new(format!("level {l}")).small().color(BAD));
                    }
                });
                row.response.on_hover_ui(|ui| {
                    ui.label(RichText::new(&c.name).color(colour).strong());
                    let mut about = Vec::new();
                    if c.lineage {
                        about.push("Lineage support".to_owned());
                    }
                    if let Some(tags) = c.tags.as_deref().filter(|t| !t.is_empty()) {
                        about.push(tags.to_owned());
                    }
                    if let Some(l) = c.level_required {
                        about.push(format!("needs level {l}"));
                    }
                    if !about.is_empty() {
                        ui.label(RichText::new(about.join(", ")).color(MUTED));
                    }
                    if let Some(d) = c.description.as_deref().filter(|d| !d.is_empty()) {
                        ui.label(d);
                    }
                    if let Some(other) = &c.used_by {
                        ui.label(
                            RichText::new(format!(
                                "{other} has it: a Lineage support goes in one skill only"
                            ))
                            .color(MUTED),
                        );
                    }
                    super::look::separator(ui);
                    ui.label(RichText::new(info.place_text(t.target)).color(MUTED));
                    if let Some(text) = info.dps_before_after(&t.outcome) {
                        ui.label(text);
                    }
                    let lines: Vec<_> = gems::useful_lines(&t.outcome).collect();
                    if !lines.is_empty() {
                        super::look::separator(ui);
                        for line in lines {
                            ui.label(RichText::new(&line.text).color(if line.good {
                                RISING
                            } else {
                                BAD
                            }));
                        }
                    }
                    if g.place == Place::Best && c.tries.len() > 1 {
                        super::look::separator(ui);
                        ui.label(RichText::new("Elsewhere:").color(MUTED));
                        for other in c.tries.iter().filter(|o| o.target != t.target) {
                            let change = info
                                .changes(&other.outcome, &g.by)
                                .into_iter()
                                .next()
                                .map_or_else(|| "no change".to_owned(), |c| c.0);
                            ui.label(format!("  {}: {change}", info.place_text(other.target)));
                        }
                    }
                });
            }
        });
    // The old list stays until PoB's new answer comes.
    if ask_again {
        g.refresh();
    }
    put
}
