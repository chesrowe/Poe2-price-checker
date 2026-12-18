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

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText, Ui};
use pricer_core::optimize::{OptimizeInfo, OptimizeRequest, UniquePrices};
use pricer_core::pob_items::ItemsInfo;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::craft::stable;

use super::panel::{BAD, MUTED, RISING};
use crate::pob_calc::{OptimizeEvent, TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Build optimizer";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const OPTIMIZER: u64 = 1 << 50;

pub const MIN_SIZE: [f32; 2] = [420.0, 360.0];

/// What the window keeps between runs (`<cache>/pob-calc/optimizer.json`):
/// each build's passives to always have, and the unique budget.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// Node ids, by the build file's path.
    pub always: BTreeMap<String, Vec<u32>>,
    /// The most a unique may cost (none: any), in `budget_currency`.
    pub budget: Option<f64>,
    /// The trade site's id of the currency the budget was set in. Kept
    /// because poe.ninja's prices come in the display currency, which can
    /// change between runs: a bare number set as 50 exalted was read as 50
    /// divines after a switch (build-math audit). None in files from before it,
    /// read as whatever the prices come in, as they always were.
    pub budget_currency: Option<String>,
}

impl Kept {
    fn read(path: &Path) -> Kept {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn write(&self, path: &Path) {
        let done = serde_json::to_string_pretty(self)
            .map_err(std::io::Error::other)
            .and_then(|t| {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                std::fs::write(path, t)
            });
        if let Err(e) = done {
            tracing::warn!(error = %e, "the optimizer's settings not kept");
        }
    }
}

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
    /// A text box has the keyboard (the window takes it from the game
    /// while one is typed in); whether the window has it now.
    pub typing: bool,
    pub keyboard: bool,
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
    /// poe.ninja's unique prices (none: not asked yet).
    prices: Option<Result<UniquePrices, String>>,
    prices_asked: bool,
    /// The unique budget is on, and what it is.
    budget_on: bool,
    budget: f64,
    /// Where [`Kept`] is, and what it holds.
    store: Option<PathBuf>,
    kept: Kept,
    /// The passive search's words.
    find: String,
    /// The search's tree, for the tree window to show.
    show_tree: Option<super::tree::Preview>,
    /// What the build wears (PoB's Items tab), for the inventory; asked
    /// with the goals.
    gear: Option<ItemsInfo>,
    asking_gear: Option<u64>,
    /// Passives' icons for the rows (the tree's layout, asked once).
    icons: Option<super::tree::Icons>,
    asking_icons: Option<u64>,
    gear_stale: bool,
    /// What it wore when the last search started.
    run_gear: Option<ItemsInfo>,
    /// A rare of the search's to price check (the game's text for it).
    price_check: Option<String>,
}

impl Optimizer {
    pub fn new() -> Optimizer {
        Optimizer {
            open: false,
            typing: false,
            keyboard: false,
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
            prices: None,
            prices_asked: false,
            budget_on: false,
            budget: 50.0,
            store: None,
            kept: Kept::default(),
            find: String::new(),
            show_tree: None,
            gear: None,
            asking_gear: None,
            icons: None,
            asking_icons: None,
            gear_stale: false,
            run_gear: None,
            price_check: None,
        }
    }

    /// A rare to price check in the panel (its search finds ones like it).
    pub fn take_price_check(&mut self) -> Option<String> {
        self.price_check.take()
    }

    /// The search's tree, to show in the passive tree window.
    pub fn take_show_tree(&mut self) -> Option<super::tree::Preview> {
        self.show_tree.take()
    }

    /// Where the window's settings are kept: read the first time.
    pub fn set_store(&mut self, path: PathBuf) {
        if self.store.is_some() {
            return;
        }
        self.kept = Kept::read(&path);
        if let Some(b) = self.kept.budget {
            self.budget_on = true;
            self.budget = b;
        }
        self.store = Some(path);
    }

    fn keep(&self) {
        if let Some(path) = &self.store {
            self.kept.write(path);
        }
    }

    fn build_key(&self) -> Option<String> {
        self.build_now.as_ref().map(|p| p.display().to_string())
    }

    /// The passives always had, for the build in use.
    pub fn always(&self) -> Vec<u32> {
        self.build_key()
            .and_then(|k| self.kept.always.get(&k).cloned())
            .unwrap_or_default()
    }

    fn set_always(&mut self, ids: Vec<u32>) {
        let Some(key) = self.build_key() else {
            return;
        };
        if ids.is_empty() {
            self.kept.always.remove(&key);
        } else {
            self.kept.always.insert(key, ids);
        }
        self.keep();
    }

    /// Whether poe.ninja's unique prices are to be asked for now.
    pub fn take_prices_ask(&mut self) -> bool {
        if self.open && self.ask.items && self.prices.is_none() && !self.prices_asked {
            self.prices_asked = true;
            return true;
        }
        false
    }

    pub fn priced(&mut self, prices: Result<UniquePrices, String>) {
        self.prices_asked = false;
        if let Ok(p) = &prices {
            self.budget_to(p);
        }
        self.prices = Some(prices);
    }

    /// The budget (`self.budget`, in `kept.budget_currency`) put in the
    /// currency of prices just come: the window shows and asks for it in
    /// theirs. A budget nothing converts is turned off, not kept as a
    /// number that now means something else.
    fn budget_to(&mut self, p: &UniquePrices) {
        let from = self.kept.budget_currency.clone();
        if from.as_deref() == Some(p.currency.as_str()) {
            return;
        }
        if self.kept.budget.is_some() || from.is_some() {
            match p.budget_from(self.budget, from.as_deref()) {
                Some(v) => self.budget = v,
                None => {
                    tracing::warn!(
                        from = ?from,
                        to = %p.currency,
                        "the optimizer's unique budget can't be converted: turned off"
                    );
                    self.budget_on = false;
                }
            }
        }
        self.kept.budget = self.budget_on.then_some(self.budget);
        self.kept.budget_currency = Some(p.currency.clone());
        self.keep();
    }

    fn priced_ok(&self) -> Option<&UniquePrices> {
        self.prices.as_ref().and_then(|p| p.as_ref().ok())
    }

    /// The search as asked: the window's settings, the prices and budget,
    /// the passives always had.
    fn request(&self) -> OptimizeRequest {
        let mut ask = self.ask.clone();
        ask.always = self.always();
        if ask.items
            && let Some(p) = self.priced_ok()
        {
            ask.prices = p.prices.clone();
            ask.budget = if self.budget_on { self.budget } else { 0.0 };
        }
        ask
    }

    pub fn configure(&mut self, config: &pricer_core::Config) {
        let skill = config.pob_skill.trim().to_owned();
        if self.skill.as_ref().is_some_and(|s| *s != skill) {
            self.build_changed();
        }
        self.skill = Some(skill);
    }

    pub fn refresh(&mut self) {
        if self.asking_gear.is_none() {
            self.next += 1;
            let id = crate::pob_calc::TRADER | OPTIMIZER | self.next;
            self.asking_gear = Some(id);
            self.asks.push((id, TraderAsk::Items));
        }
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
        self.gear_stale = self.asking_gear.is_some();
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
        if self.asking_icons == Some(id) {
            self.asking_icons = None;
            match answer {
                Ok(TraderAnswer::Tree(layout)) => {
                    self.icons = Some(super::tree::Icons::new(&layout));
                }
                // Not asked again: the rows go without icons.
                Ok(_) => self.icons = Some(super::tree::Icons::new(&Default::default())),
                Err(e) => {
                    tracing::warn!(error = %e, "the passives' icons");
                    self.icons = Some(super::tree::Icons::new(&Default::default()));
                }
            }
            return;
        }
        if self.asking_gear == Some(id) {
            self.asking_gear = None;
            if std::mem::take(&mut self.gear_stale) {
                if self.open {
                    self.refresh();
                }
            } else {
                match answer {
                    Ok(TraderAnswer::Items(info)) => self.gear = Some(info),
                    // The inventory shows the search's items alone.
                    Ok(_) | Err(_) => self.gear = None,
                }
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
            // Every allocated passive may be swapped out: the search keeps
            // a swap only when it gains.
            self.ask.respec = info.used_points.unwrap_or(self.ask.respec);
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
        self.run_gear = self.gear.clone();
        self.put_in = false;
        self.failed = None;
    }

    /// The inventory for a search's result: what the build wore when it
    /// started (else what it wears now), and the search's items.
    fn inventory(&self, best: &OptimizeInfo) -> Vec<pricer_core::inventory::Slot> {
        let gear = self.run_gear.as_ref().or(self.gear.as_ref());
        pricer_core::inventory::slots(gear, &best.moves)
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
            && self.asking_gear.is_none()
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
            "rares": self.ask.rares,
            "anoints": self.ask.anoints,
            "jewels": self.ask.jewels,
            "socketables": self.ask.socketables,
            "flasks": self.ask.flasks,
            "passives": self.ask.passives,
            "running": self.running(),
            "put_in": self.put_in,
            "failed": self.failed,
            "always": self.always(),
            "typing": self.typing,
            "passive_icons": self.icons.as_ref().map(super::tree::Icons::len),
            "budget": if self.budget_on { Some(self.budget) } else { None },
            "priced": self.priced_ok().map(|p| p.prices.len()),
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
                    .enumerate()
                    .map(|(at, m)| {
                        json!({
                            "kind": m.kind, "text": m.text, "gain": m.gain,
                            "price": m.price, "wanted": m.wanted,
                            "undone": best.undone(at),
                            "mods": m.rare.as_ref().map(|r| r.lines().collect::<Vec<_>>()),
                        })
                    })
                    .collect::<Vec<_>>()
            );
            v["gain_pct"] = json!(best.gain_pct());
            v["stopped"] = json!(best.stopped);
            v["summary"] = json!(best.summary());
            v["inventory"] = json!(
                self.inventory(best)
                    .iter()
                    .map(|s| {
                        json!({
                            "slot": s.place.slot,
                            "worn": s.worn.as_ref().map(|i| &i.name),
                            "new": s.new.as_ref().map(|i| &i.name),
                            "art": s.shown().and_then(|i| i.art.as_ref()),
                            "sockets": s.shown().map(|i| {
                                i.sockets.iter().map(|k| &k.name).collect::<Vec<_>>()
                            }),
                        })
                    })
                    .collect::<Vec<_>>()
            );
        }
        v
    }
}

pub fn window(ctx: &egui::Context, o: &mut Optimizer) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard (but while a box is typed in).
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
                o.typing = ui.ctx().text_edit_focused();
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
        ui.horizontal_wrapped(|ui| {
            ui.label("Change:");
            ui.checkbox(&mut o.ask.gems, "Support gems");
            ui.checkbox(&mut o.ask.items, "Uniques");
            ui.checkbox(&mut o.ask.rares, "Rares").on_hover_text(
                "Rare items made for each slot: the base's own mods (ones that can roll \
                 together, three prefixes and three suffixes), at the best tiers your level \
                 can wear, rolled mid-range",
            );
            ui.checkbox(&mut o.ask.anoints, "Anoints")
                .on_hover_text("The notables the game's anoint recipes give, on your amulet");
            ui.checkbox(&mut o.ask.jewels, "Jewels").on_hover_text(
                "PoB's unique jewels (radius ones too) in your tree's allocated jewel sockets",
            );
            ui.checkbox(&mut o.ask.socketables, "Socketables")
                .on_hover_text("Runes, soul cores and idols in the sockets your gear has");
            ui.checkbox(&mut o.ask.flasks, "Flasks and charms").on_hover_text(
                "PoB's unique flasks and charms, each counted as kept up (its slot ticked active, as in PoB)",
            );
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
                ui.label("Passives it may swap out");
                ui.add(egui::DragValue::new(&mut o.ask.respec).range(0..=200))
                    .on_hover_text(
                        "Your allocated passives it may refund to take better ones instead \
                         (the weakest first; a swap is kept only if it gains)",
                    );
                if let Some(used) = facts.used_points {
                    ui.label(
                        RichText::new(format!("(of {used} allocated)"))
                            .small()
                            .color(MUTED),
                    );
                }
                if o.ask.points > 0 {
                    ui.label(
                        RichText::new("(set Points to spend to 0 for swaps alone)")
                            .small()
                            .color(MUTED),
                    );
                }
            });
        }
        if o.ask.items {
            unique_prices(ui, o);
        }
        always(ui, o, facts);
        if let Some(what) = o.ask.keep_guards() {
            ui.horizontal(|ui| {
                ui.label(format!("Keep at least this much {what}"));
                ui.add(egui::Slider::new(&mut o.keep_pct, 0..=100).suffix("%"));
            });
        }
        ui.checkbox(&mut o.ask.keep_resists, "Resistances may not drop");
        ui.checkbox(&mut o.ask.keep_speed, "Movement speed may not drop");
        ui.checkbox(&mut o.ask.keep_mana, "Mana may not run out sooner")
            .on_hover_text(
                "Attacking nonstop with the skill (its cost against mana regeneration, \
                 leech and gains on hit): if your mana keeps up it must still, and if \
                 not it may not run dry sooner",
            );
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

/// poe.ninja's prices for the uniques, and the budget.
fn unique_prices(ui: &mut Ui, o: &mut Optimizer) {
    ui.horizontal(|ui| {
        let was = (o.budget_on, o.budget);
        ui.checkbox(&mut o.budget_on, "Uniques up to")
            .on_hover_text(
                "Only uniques poe.ninja prices at this or less each (one it has no \
                 price for isn't tried)",
            );
        let currency = o
            .priced_ok()
            .map(|p| p.currency.clone())
            .unwrap_or_else(|| "exalted".into());
        ui.add_enabled(
            o.budget_on,
            egui::DragValue::new(&mut o.budget)
                .range(0.0..=1_000_000.0)
                .speed(1.0)
                .suffix(format!(" {currency}")),
        );
        if was != (o.budget_on, o.budget) {
            o.kept.budget = o.budget_on.then_some(o.budget);
            // Set in the currency the box shows (the prices', once come).
            o.kept.budget_currency = Some(currency.clone());
            o.keep();
        }
        match &o.prices {
            None => {
                ui.spinner();
                ui.label(
                    RichText::new("prices from poe.ninja...")
                        .small()
                        .color(MUTED),
                );
            }
            Some(Ok(p)) => {
                ui.label(
                    RichText::new(format!("{} uniques priced by poe.ninja", p.prices.len()))
                        .small()
                        .color(MUTED),
                );
            }
            Some(Err(e)) => {
                ui.label(RichText::new("no prices").small().color(BAD))
                    .on_hover_text(e.as_str());
                if stable(ui, "optimizer-prices-again", |ui| {
                    ui.small_button("Try again")
                })
                .clicked()
                {
                    o.prices = None;
                }
            }
        }
    });
}

/// The passives to always have: kept from refunds, taken first.
fn always(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo) {
    let mut ids = o.always();
    let name = |id: u32| {
        facts
            .passives
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| format!("passive {id}"))
    };
    ui.label("Passives to always have (kept, or taken first, whatever they add):")
        .on_hover_text(
            "Never refunded, and taken with the way to them before anything else when \
             not allocated yet",
        );
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        if ids.is_empty() {
            ui.label(RichText::new("none").small().color(MUTED));
        }
        let mut drop = None;
        for id in &ids {
            let r = stable(ui, ("optimizer-always", *id), |ui| {
                ui.small_button(format!("{} ×", name(*id)))
            });
            if r.on_hover_text("Take it off the list").clicked() {
                drop = Some(*id);
            }
        }
        if let Some(id) = drop {
            ids.retain(|x| *x != id);
            changed = true;
        }
    });
    ui.horizontal(|ui| {
        ui.label("Find a passive");
        ui.add(
            egui::TextEdit::singleline(&mut o.find)
                .hint_text("type a name or stat words")
                .desired_width(200.0),
        );
    });
    if o.find.trim().len() >= 3 {
        let found: Vec<_> = facts
            .passives
            .iter()
            .filter(|p| !ids.contains(&p.id) && p.matches(&o.find))
            .take(10)
            .collect();
        if found.is_empty() {
            ui.label(
                RichText::new("No passive has those words.")
                    .small()
                    .color(MUTED),
            );
        }
        for p in found {
            let label = format!("+ {}{}", p.name, if p.alloc { " (allocated)" } else { "" });
            let r = stable(ui, ("optimizer-find", p.id), |ui| ui.small_button(label));
            if r.on_hover_text(p.stats.join("\n")).clicked() {
                ids.push(p.id);
                changed = true;
            }
        }
    }
    if changed {
        // The passive found is on the list now: the search starts over.
        o.find.clear();
        o.set_always(ids);
    }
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
        if !best.tree_alloc.is_empty()
            && ui
                .button("Show on tree")
                .on_hover_text(
                    "Open the passive tree with this search's passives (what to take in \
                     green, to refund in red), to copy in game; your build stays as it is",
                )
                .clicked()
        {
            o.show_tree = Some(super::tree::Preview {
                alloc: best.tree_alloc.iter().copied().collect(),
                what: format!(
                    "the optimizer's tree ({})",
                    best.goal_label(best.goal.as_deref().unwrap_or("damage"))
                ),
                fitted: false,
            });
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
    let inventory = o.inventory(&best);
    let items_moved = inventory.iter().any(|s| s.move_at.is_some());
    let mut want_icons = false;
    let undone = (0..best.moves.len()).filter(|at| best.undone(*at)).count();
    if undone > 0 {
        ui.label(
            RichText::new(format!(
                "{undone} passive {} taken back later in the search {} not listed.",
                if undone == 1 { "change" } else { "changes" },
                if undone == 1 { "is" } else { "are" },
            ))
            .small()
            .color(MUTED),
        )
        .on_hover_text(
            "A passive refunded and then taken again on the way to another (or taken and \
             later refunded): the list shows only what changes in the end",
        );
    }
    egui::ScrollArea::vertical()
        .id_salt("optimizer-moves")
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let priced = o.priced_ok().cloned();
            if items_moved {
                ui.vertical_centered(|ui| {
                    super::inventory::show(ui, &inventory, &best.moves, priced.as_ref());
                });
                ui.add_space(6.0);
            }
            if let Some(check) = rares(ui, &best.moves) {
                o.price_check = Some(check);
            }
            egui::Grid::new("optimizer-grid")
                .num_columns(4)
                .spacing([10.0, 2.0])
                .striped(true)
                .show(ui, |ui| {
                    for (at, m) in best.moves.iter().enumerate() {
                        // Items in the inventory above are not listed again,
                        // nor rares (they have their own list, below it).
                        if m.rare.is_some() || inventory.iter().any(|s| s.move_at == Some(at)) {
                            continue;
                        }
                        // A refund the build ends up having again (and the
                        // like) isn't part of what changes.
                        if best.undone(at) {
                            continue;
                        }
                        ui.label(RichText::new(m.kind_label()).color(MUTED));
                        match &m.change {
                            pricer_core::pob::Change::AddGem { name, .. } => {
                                ui.horizontal(|ui| {
                                    super::gem_icons::show(ui, name, super::skills::ICON);
                                    ui.label(&m.text);
                                });
                            }
                            pricer_core::pob::Change::Alloc { node, .. }
                            | pricer_core::pob::Change::Dealloc { node } => {
                                ui.horizontal(|ui| {
                                    match o.icons.as_mut() {
                                        Some(icons) => icons.show(ui, *node, super::skills::ICON),
                                        None => want_icons = true,
                                    }
                                    ui.label(&m.text);
                                });
                            }
                            _ => {
                                ui.label(&m.text);
                            }
                        }
                        let colour = if m.gain.starts_with('-') { BAD } else { RISING };
                        ui.label(RichText::new(&m.gain).color(colour));
                        match (&priced, m.kind.as_str(), m.price) {
                            (Some(p), "item", Some(v)) => ui.label(p.show(v)),
                            (Some(_), "item", None) => {
                                ui.label(RichText::new("no price").color(MUTED))
                            }
                            _ => ui.label(""),
                        };
                        ui.end_row();
                    }
                });
            if let Some(p) = &priced {
                let (cost, unpriced) = best.uniques_cost();
                if cost > 0.0 {
                    let more = if unpriced > 0 {
                        format!(", {unpriced} without a price")
                    } else {
                        String::new()
                    };
                    ui.label(
                        RichText::new(format!("The uniques cost about {}{more}.", p.show(cost)))
                            .color(MUTED),
                    );
                }
            }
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
    // A passive's row: the tree's layout is asked for, once, for its icon.
    if want_icons && o.asking_icons.is_none() {
        o.next += 1;
        let id = crate::pob_calc::TRADER | OPTIMIZER | o.next;
        o.asking_icons = Some(id);
        o.asks.push((id, TraderAsk::Tree));
    }
}

/// The search's rares, each with its mods and a price check (the game's
/// text of the one clicked).
fn rares(ui: &mut Ui, moves: &[pricer_core::optimize::Move]) -> Option<String> {
    let mut check = None;
    for m in moves {
        let Some(rare) = &m.rare else { continue };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(m.kind_label()).color(MUTED));
            ui.label(&m.text);
            let colour = if m.gain.starts_with('-') { BAD } else { RISING };
            ui.label(RichText::new(&m.gain).color(colour));
            if ui
                .small_button("Price check")
                .on_hover_text(
                    "Price a rare like this on the trade site, in the price panel (its \
                     search can be opened there)",
                )
                .clicked()
            {
                check = Some(rare.game_text());
            }
        });
        ui.indent(("optimizer-rare", &m.text), |ui| {
            for line in rare.lines() {
                ui.label(
                    RichText::new(line)
                        .small()
                        .color(super::inventory::MOD_TEXT),
                );
            }
        });
        ui.add_space(4.0);
    }
    check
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
    if facts.edits.unsaved && !o.running() {
        super::sheet::plan_buttons(
            ui,
            "Planned changes not saved; the search starts from the build with them.",
            &mut o.edits,
        );
    } else if facts.edits.unsaved {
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
            .add_enabled(
                o.ask.searches_anything()
                    && !(o.ask.items && o.budget_on && o.priced_ok().is_none()),
                egui::Button::new("Start"),
            )
            .on_hover_text(
                "Search for the changes that give the most; it goes on with this \
                 window closed",
            )
            .clicked()
        {
            o.start = Some(o.request());
        }
    });
    super::look::separator(ui);
    results(ui, o, height);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A budget kept as 50 exalted, and prices that come in divines (the
    /// display currency changed since): the window must ask for 50
    /// exalted's worth of divines, not 50 divines (build-math audit).
    #[test]
    fn a_kept_budget_is_read_in_its_own_currency() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("optimizer.json");
        Kept {
            budget: Some(50.0),
            budget_currency: Some("exalted".into()),
            ..Kept::default()
        }
        .write(&path);
        let mut o = Optimizer::new();
        o.set_store(path.clone());
        o.priced(Ok(UniquePrices {
            currency: "divine".into(),
            per_divine: Some(1.0),
            ..UniquePrices::default()
        }));
        // A price file has no rates: exalted -> divine can't be converted,
        // so the budget goes off rather than turning into 50 divines.
        assert!(!o.budget_on);
        assert_eq!(o.request().budget, 0.0);
        let kept = Kept::read(&path);
        assert_eq!(kept.budget, None);

        // With rates, 50 exalted at 400 a divine is 0.125 divine.
        Kept {
            budget: Some(50.0),
            budget_currency: Some("exalted".into()),
            ..Kept::default()
        }
        .write(&path);
        let rates: pricer_core::ninja::ExchangeOverview = serde_json::from_str(
            r#"{"core": {"primary": "divine", "secondary": "exalted", "items": [],
                         "rates": {"exalted": 400}},
                "lines": [], "items": []}"#,
        )
        .unwrap();
        let rates = pricer_core::price::Rates::from_overview(&rates).unwrap();
        let mut o = Optimizer::new();
        o.set_store(path.clone());
        o.ask.items = true;
        o.priced(Ok(UniquePrices::from_overviews(
            &[],
            Some(&rates),
            "divine",
        )));
        assert!(o.budget_on);
        assert!((o.request().budget - 0.125).abs() < 1e-9);
        let kept = Kept::read(&path);
        assert_eq!(kept.budget_currency.as_deref(), Some("divine"));
    }
}
