//! The Trader window: Path of Building's "Trade for these items", in the
//! app. A row for each gear slot of the PoB build; "Find best" has PoB's
//! own TradeQueryGenerator (in the `pob-calc` helper) make the slot's
//! weighted search, the app sends it to the trade site, and PoB scores each
//! listing against the build (`pricer_core::trader`). Each row then lists
//! what was found, best first, with PoB's change for the build; the picked
//! listings' prices add up at the bottom.
//!
//! The window asks; the app does: [`Trader::take_asks`] are the helper's
//! jobs, [`Trader::take_searches`] the trade site's, and their answers come
//! back through [`Trader::answered`] and [`Trader::found`].

use std::collections::HashMap;

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::price::{Money, Rates};
use pricer_core::trader::{
    self, Augments, Found, Score, SearchOptions, SortBy, StatWeight, TraderInfo, score_text, sorted,
};
use pricer_net::pricer::TraderFound;
use serde_json::{Value, json};

use super::panel::{BAD, MUTED, PRICE, RISING};
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Trade for items";

/// A rare's name, a unique's.
const RARE: Color32 = Color32::from_rgb(232, 220, 120);
const UNIQUE: Color32 = Color32::from_rgb(200, 120, 60);

/// The trade site's statuses, as the Trader offers them.
const STATUSES: [(&str, &str); 3] = [
    ("securable", "Instant buyout"),
    ("available", "Instant buyout and in person"),
    ("online", "Online sellers"),
];

/// The currencies a most-to-pay may be in.
const PRICE_TYPES: [(&str, &str); 3] = [
    ("", "exalted (or the same)"),
    ("exalted", "exalted only"),
    ("divine", "divine only"),
];

/// Something the window asks the app to do.
#[derive(Debug, Clone, PartialEq)]
pub enum TraderUse {
    /// Open the trade site's page.
    Open(String),
    /// Keep the weights (`trader_weights`) and listings (`trader_listings`).
    Keep { weights: String, listings: u32 },
}

#[derive(Debug, Clone, PartialEq)]
enum Step {
    Idle,
    /// PoB is weighing the slot's mods.
    Weighing,
    Searching,
    Scoring,
    Done,
    Failed(String),
}

/// A slot's row.
struct Row {
    slot: String,
    worn: Option<String>,
    step: Step,
    found: Vec<Found>,
    rates: Option<Rates>,
    url: Option<String>,
    total: u64,
    note: Option<String>,
    /// The listing picked, by its index in `found`.
    picked: Option<usize>,
    /// "Put in build": done (with the backup's path) or failed.
    equipped: Option<Result<String, String>>,
}

impl Row {
    fn new(slot: String, worn: Option<String>) -> Row {
        Row {
            slot,
            worn,
            step: Step::Idle,
            found: Vec::new(),
            rates: None,
            url: None,
            total: 0,
            note: None,
            picked: None,
            equipped: None,
        }
    }

    fn busy(&self) -> bool {
        matches!(self.step, Step::Weighing | Step::Searching | Step::Scoring)
    }
}

/// What a helper job or search was asked for.
#[derive(Debug, Clone)]
enum Pending {
    Info,
    Query(String),
    Search(String),
    Score(String),
    Equip(String),
}

pub struct Trader {
    pub open: bool,
    /// The build's facts once PoB answered; why not, if it couldn't.
    info: Option<Result<TraderInfo, String>>,
    asking_info: bool,
    rows: Vec<Row>,
    pub status: String,
    pub augments: Augments,
    pub corrupted: bool,
    pub mirrored: bool,
    max_price: String,
    max_price_type: usize,
    max_level: String,
    pub sort: SortBy,
    pub weights: Vec<StatWeight>,
    pub listings: u32,
    show_options: bool,
    /// The display currency, for the total.
    display: String,
    configured: bool,
    next: u64,
    pending: HashMap<u64, Pending>,
    asks: Vec<(u64, TraderAsk)>,
    searches: Vec<(u64, Value, usize)>,
    uses: Vec<TraderUse>,
    /// Why the build can't be used (no PoB build...), from the app.
    pub problem: Option<String>,
}

impl Trader {
    pub fn new() -> Trader {
        Trader {
            open: false,
            info: None,
            asking_info: false,
            rows: Vec::new(),
            status: "securable".into(),
            augments: Augments::CopyCurrent,
            corrupted: true,
            mirrored: false,
            max_price: String::new(),
            max_price_type: 0,
            max_level: String::new(),
            sort: SortBy::StatValue,
            weights: trader::default_weights(),
            listings: trader::DEFAULT_LISTINGS as u32,
            show_options: false,
            display: "exalted".into(),
            configured: false,
            next: 0,
            pending: HashMap::new(),
            asks: Vec::new(),
            searches: Vec::new(),
            uses: Vec::new(),
            problem: None,
        }
    }

    /// The config's choices, the first time (later the window's own stand).
    pub fn configure(&mut self, config: &pricer_core::Config) {
        self.display = config.display_currency.clone();
        if std::mem::replace(&mut self.configured, true) {
            return;
        }
        self.status = crate::trader::status_of(config.listing_status).to_owned();
        if self.status == "any" {
            self.status = "online".into();
        }
        self.weights = trader::parse_weights(&config.trader_weights);
        self.listings = config.trader_listings;
    }

    fn id(&mut self, pending: Pending) -> u64 {
        self.next += 1;
        let id = crate::pob_calc::TRADER | self.next;
        self.pending.insert(id, pending);
        id
    }

    /// The build's facts are wanted (the window was opened, or the build
    /// changed): asked once at a time.
    pub fn refresh(&mut self) {
        if self.asking_info {
            return;
        }
        self.asking_info = true;
        let id = self.id(Pending::Info);
        self.asks.push((id, TraderAsk::Info));
    }

    /// Whether the build's facts have been asked for since opening.
    pub fn wants_info(&self) -> bool {
        self.info.is_none() && !self.asking_info && self.problem.is_none()
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        std::mem::take(&mut self.asks)
    }

    pub fn take_searches(&mut self) -> Vec<(u64, Value, usize)> {
        std::mem::take(&mut self.searches)
    }

    pub fn take_uses(&mut self) -> Vec<TraderUse> {
        std::mem::take(&mut self.uses)
    }

    /// Whether nothing is being worked out (a harness's "ready").
    pub fn settled(&self) -> bool {
        self.pending.is_empty()
            && self.asks.is_empty()
            && self.searches.is_empty()
            && !(self.open && self.info.is_none() && self.problem.is_none())
    }

    pub fn options(&self) -> SearchOptions {
        let max_price = self
            .max_price
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|p| *p > 0.0);
        let kind = PRICE_TYPES[self.max_price_type].0;
        SearchOptions {
            status: self.status.clone(),
            weights: self.weights.clone(),
            corrupted: self.corrupted,
            mirrored: self.mirrored,
            augments: self.augments,
            max_price,
            max_price_type: max_price.and((!kind.is_empty()).then(|| kind.to_owned())),
            max_level: self.max_level.trim().parse().ok().filter(|l| *l > 0),
        }
    }

    fn row(&mut self, slot: &str) -> Option<&mut Row> {
        self.rows.iter_mut().find(|r| r.slot == slot)
    }

    /// "Find best" for a slot.
    pub fn find_best(&mut self, slot: &str) {
        let options = self.options();
        let Some(row) = self.row(slot) else { return };
        if row.busy() {
            return;
        }
        row.step = Step::Weighing;
        row.note = None;
        row.equipped = None;
        let id = self.id(Pending::Query(slot.to_owned()));
        self.asks.push((
            id,
            TraderAsk::Query {
                slot: slot.to_owned(),
                options,
            },
        ));
    }

    /// PoB's scores asked again for what each row found (the weights or
    /// augments changed).
    fn rescore(&mut self) {
        let slots: Vec<String> = self
            .rows
            .iter()
            .filter(|r| r.step == Step::Done && !r.found.is_empty())
            .map(|r| r.slot.clone())
            .collect();
        for slot in slots {
            self.score(&slot);
        }
    }

    fn score(&mut self, slot: &str) {
        let options = self.options();
        let Some(row) = self.row(slot) else { return };
        row.step = Step::Scoring;
        // The listings' own text: scoring puts your augments on afresh.
        let items: Vec<String> = row
            .found
            .iter()
            .map(|f| trader::pob_text(&f.result.item))
            .collect();
        let id = self.id(Pending::Score(slot.to_owned()));
        self.asks.push((
            id,
            TraderAsk::Score {
                slot: slot.to_owned(),
                items,
                options,
            },
        ));
    }

    fn equip(&mut self, slot: &str) {
        let Some(row) = self.row(slot) else { return };
        let Some(text) = row
            .picked
            .and_then(|i| row.found.get(i))
            .map(|f| f.text.clone())
        else {
            return;
        };
        row.equipped = None;
        let id = self.id(Pending::Equip(slot.to_owned()));
        self.asks.push((
            id,
            TraderAsk::Equip {
                slot: slot.to_owned(),
                item: text,
            },
        ));
    }

    /// The helper's answer to job `id`; false if it isn't the Trader's.
    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) -> bool {
        let Some(pending) = self.pending.remove(&id) else {
            return false;
        };
        match (pending, answer) {
            (Pending::Info, answer) => {
                self.asking_info = false;
                match answer {
                    Ok(TraderAnswer::Info(info)) => self.use_info(info),
                    Ok(other) => self.info = Some(Err(format!("unexpected answer {other:?}"))),
                    Err(e) => self.info = Some(Err(e)),
                }
            }
            (Pending::Query(slot), answer) => {
                let want = self.listings as usize;
                match answer {
                    Ok(TraderAnswer::Query(query)) => {
                        let id = self.id(Pending::Search(slot.clone()));
                        self.searches.push((id, query, want));
                        if let Some(row) = self.row(&slot) {
                            row.step = Step::Searching;
                        }
                    }
                    Ok(_) => self.fail(&slot, "unexpected answer".into()),
                    Err(e) => self.fail(&slot, e),
                }
            }
            (Pending::Score(slot), answer) => {
                let sort = self.sort;
                let Some(row) = self.row(&slot) else {
                    return true;
                };
                match answer {
                    Ok(TraderAnswer::Scores(scores)) => {
                        for (f, s) in row.found.iter_mut().zip(scores) {
                            f.scored(s);
                        }
                        row.step = Step::Done;
                        row.picked = sorted(&row.found, sort, row.rates.as_ref())
                            .first()
                            .copied();
                    }
                    Ok(_) => row.step = Step::Failed("unexpected answer".into()),
                    Err(e) => {
                        // What was found stays, unscored.
                        row.note = Some(format!("Path of Building couldn't score them: {e}"));
                        row.step = Step::Done;
                        row.picked = (!row.found.is_empty()).then_some(0);
                    }
                }
            }
            (Pending::Equip(slot), answer) => {
                let result = match answer {
                    Ok(TraderAnswer::Equipped { backup }) => Ok(backup.display().to_string()),
                    Ok(_) => Err("unexpected answer".into()),
                    Err(e) => Err(e),
                };
                let done = result.is_ok();
                if let Some(row) = self.row(&slot) {
                    row.equipped = Some(result);
                }
                // What's worn changed: the slots' items, and the scores
                // (they compare with the build).
                if done {
                    self.refresh();
                    self.rescore();
                }
            }
            (Pending::Search(_), _) => {}
        }
        true
    }

    /// The trade site's answer to search `id`.
    pub fn found(&mut self, id: u64, result: Result<TraderFound, String>) {
        let Some(Pending::Search(slot)) = self.pending.remove(&id) else {
            return;
        };
        let Some(row) = self.row(&slot) else { return };
        match result {
            Ok(found) => {
                row.total = found.total;
                row.url = Some(found.url);
                row.rates = found.rates;
                row.note = found.note;
                row.picked = None;
                row.found = found.results.into_iter().map(Found::new).collect();
                if row.found.is_empty() {
                    row.step = Step::Done;
                    row.note.get_or_insert_with(|| "Nothing found".into());
                } else {
                    self.score(&slot);
                }
            }
            Err(e) => self.fail(&slot, e),
        }
    }

    fn fail(&mut self, slot: &str, e: String) {
        if let Some(row) = self.row(slot) {
            row.step = Step::Failed(e);
        }
    }

    fn use_info(&mut self, info: TraderInfo) {
        let mut rows = Vec::new();
        for s in &info.slots {
            let mut row = self
                .rows
                .iter()
                .position(|r| r.slot == s.slot)
                .map(|i| self.rows.remove(i))
                .unwrap_or_else(|| Row::new(s.slot.clone(), None));
            row.worn = s.item.clone();
            rows.push(row);
        }
        self.rows = rows;
        self.info = Some(Ok(info));
    }

    /// The build changed (another file, or saved): asked again.
    pub fn build_changed(&mut self) {
        self.info = None;
        if self.open {
            self.refresh();
        }
    }

    fn resort(&mut self) {
        for row in &mut self.rows {
            if row.step == Step::Done {
                row.picked = sorted(&row.found, self.sort, row.rates.as_ref())
                    .first()
                    .copied();
            }
        }
    }

    /// The picked listings' prices, added up in the primary currency and
    /// shown in the display currency: (total, rows priced, rows picked).
    fn total(&self) -> (Option<Money>, usize, usize) {
        let mut sum = 0.0;
        let (mut priced, mut picked) = (0, 0);
        let mut rates = None;
        for row in &self.rows {
            let Some(f) = row.picked.and_then(|i| row.found.get(i)) else {
                continue;
            };
            picked += 1;
            if let Some(v) = f.value(row.rates.as_ref()) {
                sum += v;
                priced += 1;
                rates = rates.or(row.rates.as_ref());
            }
        }
        let shown = rates.and_then(|r| r.show(sum, &self.display));
        (shown.filter(|_| priced > 0), priced, picked)
    }

    /// The window's state, for a harness script's checks.
    pub fn state(&self) -> Value {
        let rows: Vec<Value> = self
            .rows
            .iter()
            .map(|r| {
                let order = sorted(&r.found, self.sort, r.rates.as_ref());
                let found: Vec<Value> = order
                    .iter()
                    .map(|&i| {
                        let f = &r.found[i];
                        let mut v = json!({
                            "title": f.title(),
                            "price": f.result.listing.price,
                        });
                        // Only what there is: a check `exists: false` holds.
                        if let Some(score) = f.score.as_ref().and_then(|s| s.score) {
                            v["score"] = json!(score);
                        }
                        if let Some(e) = f.score.as_ref().and_then(|s| s.error.clone()) {
                            v["error"] = json!(e);
                        }
                        v
                    })
                    .collect();
                json!({
                    "slot": r.slot,
                    "worn": r.worn,
                    "step": match &r.step {
                        Step::Idle => "idle".to_owned(),
                        Step::Weighing => "weighing".to_owned(),
                        Step::Searching => "searching".to_owned(),
                        Step::Scoring => "scoring".to_owned(),
                        Step::Done => "done".to_owned(),
                        Step::Failed(e) => format!("failed: {e}"),
                    },
                    "total": r.total,
                    "url": r.url,
                    "note": r.note,
                    "picked": r.picked.map(|i| r.found[i].title()),
                    "found": found,
                    "equipped": r.equipped.as_ref().map(|e| match e {
                        Ok(_) => "ok".to_owned(),
                        Err(e) => format!("failed: {e}"),
                    }),
                })
            })
            .collect();
        let info = match &self.info {
            None => json!(null),
            Some(Ok(i)) => json!({ "skill": i.build.main_name(), "stats": i.stats.len() }),
            Some(Err(e)) => json!({ "error": e }),
        };
        json!({
            "open": self.open,
            "info": info,
            "problem": self.problem,
            "rows": rows,
            "weights": trader::weights_text(&self.weights),
            "status": self.status,
            "sort": self.sort.label(),
            "total": self.total().0.map(|m| m.to_string()),
        })
    }
}

/// The window, while open. Closing it sets `t.open` false.
pub fn window(ctx: &egui::Context, t: &mut Trader) {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        .with_inner_size([720.0, 760.0])
        .with_min_inner_size([480.0, 320.0]);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("trader"),
        builder,
        |ui, _class| {
            if super::title_bar::show(ui, WINDOW_TITLE)
                || ui.ctx().input(|i| i.viewport().close_requested())
            {
                t.open = false;
                return;
            }
            egui::CentralPanel::default().show(ui, |ui| {
                super::look::across(ui, |ui| contents(ui, t, f32::INFINITY))
            });
            super::title_bar::resize_edges(ui);
        },
    );
}

/// The Trader: in its window, or in the panel for a harness run. The rows
/// are at most `height` tall.
pub fn contents(ui: &mut Ui, t: &mut Trader, height: f32) {
    if let Some(problem) = &t.problem {
        ui.colored_label(BAD, problem);
        return;
    }
    match &t.info {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is reading your build...");
            });
            return;
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            if ui.button("Try again").clicked() {
                t.info = None;
                t.refresh();
            }
            return;
        }
        Some(Ok(info)) => {
            let skill = info.build.main_name().unwrap_or("the build's main skill");
            let whose = if info.build.minion { "'s minion" } else { "" };
            ui.label(
                RichText::new(format!(
                    "The best upgrade for each slot, by Path of Building's numbers for {skill}{whose}."
                ))
                .color(MUTED),
            );
        }
    }
    options(ui, t);
    super::look::separator(ui);
    let mut clicked: Option<(String, RowClick)> = None;
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for i in 0..t.rows.len() {
                if let Some(c) = row(ui, t, i) {
                    clicked = Some((t.rows[i].slot.clone(), c));
                }
                ui.add_space(4.0);
            }
        });
    if let Some((slot, c)) = clicked {
        match c {
            RowClick::FindBest => t.find_best(&slot),
            RowClick::Open(url) => t.uses.push(TraderUse::Open(url)),
            RowClick::Equip => t.equip(&slot),
            RowClick::Clear => {
                if let Some(row) = t.row(&slot) {
                    let worn = row.worn.take();
                    *row = Row::new(slot.clone(), worn);
                }
            }
        }
    }
    super::look::separator(ui);
    let (total, priced, picked) = t.total();
    ui.horizontal(|ui| {
        ui.label("Total price:");
        match total {
            Some(m) => {
                ui.label(RichText::new(m.to_string()).color(PRICE).strong());
                if priced < picked {
                    ui.label(
                        RichText::new(format!("({} of {picked} could be converted)", priced))
                            .color(MUTED),
                    );
                }
            }
            None => {
                ui.label(RichText::new("pick listings to add them up").color(MUTED));
            }
        }
    });
}

enum RowClick {
    FindBest,
    Open(String),
    Equip,
    Clear,
}

/// The search's options: status, sort, listings, and the weights.
fn options(ui: &mut Ui, t: &mut Trader) {
    let before = (t.weights.clone(), t.augments, t.listings);
    ui.horizontal_wrapped(|ui| {
        let shown = STATUSES
            .iter()
            .find(|(s, _)| *s == t.status)
            .map_or("Instant buyout", |(_, l)| l);
        egui::ComboBox::from_id_salt("trader-status")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (s, label) in STATUSES {
                    ui.selectable_value(&mut t.status, s.to_owned(), label);
                }
            });
        ui.label("Sort by");
        let sort = t.sort;
        egui::ComboBox::from_id_salt("trader-sort")
            .selected_text(t.sort.label())
            .show_ui(ui, |ui| {
                for s in SortBy::ALL {
                    ui.selectable_value(&mut t.sort, s, s.label());
                }
            });
        if t.sort != sort {
            t.resort();
        }
        ui.label("Listings");
        ui.add(
            egui::DragValue::new(&mut t.listings)
                .range(10..=100)
                .speed(1),
        );
        ui.toggle_value(&mut t.show_options, "Search weights...");
    });
    if t.show_options {
        egui::Frame::group(ui.style()).show(ui, |ui| weights(ui, t));
    }
    let changed_weights = before.0 != t.weights;
    if changed_weights || before.1 != t.augments {
        t.rescore();
    }
    if changed_weights || before.2 != t.listings {
        t.uses.push(TraderUse::Keep {
            weights: trader::weights_text(&t.weights),
            listings: t.listings,
        });
    }
}

/// PoB's "Adjust search weights", and the search's other options.
fn weights(ui: &mut Ui, t: &mut Trader) {
    let stats = match &t.info {
        Some(Ok(info)) => info.stats.clone(),
        _ => Vec::new(),
    };
    let label = |stat: &str| {
        stats
            .iter()
            .find(|s| s.stat == stat)
            .map_or(stat.to_owned(), |s| s.label.clone())
    };
    ui.label(
        RichText::new(
            "What a search looks for, and how listings are scored: each stat's change, weighted.",
        )
        .color(MUTED),
    );
    let mut remove = None;
    egui::Grid::new("trader-weights")
        .num_columns(3)
        .show(ui, |ui| {
            for (i, w) in t.weights.iter_mut().enumerate() {
                ui.label(label(&w.stat));
                ui.add(egui::Slider::new(&mut w.weight, 0.01..=1.0).fixed_decimals(2));
                if t_remove_button(ui) {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
    if let Some(i) = remove
        && t.weights.len() > 1
    {
        t.weights.remove(i);
    }
    ui.horizontal(|ui| {
        let mut added: Option<String> = None;
        egui::ComboBox::from_id_salt("trader-add-stat")
            .selected_text("Add a stat")
            .show_ui(ui, |ui| {
                for s in &stats {
                    if !t.weights.iter().any(|w| w.stat == s.stat)
                        && ui.selectable_label(false, &s.label).clicked()
                    {
                        added = Some(s.stat.clone());
                    }
                }
            });
        if let Some(stat) = added {
            t.weights.push(StatWeight { stat, weight: 0.5 });
        }
        if ui.button("PoB's default").clicked() {
            t.weights = trader::default_weights();
        }
    });
    super::look::separator(ui);
    ui.horizontal_wrapped(|ui| {
        ui.label("Runes and anoints:");
        egui::ComboBox::from_id_salt("trader-augments")
            .selected_text(t.augments.label())
            .show_ui(ui, |ui| {
                for a in Augments::ALL {
                    ui.selectable_value(&mut t.augments, a, a.label());
                }
            })
            .response
            .on_hover_text(
                "Copy yours: each listing is scored with your item's runes and anoint on it \
                 (PoB's default). Keep theirs: as listed, and runes count in the search. \
                 Remove: without them.",
            );
        ui.checkbox(&mut t.corrupted, "Corruption mods")
            .on_hover_text("Corrupted implicits count in the search's weights");
        ui.checkbox(&mut t.mirrored, "Mirrored items");
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Most to pay");
        ui.add(egui::TextEdit::singleline(&mut t.max_price).desired_width(50.0));
        egui::ComboBox::from_id_salt("trader-price-type")
            .selected_text(PRICE_TYPES[t.max_price_type].1)
            .show_ui(ui, |ui| {
                for (i, (_, label)) in PRICE_TYPES.iter().enumerate() {
                    ui.selectable_value(&mut t.max_price_type, i, *label);
                }
            });
        ui.label("Highest level");
        ui.add(egui::TextEdit::singleline(&mut t.max_level).desired_width(36.0));
    });
}

fn t_remove_button(ui: &mut Ui) -> bool {
    ui.small_button("x").on_hover_text("Leave it out").clicked()
}

/// A slot's row: its name and worn item, Find best, and what was found.
fn row(ui: &mut Ui, t: &mut Trader, i: usize) -> Option<RowClick> {
    let sort = t.sort;
    let r = &mut t.rows[i];
    let mut click = None;
    ui.horizontal(|ui| {
        ui.add_sized(
            [92.0, 18.0],
            egui::Label::new(RichText::new(&r.slot).strong()).truncate(),
        );
        if r.busy() {
            ui.spinner();
            ui.label(
                RichText::new(match r.step {
                    Step::Weighing => "PoB is weighing the mods...",
                    Step::Searching => "Searching...",
                    _ => "PoB is scoring them...",
                })
                .color(MUTED),
            );
        } else {
            let label = if r.found.is_empty() {
                "Find best"
            } else {
                "Search again"
            };
            if ui
                .button(label)
                .on_hover_text(
                    "Path of Building weighs every mod this slot can have by what it adds \
                     to your build, searches the trade site for the best, and scores each \
                     listing found",
                )
                .clicked()
            {
                click = Some(RowClick::FindBest);
            }
            if let Some(url) = &r.url
                && ui
                    .button("Open")
                    .on_hover_text("The search on the trade site")
                    .clicked()
            {
                click = Some(RowClick::Open(url.clone()));
            }
            if r.picked.is_some()
                && ui
                    .button("Put in build")
                    .on_hover_text(
                        "Path of Building's Import Item: the picked listing added to your \
                         build and worn here, and the build saved (the old file is kept in \
                         the app's cache). If PoB has the build open, open it again there.",
                    )
                    .clicked()
            {
                click = Some(RowClick::Equip);
            }
            if !r.found.is_empty() && ui.small_button("x").on_hover_text("Clear").clicked() {
                click = Some(RowClick::Clear);
            }
        }
        if let Some(worn) = &r.worn {
            ui.add(egui::Label::new(RichText::new(worn).color(MUTED)).truncate());
        }
    });
    if let Step::Failed(e) = &r.step {
        ui.colored_label(BAD, e);
    }
    if let Some(note) = &r.note {
        ui.label(RichText::new(note).color(MUTED));
    }
    match &r.equipped {
        Some(Ok(_)) => {
            ui.label(RichText::new("Put in your build and saved.").color(RISING));
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Not put in: {e}"));
        }
        None => {}
    }
    if r.found.is_empty() || r.step != Step::Done && r.step != Step::Scoring {
        return click;
    }
    let order = sorted(&r.found, sort, r.rates.as_ref());
    let picked = r.picked.unwrap_or(order[0]);
    ui.horizontal(|ui| {
        let mut choice = picked;
        let shown = listing_text(&r.found[picked]);
        egui::ComboBox::from_id_salt(("trader-row", &r.slot))
            .selected_text(shown)
            .width(ui.available_width() - 70.0)
            .show_ui(ui, |ui| {
                for &j in &order {
                    let f = &r.found[j];
                    let resp = ui.selectable_value(&mut choice, j, listing_text(f));
                    resp.on_hover_ui(|ui| tooltip(ui, f));
                }
            })
            .response
            .on_hover_ui(|ui| tooltip(ui, &r.found[picked]));
        r.picked = Some(choice);
        if let Some(s) = r.found[choice].score.as_ref() {
            score_label(ui, s);
        }
    });
    ui.label(
        RichText::new(format!(
            "{} of {} found",
            r.found.len(),
            if r.total >= trader::SEARCH_CAP {
                "10,000+".to_owned()
            } else {
                r.total.to_string()
            }
        ))
        .small()
        .color(MUTED),
    );
    click
}

/// `Sol Knot, Prismatic Ring (40 divine)`.
fn listing_text(f: &Found) -> RichText {
    let price = f
        .result
        .listing
        .price
        .as_ref()
        .map(|p| {
            format!(
                " ({} {})",
                pricer_core::price::amount_text(p.amount),
                p.currency
            )
        })
        .unwrap_or_default();
    let score = f
        .score
        .as_ref()
        .and_then(|s| s.score)
        .map(|s| format!("  {}", score_text(s)))
        .unwrap_or_default();
    let color = match f.result.item.rarity.as_deref() {
        Some("Unique") => UNIQUE,
        Some("Rare") => RARE,
        _ => Color32::from_gray(210),
    };
    RichText::new(format!("{}{price}{score}", f.title())).color(color)
}

fn score_label(ui: &mut Ui, s: &Score) {
    if let Some(e) = &s.error {
        ui.colored_label(MUTED, e);
        return;
    }
    if let Some(score) = s.score {
        let color = if score > 0.05 {
            RISING
        } else if score < -0.05 {
            BAD
        } else {
            MUTED
        };
        ui.label(RichText::new(score_text(score)).color(color).strong());
    }
}

/// A listing's tooltip: price and seller, PoB's verdict, the item.
fn tooltip(ui: &mut Ui, f: &Found) {
    ui.set_max_width(420.0);
    ui.label(RichText::new(f.title()).strong());
    if let Some(p) = &f.result.listing.price {
        ui.label(
            RichText::new(format!(
                "{} {} from {}",
                pricer_core::price::amount_text(p.amount),
                p.currency,
                f.result.listing.account.name
            ))
            .color(PRICE),
        );
    }
    if let Some(s) = &f.score {
        if let Some(e) = &s.error {
            ui.colored_label(BAD, format!("Path of Building: {e}"));
        }
        for d in &s.details {
            let color = if d.change > 0.05 {
                RISING
            } else if d.change < -0.05 {
                BAD
            } else {
                MUTED
            };
            ui.label(
                RichText::new(format!(
                    "{} {} (weight {:.2})",
                    score_text(d.change),
                    d.label,
                    d.weight
                ))
                .color(color),
            );
        }
        if !s.lines.is_empty() {
            super::look::separator(ui);
            for l in s.lines.iter().take(14) {
                ui.label(RichText::new(&l.text).color(if l.good { RISING } else { BAD }));
            }
        }
    }
    super::look::separator(ui);
    for line in f.text.lines().skip(1) {
        if line.starts_with("Implicits:") || line.starts_with("LevelReq:") {
            continue;
        }
        ui.label(RichText::new(strip_marks(line)).color(Color32::from_rgb(136, 136, 255)));
    }
}

/// A PoB line without its `{enchant}{rune}` marks.
fn strip_marks(line: &str) -> String {
    let mut out = line;
    while out.starts_with('{') {
        match out.find('}') {
            Some(end) => out = &out[end + 1..],
            None => break,
        }
    }
    out.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pricer_core::trade::FetchResult;

    fn result(id: &str) -> FetchResult {
        serde_json::from_value(json!({
            "id": id,
            "listing": {"account": {"name": "A#1"}, "price": {"amount": 2, "currency": "divine"}},
            "item": {"rarity": "Rare", "name": "Doom Visor", "typeLine": "Hunter Hood"}
        }))
        .unwrap()
    }

    fn info(slots: &[&str]) -> TraderAnswer {
        TraderAnswer::Info(
            serde_json::from_value(json!({
                "slots": slots.iter().map(|s| json!({"slot": s, "item": "Old"})).collect::<Vec<_>>(),
                "stats": [{"stat": "FullDPS", "label": "Full DPS"}]
            }))
            .unwrap(),
        )
    }

    fn found(ids: &[&str]) -> TraderFound {
        TraderFound {
            league: "Standard".into(),
            search_id: "q".into(),
            url: "https://example.com/q".into(),
            total: ids.len() as u64,
            searches: 1,
            results: ids.iter().map(|i| result(i)).collect(),
            note: None,
            rates: None,
        }
    }

    #[test]
    fn find_best_goes_pob_then_the_site_then_pob_again() {
        let mut t = Trader::new();
        t.open = true;
        t.refresh();
        let [(info_id, TraderAsk::Info)] = t.take_asks()[..] else {
            panic!("the build's facts first");
        };
        assert!(t.answered(info_id, Ok(info(&["Helmet", "Ring 1"]))));
        assert!(!t.settled() || t.rows.len() == 2);
        t.find_best("Helmet");
        let asks = t.take_asks();
        let (qid, TraderAsk::Query { slot, .. }) = &asks[0] else {
            panic!("PoB's search");
        };
        assert_eq!(slot, "Helmet");
        // Asked twice while busy: once.
        t.find_best("Helmet");
        assert!(t.take_asks().is_empty());
        t.answered(*qid, Ok(TraderAnswer::Query(json!({"stats": []}))));
        let searches = t.take_searches();
        assert_eq!(searches.len(), 1);
        assert_eq!(searches[0].2, trader::DEFAULT_LISTINGS);
        t.found(searches[0].0, Ok(found(&["a", "b"])));
        let asks = t.take_asks();
        let (sid, TraderAsk::Score { items, .. }) = &asks[0] else {
            panic!("PoB's scores");
        };
        assert_eq!(items.len(), 2);
        let scores = vec![
            Score {
                weight: Some(1.1),
                score: Some(10.0),
                ..Score::default()
            },
            Score {
                weight: Some(1.5),
                score: Some(50.0),
                ..Score::default()
            },
        ];
        t.answered(*sid, Ok(TraderAnswer::Scores(scores)));
        assert!(t.settled());
        let state = t.state();
        assert_eq!(state["rows"][0]["step"], "done");
        // The most gain first, and picked.
        assert_eq!(state["rows"][0]["found"][0]["score"], 50.0);
        assert_eq!(t.rows[0].picked, Some(1));
    }

    #[test]
    fn a_failed_search_says_why_and_the_row_can_search_again() {
        let mut t = Trader::new();
        t.refresh();
        let id = t.take_asks()[0].0;
        t.answered(id, Ok(info(&["Belt"])));
        t.find_best("Belt");
        let qid = t.take_asks()[0].0;
        t.answered(qid, Err("no weights".into()));
        assert_eq!(t.state()["rows"][0]["step"], "failed: no weights");
        t.find_best("Belt");
        assert_eq!(t.take_asks().len(), 1);
    }

    #[test]
    fn marks_come_off_a_pob_line() {
        assert_eq!(
            strip_marks("{enchant}{rune}10% increased Armour"),
            "10% increased Armour"
        );
        assert_eq!(strip_marks("+80 to maximum Life"), "+80 to maximum Life");
    }
}
