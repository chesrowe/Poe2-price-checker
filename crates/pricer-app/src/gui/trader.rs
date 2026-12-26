//! The Trader window: Path of Building's "Trade for these items", in the
//! app. A row for each gear slot of the PoB build; "Find best" has PoB's
//! own TradeQueryGenerator (in the `pob-calc` helper) make the slot's
//! weighted search, the app sends it to the trade site, and PoB scores each
//! listing against the build (`pricer_core::trader`). Each row then lists
//! what was found, best first, with PoB's change for the build; the picked
//! listings' prices add up at the bottom.
//!
//! With "Uniques too" on (Ches, 2026-12-24), a "Find best" goes on to the
//! uniques: PoB's weighted searches leave them out, so the helper tries
//! PoB's own copies in the slot, the few that gain most are looked up by
//! name, and their listings are scored and ranked with the rest.
//!
//! The window asks; the app does: [`Trader::take_asks`] are the helper's
//! jobs, [`Trader::take_searches`] the trade site's, and their answers come
//! back through [`Trader::answered`] and [`Trader::found`].

use std::collections::HashMap;

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::optimize::UniquePrices;
use pricer_core::price::{Money, Rates};
use pricer_core::trade::FetchResult;
use pricer_core::trader::{
    self, Augments, Found, HandSlot, JewelKind, JewelSlot, Required, Score, SearchOptions, SortBy,
    StatWeight, TraderInfo, UniquePick, score_text, sorted,
};
use pricer_net::pricer::TraderFound;
use serde_json::{Value, json};

use super::panel::{BAD, MUTED, PRICE, RISING};
use super::upgrade_watch::Upgrades;
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Trade for items";

/// A rare's name, a unique's.
pub const RARE: Color32 = Color32::from_rgb(232, 220, 120);
pub const UNIQUE: Color32 = Color32::from_rgb(200, 120, 60);

/// The trade site's statuses, as the Trader offers them.
const STATUSES: [(&str, &str); 3] = [
    ("securable", "Instant buyout"),
    ("available", "Instant buyout and in person"),
    ("online", "Online sellers"),
];

/// What a most-to-pay is in: the trade site's currency `option` (empty:
/// its "exalted orb equivalent", listings in any currency), the currency
/// the number is typed in when it is a worth (converted to exalted before
/// the search: [`trader::price_worth_in_exalted`]), and the label.
struct PriceType {
    option: &'static str,
    worth_in: &'static str,
    label: &'static str,
}

/// The currencies a most-to-pay may be in. The first three are a worth:
/// listings in any currency up to that much, the number typed in
/// exalted, chaos or divines (Ches, 2026-12-22, asked for all three: the
/// window used to take exalted only). The last three are the site's own
/// filters (as PoB offers them): only listings priced in that currency.
const PRICE_TYPES: [PriceType; 6] = [
    PriceType {
        option: "",
        worth_in: "exalted",
        label: "exalted",
    },
    PriceType {
        option: "",
        worth_in: "chaos",
        label: "chaos",
    },
    PriceType {
        option: "",
        worth_in: "divine",
        label: "divine",
    },
    PriceType {
        option: "exalted",
        worth_in: "",
        label: "exalted listings only",
    },
    PriceType {
        option: "chaos",
        worth_in: "",
        label: "chaos listings only",
    },
    PriceType {
        option: "divine",
        worth_in: "",
        label: "divine listings only",
    },
];

/// A search for the trade site, as the window hands it to the app.
#[derive(Debug, Clone, PartialEq)]
pub struct Search {
    pub id: u64,
    /// PoB's weighted query, or a unique's by name.
    pub query: Value,
    /// A unique's: sent without the sign-in, cheapest first.
    pub unique: bool,
    /// How many listings to fetch.
    pub want: usize,
    /// The currency the query's most-to-pay was typed in, when the app
    /// must convert it to exalted first (see [`Trader::price_in`]).
    pub price_in: Option<String>,
}

/// Something the window asks the app to do.
#[derive(Debug, Clone, PartialEq)]
pub enum TraderUse {
    /// Open the trade site's page.
    Open(String),
    /// Open the page for one listing found for `slot` (a search for it
    /// alone is sent first: the site has no page for one listing).
    OpenListing {
        slot: String,
        listing: Box<FetchResult>,
    },
    /// Keep the weights (`trader_weights`), listings (`trader_listings`),
    /// "Uniques too" (`trader_uniques`) and required mods
    /// (`trader_required`).
    Keep {
        weights: String,
        listings: u32,
        uniques: bool,
        required: String,
    },
    /// The trade site's stat list is wanted (for "Must have...").
    Stats,
    /// poe.ninja's unique prices are wanted, to pass over the uniques
    /// above the most to pay (see [`Trader::priced`]).
    UniquePrices,
}

/// The most mods "Add a mod" lists at once (the site has thousands).
const MOD_MATCHES: usize = 60;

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

/// What an off-hand's drop-down calls looking for all the held kinds.
const EVERY_KIND: &str = "Every kind";

/// One part of a "Find best".
#[derive(Debug, Clone, PartialEq)]
enum Part {
    /// PoB's weighted search, for rares and magic items; for an off-hand,
    /// of a kind.
    Weighted(Option<String>),
    /// PoB tries its uniques in the slot; the best few become parts.
    TryUniques,
    /// A unique's listings, by name.
    Unique(UniquePick),
}

impl Part {
    /// What the row calls it, while it's looked for and when it isn't.
    fn name(&self) -> &str {
        match self {
            Part::Weighted(None) => "Rares",
            Part::Weighted(Some(kind)) => kind,
            Part::TryUniques => "Uniques",
            Part::Unique(u) => &u.name,
        }
    }
}

/// A "Find best" under way: its parts are done in turn, and what they all
/// found is scored and ranked together. An off-hand's "Every kind" has a
/// weighted search for each kind, as the trade site takes one category a
/// search; the uniques have a search a name, for the same reason. One
/// after the other, not at once, so the site's limits see them spaced.
struct Run {
    /// The options it was started with: every part goes by them, also when
    /// one is changed meanwhile.
    options: SearchOptions,
    parts: Vec<Part>,
    /// The part being done, by its place in `parts`.
    at: usize,
    /// What didn't work out, said under the results.
    notes: Vec<String>,
    /// Whether one of those is a failure (not just nothing found).
    failed: bool,
}

impl Run {
    /// How many weighted searches it has.
    fn weighted(&self) -> usize {
        self.parts
            .iter()
            .filter(|p| matches!(p, Part::Weighted(_)))
            .count()
    }

    /// The kinds of off-hand it looks for (none for another slot).
    fn kinds(&self) -> Vec<String> {
        self.parts
            .iter()
            .filter_map(|p| match p {
                Part::Weighted(kind) => kind.clone(),
                _ => None,
            })
            .collect()
    }

    /// The part being done didn't work out, and with `ends`, the ones
    /// after it won't be tried. The only thing asked for, it needs no name.
    fn refused(&mut self, e: &str, ends: bool) {
        self.failed = true;
        let left = if ends {
            &self.parts[self.at..]
        } else {
            &self.parts[self.at..=self.at]
        };
        let alone = self.parts[0] == Part::Weighted(None) && ends && self.at == 0;
        self.notes.push(if alone || self.parts.len() == 1 {
            e.to_owned()
        } else {
            let names: Vec<&str> = left.iter().map(Part::name).collect();
            format!("{} not searched: {e}", names.join(", "))
        });
        if ends {
            self.at = self.parts.len();
        }
    }
}

/// A slot's row.
struct Row {
    slot: String,
    /// What the row is called ("Jewel 1"; a gear slot's own name).
    label: String,
    worn: Option<String>,
    /// For a jewel socket: what it takes, and the kind to look for.
    jewel: Option<JewelSlot>,
    kind: JewelKind,
    /// For an off-hand: what it can hold, and the kind to look for (one of
    /// its kinds, or [`EVERY_KIND`]).
    hand: Option<HandSlot>,
    hand_kind: String,
    /// The "Find best" under way.
    run: Option<Run>,
    step: Step,
    found: Vec<Found>,
    /// The page of each `found` listing's own search.
    pages: Vec<String>,
    rates: Option<Rates>,
    url: Option<String>,
    total: u64,
    note: Option<String>,
    /// The listing picked, by its index in `found`.
    picked: Option<usize>,
    /// The scoring on its way is only for what's worn having changed: the
    /// pick stays.
    keep_pick: bool,
    /// "Put in build": done (with the backup's path) or failed.
    equipped: Option<Result<String, String>>,
    /// The picked listing's page is being looked for.
    opening: bool,
    /// Why the picked listing's page couldn't be opened.
    open_failed: Option<String>,
}

impl Row {
    fn new(slot: String, worn: Option<String>) -> Row {
        Row {
            label: slot.clone(),
            slot,
            worn,
            jewel: None,
            kind: JewelKind::default(),
            hand: None,
            hand_kind: String::new(),
            run: None,
            step: Step::Idle,
            found: Vec::new(),
            pages: Vec::new(),
            rates: None,
            url: None,
            total: 0,
            note: None,
            picked: None,
            keep_pick: false,
            equipped: None,
            opening: false,
            open_failed: None,
        }
    }

    fn picked_id(&self) -> Option<&str> {
        let f = self.found.get(self.picked?)?;
        Some(f.result.id.as_str())
    }

    /// The best listing picked that no other row has (`taken`). Every
    /// jewel socket's search finds much the same jewels (as two rings'
    /// searches do the same rings), and one listing can be bought once:
    /// picked in each, the total and "Put in build" would count one jewel
    /// several times. With nothing else found, the best one after all.
    fn pick_best(&mut self, sort: SortBy, taken: &std::collections::HashSet<String>) {
        let order = sorted(&self.found, sort, self.rates.as_ref());
        self.picked = order
            .iter()
            .find(|&&i| !taken.contains(&self.found[i].result.id))
            .or(order.first())
            .copied();
    }

    /// What was found, gone; the slot itself (and the kind of jewel
    /// picked for it) stays.
    fn clear(&mut self) {
        let old = std::mem::replace(self, Row::new(self.slot.clone(), None));
        self.label = old.label;
        self.worn = old.worn;
        self.jewel = old.jewel;
        self.kind = old.kind;
        self.hand = old.hand;
        self.hand_kind = old.hand_kind;
    }

    /// The trade site's page for "Open search": of the search the picked
    /// listing came from.
    fn page(&self) -> Option<&String> {
        self.picked
            .and_then(|i| self.pages.get(i))
            .or(self.url.as_ref())
    }

    /// Whether uniques may be looked for here. A jewel socket's only
    /// beside its regular jewels, and only where it takes any (the driver
    /// answers none for the others): the picker's other kinds are one
    /// unique each, or Time-Lost jewels, picked to see just those.
    fn takes_uniques(&self) -> bool {
        match &self.jewel {
            None => true,
            Some(j) => self.kind == JewelKind::Regular && j.kinds.len() > 2,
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
    Uniques(String),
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
    /// The character's level when "Highest level" was last set to it.
    synced_level: Option<String>,
    pub sort: SortBy,
    pub weights: Vec<StatWeight>,
    pub listings: u32,
    /// "Uniques too": a "Find best" looks for the uniques that help most
    /// beside the rares.
    pub uniques: bool,
    /// Slots whose uniques wait for poe.ninja's prices.
    want_prices: Vec<String>,
    /// The weapon set searched and scored in (none: the one the build has
    /// in use). Not kept in the config: it belongs to the build, and the
    /// window starts on the set the build has in use, as PoB's Trader does.
    pub weapon_set: Option<u8>,
    /// Which of the build's kept rotations "Skill rotation DPS" plays out
    /// (none: the Skill rotation window's picked one). Not kept in the
    /// config, as the weapon set.
    pub rotation: Option<String>,
    show_options: bool,
    /// What "Add a stat"'s search box holds.
    stat_search: String,
    /// Mods every search must have ("Must have...").
    pub required: Vec<Required>,
    show_required: bool,
    /// What "Add a mod"'s search box holds.
    mod_search: String,
    /// The trade site's stats (id, text), once asked for; why not.
    stats_list: Option<Result<Vec<(String, String)>, String>>,
    asking_stats: bool,
    /// The display currency, for the total.
    display: String,
    configured: bool,
    next: u64,
    pending: HashMap<u64, Pending>,
    asks: Vec<(u64, TraderAsk)>,
    searches: Vec<Search>,
    /// The currency each slot's asked-for most-to-pay was typed in, when
    /// it's a worth in chaos or divines, kept from "Find best" until the
    /// query comes back from PoB: the search must convert that number,
    /// not whatever the box says by then.
    price_in: HashMap<String, String>,
    uses: Vec<TraderUse>,
    /// Why the build can't be used (no PoB build...), from the app.
    pub problem: Option<String>,
    /// The weights or augments changed while a slider or drag was still
    /// held: the rows' scores are asked again once it's let go. (Audit:
    /// asking on every frame of a drag queued a PoB job per frame per
    /// row, each answer overwriting the next, and saved the config on
    /// every frame too; waiting for the release asks once.)
    rescore_due: bool,
    /// The weights, listings or "Must have" changed: kept in the config
    /// once the pointer is let go (as above).
    keep_due: bool,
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
            synced_level: None,
            sort: SortBy::StatValue,
            weights: trader::default_weights(),
            listings: trader::DEFAULT_LISTINGS as u32,
            uniques: true,
            want_prices: Vec::new(),
            weapon_set: None,
            rotation: None,
            show_options: false,
            stat_search: String::new(),
            required: Vec::new(),
            show_required: false,
            mod_search: String::new(),
            stats_list: None,
            asking_stats: false,
            display: "exalted".into(),
            configured: false,
            next: 0,
            pending: HashMap::new(),
            asks: Vec::new(),
            searches: Vec::new(),
            price_in: HashMap::new(),
            uses: Vec::new(),
            problem: None,
            rescore_due: false,
            keep_due: false,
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
        self.uniques = config.trader_uniques;
        self.required = trader::parse_required(&config.trader_required);
    }

    /// The trade site's stat list came (or didn't).
    pub fn stats_answered(&mut self, result: Result<Vec<(String, String)>, String>) {
        self.asking_stats = false;
        self.stats_list = Some(result);
    }

    /// Asks for the trade site's stat list, once (again after a failure,
    /// when asked).
    fn want_stats(&mut self) {
        if self.stats_list.is_none() && !self.asking_stats {
            self.asking_stats = true;
            self.uses.push(TraderUse::Stats);
        }
    }

    /// "Clear all": every slot's results gone (a slot still being worked
    /// out is left to finish).
    pub fn clear_all(&mut self) {
        for row in &mut self.rows {
            if matches!(row.step, Step::Idle | Step::Done | Step::Failed(_)) {
                row.clear();
            }
        }
    }

    /// The options shown changed this frame (`rescore`: the weights or
    /// augments, which change PoB's scores; `keep`: what the config keeps),
    /// and whether a pointer is still held down. What a change needs is
    /// done once nothing is held, so a slider dragged across a hundred
    /// frames asks PoB, and writes the config, once.
    fn options_changed(&mut self, rescore: bool, keep: bool, held: bool) {
        self.rescore_due |= rescore;
        self.keep_due |= keep;
        if held {
            return;
        }
        if std::mem::take(&mut self.rescore_due) {
            self.rescore(false);
        }
        if std::mem::take(&mut self.keep_due) {
            self.keep();
        }
    }

    fn keep(&mut self) {
        self.uses.push(TraderUse::Keep {
            weights: trader::weights_text(&self.weights),
            listings: self.listings,
            uniques: self.uniques,
            required: trader::required_text(&self.required),
        });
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
        self.asks.push((
            id,
            TraderAsk::Info {
                weapon_set: self.weapon_set,
            },
        ));
    }

    /// Whether the build's facts have been asked for since opening.
    pub fn wants_info(&self) -> bool {
        self.info.is_none() && !self.asking_info && self.problem.is_none()
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        std::mem::take(&mut self.asks)
    }

    pub fn take_searches(&mut self) -> Vec<Search> {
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
            && self.want_prices.is_empty()
            && !self.asking_stats
            && !(self.open && self.info.is_none() && self.problem.is_none())
    }

    /// What the search weights weigh, in words, the rotation by its name:
    /// `Skill rotation DPS (Bossing with knives), Effective Hit Pool`.
    /// Empty until PoB told the stats' names.
    fn weighs(&self) -> String {
        let Some(Ok(info)) = &self.info else {
            return String::new();
        };
        let mut out = Vec::new();
        for w in &self.weights {
            let Some(stat) = info.stats.iter().find(|s| s.stat == w.stat) else {
                continue;
            };
            // The one the picker shows: the pick, else the first.
            let rotation = (w.stat == trader::ROTATION_STAT)
                .then(|| {
                    let named =
                        |c: &&trader::RotationChoice| Some(&c.name) == self.rotation.as_ref();
                    let all = &info.rotations;
                    all.iter().find(named).or(all.first())
                })
                .flatten();
            out.push(match rotation {
                Some(r) => format!("{} ({})", stat.label, r.name),
                None => stat.label.clone(),
            });
        }
        out.join(", ")
    }

    pub fn options(&self) -> SearchOptions {
        let max_price = self
            .max_price
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|p| *p > 0.0);
        let kind = PRICE_TYPES[self.max_price_type].option;
        SearchOptions {
            status: self.status.clone(),
            weights: self.weights.clone(),
            corrupted: self.corrupted,
            mirrored: self.mirrored,
            augments: self.augments,
            max_price,
            max_price_type: max_price.and((!kind.is_empty()).then(|| kind.to_owned())),
            max_level: self.max_level.trim().parse().ok().filter(|l| *l > 0),
            weapon_set: self.weapon_set,
            rotation: self.rotation.clone(),
            // Each jewel socket's own, put in by `find_best`.
            jewel: None,
            // As is an off-hand's kind.
            kind: None,
        }
    }

    /// The listings picked in the other rows (by the site's id).
    fn picked_elsewhere(&self, slot: &str) -> std::collections::HashSet<String> {
        self.rows
            .iter()
            .filter(|r| r.slot != slot)
            .filter_map(|r| r.picked_id().map(str::to_owned))
            .collect()
    }

    fn row(&mut self, slot: &str) -> Option<&mut Row> {
        self.rows.iter_mut().find(|r| r.slot == slot)
    }

    /// The currency the most-to-pay is a worth in, when it needs
    /// converting to exalted before the search (chaos, divine; none for
    /// exalted, no limit, or one of the site's "only" filters).
    fn price_in(&self, options: &SearchOptions) -> Option<String> {
        let t = &PRICE_TYPES[self.max_price_type];
        (options.max_price.is_some() && t.option.is_empty() && t.worth_in != "exalted")
            .then(|| t.worth_in.to_owned())
    }

    /// "Find best" for a slot.
    pub fn find_best(&mut self, slot: &str) {
        let mut options = self.options();
        let uniques = self.uniques;
        match self.price_in(&options) {
            Some(c) => self.price_in.insert(slot.to_owned(), c),
            None => self.price_in.remove(slot),
        };
        let Some(row) = self.row(slot) else { return };
        if row.busy() {
            return;
        }
        options.jewel = row.jewel.is_some().then_some(row.kind);
        let kinds: Vec<Option<String>> = match &row.hand {
            Some(hand) if row.hand_kind == EVERY_KIND && !hand.every.is_empty() => {
                hand.every.iter().cloned().map(Some).collect()
            }
            Some(_) => vec![Some(row.hand_kind.clone())],
            None => vec![None],
        };
        let mut parts: Vec<Part> = kinds.into_iter().map(Part::Weighted).collect();
        if uniques && row.takes_uniques() {
            parts.push(Part::TryUniques);
        }
        row.run = Some(Run {
            options,
            parts,
            at: 0,
            notes: Vec::new(),
            failed: false,
        });
        row.note = None;
        row.equipped = None;
        self.go_on(slot);
    }

    /// The part a slot's "Find best" has come to is asked for; with none
    /// left, what was found is scored (nothing found and something failed:
    /// the row failed).
    fn go_on(&mut self, slot: &str) {
        let required = self.required.clone();
        let price_in = self.price_in.get(slot).cloned();
        let Some(row) = self.row(slot) else { return };
        let Some(run) = row.run.as_mut() else { return };
        let Some(part) = run.parts.get(run.at).cloned() else {
            let failed = run.failed;
            let notes = std::mem::take(&mut run.notes).join("\n");
            row.run = None;
            if !row.found.is_empty() {
                row.note = (!notes.is_empty()).then_some(notes);
                self.score(slot);
            } else if failed {
                row.step = Step::Failed(notes);
            } else {
                row.step = Step::Done;
                row.note = Some(if notes.is_empty() {
                    "Nothing found".into()
                } else {
                    format!("Nothing found\n{notes}")
                });
            }
            return;
        };
        let mut options = run.options.clone();
        match part {
            Part::Weighted(kind) => {
                row.step = Step::Weighing;
                options.kind = kind;
                let id = self.id(Pending::Query(slot.to_owned()));
                let slot = slot.to_owned();
                self.asks.push((id, TraderAsk::Query { slot, options }));
            }
            Part::TryUniques => {
                row.step = Step::Weighing;
                // With a most to pay, the uniques above it are passed over
                // first: three searches for uniques out of reach would
                // find nothing. Without one, prices don't matter here.
                if options.max_price.is_some() {
                    if self.want_prices.is_empty() {
                        self.uses.push(TraderUse::UniquePrices);
                    }
                    self.want_prices.push(slot.to_owned());
                } else {
                    self.try_uniques(slot, Vec::new());
                }
            }
            Part::Unique(pick) => {
                row.step = Step::Searching;
                let id = self.id(Pending::Search(slot.to_owned()));
                self.searches.push(Search {
                    id,
                    query: trader::unique_query(&pick, &options, &required),
                    unique: true,
                    want: trader::LISTINGS_PER_UNIQUE,
                    price_in,
                });
            }
        }
    }

    /// The part under way is done: on to the next.
    fn next_part(&mut self, slot: &str) {
        if let Some(run) = self.row(slot).and_then(|r| r.run.as_mut()) {
            run.at += 1;
        }
        self.go_on(slot);
    }

    /// PoB is asked which uniques help the slot most, without `skip`.
    fn try_uniques(&mut self, slot: &str, skip: Vec<String>) {
        let Some(run) = self.row(slot).and_then(|r| r.run.as_ref()) else {
            return;
        };
        let (kinds, options) = (run.kinds(), run.options.clone());
        let id = self.id(Pending::Uniques(slot.to_owned()));
        self.asks.push((
            id,
            TraderAsk::Uniques {
                slot: slot.to_owned(),
                kinds,
                skip,
                options,
            },
        ));
    }

    /// poe.ninja's unique prices came (or didn't: every unique is tried
    /// then, as the search itself keeps to the most to pay).
    pub fn priced(&mut self, prices: &Result<UniquePrices, String>) {
        for slot in std::mem::take(&mut self.want_prices) {
            let price_in = self.price_in.get(&slot).cloned();
            let Some(run) = self.row(&slot).and_then(|r| r.run.as_ref()) else {
                continue;
            };
            let skip = match (prices, run.options.max_price) {
                (Ok(prices), Some(max)) => {
                    // Typed as a worth in chaos or divines, one of the
                    // site's own currency filters, or in exalted.
                    let currency = price_in
                        .or(run.options.max_price_type.clone())
                        .unwrap_or_else(|| "exalted".into());
                    trader::too_dear(prices, max, &currency)
                }
                _ => Vec::new(),
            };
            self.try_uniques(&slot, skip);
        }
    }

    /// PoB's scores asked again for what each row found (the weights or
    /// augments changed). A row still being scored is asked again too:
    /// its answer on the way was worked out with the old weights, and is
    /// dropped when it comes (see `answered`). `keep_picks`: the listings
    /// picked stay, else each row picks its best by the new scores.
    fn rescore(&mut self, keep_picks: bool) {
        let slots: Vec<String> = self
            .rows
            .iter()
            .filter(|r| matches!(r.step, Step::Done | Step::Scoring) && !r.found.is_empty())
            .map(|r| r.slot.clone())
            .collect();
        for slot in slots {
            // A scoring for other weights still on its way is dropped for
            // this one, which must then pick the best in its place.
            let best_due = self
                .row(&slot)
                .is_some_and(|r| r.step == Step::Scoring && !r.keep_pick);
            self.score(&slot);
            if let Some(row) = self.row(&slot) {
                row.keep_pick = keep_picks && !best_due;
            }
        }
    }

    fn score(&mut self, slot: &str) {
        let options = self.options();
        let Some(row) = self.row(slot) else { return };
        row.step = Step::Scoring;
        row.keep_pick = false;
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
        // One "Put in build" per slot at a time: a double-click would
        // otherwise put the item in twice, the second time backing up
        // (and replacing) the build the first one already changed.
        if self
            .pending
            .values()
            .any(|p| matches!(p, Pending::Equip(s) if s == slot))
        {
            return;
        }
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
                let listings = self.listings as usize;
                match answer {
                    Ok(TraderAnswer::Query(query)) => {
                        // The mods every search must have go with PoB's.
                        let query = trader::with_required(&query, &self.required);
                        let id = self.id(Pending::Search(slot.clone()));
                        // Every kind together fetches about what one search
                        // does (ten a kind at least: the site hands them
                        // out by the ten): the site blocks an address that
                        // fetches much in a few minutes.
                        let runs = self
                            .row(&slot)
                            .and_then(|r| r.run.as_ref())
                            .map_or(1, |r| r.weighted().max(1));
                        let want = if runs > 1 {
                            (listings / runs).max(10).min(listings)
                        } else {
                            listings
                        };
                        self.searches.push(Search {
                            id,
                            query,
                            unique: false,
                            want,
                            price_in: self.price_in.get(&slot).cloned(),
                        });
                        if let Some(row) = self.row(&slot) {
                            row.step = Step::Searching;
                        }
                    }
                    Ok(_) => self.not_searched(&slot, "unexpected answer", false),
                    // One kind PoB can't weigh (no mod of it helps the
                    // build): the others, and the uniques, are still worth
                    // a look.
                    Err(e) => self.not_searched(&slot, &e, false),
                }
            }
            (Pending::Uniques(slot), answer) => match answer {
                Ok(TraderAnswer::Uniques(picks)) => {
                    if let Some(run) = self.row(&slot).and_then(|r| r.run.as_mut()) {
                        if picks.is_empty() {
                            // Said, or it would look as if none were tried.
                            run.notes.push("No unique does better here.".into());
                        }
                        run.parts.extend(picks.into_iter().map(Part::Unique));
                    }
                    self.next_part(&slot);
                }
                Ok(_) => self.not_searched(&slot, "unexpected answer", false),
                Err(e) => self.not_searched(&slot, &e, false),
            },
            (Pending::Score(slot), answer) => {
                // A newer scoring of this slot is on its way (the weights
                // changed since this one was asked): this answer is stale,
                // and only the newest is shown.
                if self
                    .pending
                    .values()
                    .any(|p| matches!(p, Pending::Score(s) if *s == slot))
                {
                    return true;
                }
                let sort = self.sort;
                let taken = self.picked_elsewhere(&slot);
                let Some(row) = self.row(&slot) else {
                    return true;
                };
                match answer {
                    Ok(TraderAnswer::Scores(scores)) => {
                        for (f, s) in row.found.iter_mut().zip(scores) {
                            f.scored(s);
                        }
                        row.step = Step::Done;
                        if !row.keep_pick || row.picked.is_none() {
                            row.pick_best(sort, &taken);
                        }
                    }
                    Ok(_) => row.step = Step::Failed("unexpected answer".into()),
                    Err(e) => {
                        // What was found stays, unscored.
                        row.note = Some(format!("Path of Building couldn't score them: {e}"));
                        row.step = Step::Done;
                        if row.picked.is_none() {
                            row.picked = (!row.found.is_empty()).then_some(0);
                        }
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
                // (they compare with the build). What's picked stays: it may
                // have been picked by hand, to be put in next.
                if done {
                    self.refresh();
                    self.rescore(true);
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
        match result {
            Ok(found) => {
                let Some(run) = self.row(&slot).and_then(|r| r.run.as_mut()) else {
                    return;
                };
                if let Some(note) = found.note {
                    let named = run.parts.len() > 1;
                    let part = run.parts[run.at].name();
                    run.notes.push(if named {
                        format!("{part}: {note}")
                    } else {
                        note
                    });
                }
                if run.at == 0 {
                    self.drop_found(&slot);
                }
                if let Some(row) = self.row(&slot) {
                    row.total += found.total;
                    row.pages
                        .extend(std::iter::repeat_n(found.url.clone(), found.results.len()));
                    row.url.get_or_insert(found.url);
                    row.rates = found.rates.or(row.rates.take());
                    row.found.extend(found.results.into_iter().map(Found::new));
                }
                self.next_part(&slot);
            }
            // The site (or its limits) refused: it would refuse the next
            // part too, so the rest aren't asked for. What the parts
            // before it found is kept.
            Err(e) => self.not_searched(&slot, &e, true),
        }
    }

    /// The part under way didn't work out: said under the row, and on to
    /// the next, or with `ends` to scoring what was found.
    fn not_searched(&mut self, slot: &str, e: &str, ends: bool) {
        let Some(run) = self.row(slot).and_then(|r| r.run.as_mut()) else {
            return;
        };
        // What an earlier press found goes, as a first answer would have it.
        let first = run.at == 0;
        run.refused(e, ends);
        if first {
            self.drop_found(slot);
        }
        if ends {
            self.go_on(slot);
        } else {
            self.next_part(slot);
        }
    }

    /// What a slot's search before this one found, gone; the row and its
    /// search under way stay.
    fn drop_found(&mut self, slot: &str) {
        if let Some(row) = self.row(slot) {
            let run = row.run.take();
            let step = row.step.clone();
            row.clear();
            row.run = run;
            row.step = step;
        }
    }

    /// "Open" by a slot's listing (its index in `found`): its page is
    /// looked for (once at a time).
    fn open_listing(&mut self, slot: &str, i: usize) {
        let Some(row) = self.row(slot) else { return };
        let Some(f) = row.found.get(i) else { return };
        if row.opening {
            return;
        }
        let listing = Box::new(f.result.clone());
        row.opening = true;
        row.open_failed = None;
        self.uses.push(TraderUse::OpenListing {
            slot: slot.to_owned(),
            listing,
        });
    }

    /// The page for `slot`'s picked listing came (the URL, to open) or
    /// didn't (said under the row).
    pub fn listing_page(&mut self, slot: &str, result: Result<String, String>) -> Option<String> {
        let row = self.row(slot)?;
        row.opening = false;
        match result {
            Ok(url) => {
                row.open_failed = None;
                Some(url)
            }
            Err(e) => {
                row.open_failed = Some(e);
                None
            }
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
            // A socket new to the window starts on the kind it holds;
            // one already there keeps the kind picked, while it takes it.
            if let Some(j) = &s.jewel
                && (row.jewel.is_none() || !j.kinds.contains(&row.kind))
            {
                row.kind = j.worn;
            }
            row.label = s.name().to_owned();
            row.jewel = s.jewel.clone();
            // An off-hand looks for the kind it holds until another is
            // picked; a pick stays while the main hand still allows it.
            if let Some(hand) = &s.hand {
                let untouched = row.hand.as_ref().is_none_or(|h| h.worn == row.hand_kind);
                let allowed = hand.kinds.contains(&row.hand_kind)
                    || row.hand_kind == EVERY_KIND && hand.every.len() > 1;
                if untouched || !allowed {
                    row.hand_kind = hand.worn.clone();
                }
            }
            row.hand = s.hand.clone();
            row.worn = s.item.clone();
            rows.push(row);
        }
        self.rows = rows;
        // "Highest level" follows the character's level, unless changed
        // by hand (then it stays).
        if let Some(level) = info.level.filter(|l| *l > 0) {
            let unchanged = self.max_level.trim().is_empty()
                || self.synced_level.as_deref() == Some(self.max_level.trim());
            if unchanged {
                self.max_level = level.to_string();
                self.synced_level = Some(self.max_level.clone());
            }
        }
        self.info = Some(Ok(info));
    }

    /// Another weapon set picked: its weapon slots and numbers are asked
    /// for, and what was found goes (as for another build): every score
    /// was worked out in the old set, and its weapon rows aren't this
    /// set's slots.
    pub fn pick_weapon_set(&mut self, set: u8) {
        if self.weapon_set == Some(set) {
            return;
        }
        self.weapon_set = Some(set);
        self.start_again(true);
    }

    /// The build changed (`other_build`: another file, not just saved):
    /// asked again. For another build, every slot's results go, and what
    /// was on its way for the old one is forgotten: its listings were
    /// scored against, and would be put into, a build no longer in use.
    /// (Audit: they survived the switch, and "Put in build" then put the
    /// old build's pick into the new one.)
    ///
    /// The weapon set and rotation picked were the old build's too: another
    /// character starts on its own. Kept, a set the new build doesn't have
    /// would be searched in, with no picker shown to leave it.
    pub fn build_changed(&mut self, other_build: bool) {
        if other_build {
            self.weapon_set = None;
            self.rotation = None;
        }
        self.start_again(other_build);
    }

    /// The build's facts asked again; with `forget`, what was found and
    /// what is on its way goes first.
    fn start_again(&mut self, forget: bool) {
        if forget {
            self.rows.clear();
            self.pending.clear();
            self.asks.clear();
            self.searches.clear();
            self.want_prices.clear();
            self.asking_info = false;
            self.rescore_due = false;
        }
        // Facts already asked for are of the build before this change
        // (two passives allocated one after the other): that answer would
        // show the old slots, so it is dropped and asked for again.
        if self.asking_info {
            self.pending.retain(|_, p| !matches!(p, Pending::Info));
            self.asks
                .retain(|(_, a)| !matches!(a, TraderAsk::Info { .. }));
            self.asking_info = false;
        }
        self.info = None;
        if self.open {
            self.refresh();
        }
    }

    fn resort(&mut self) {
        // From the top, each leaving what the rows above it took.
        let mut taken = std::collections::HashSet::new();
        for row in &mut self.rows {
            if row.step == Step::Done {
                row.pick_best(self.sort, &taken);
                taken.extend(row.picked_id().map(str::to_owned));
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
                let mut row = json!({
                    "slot": r.slot,
                    "label": r.label,
                    "jewel": r.jewel.as_ref().map(|_| r.kind.label()),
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
                    "opening": r.opening,
                    "open_failed": r.open_failed,
                    "found": found,
                    "equipped": r.equipped.as_ref().map(|e| match e {
                        Ok(_) => "ok".to_owned(),
                        Err(e) => format!("failed: {e}"),
                    }),
                });
                // Only for an off-hand: a check `exists: false` holds for
                // the rest.
                if r.hand.is_some() {
                    row["hand_kind"] = json!(r.hand_kind);
                }
                row
            })
            .collect();
        let info = match &self.info {
            None => json!(null),
            Some(Ok(i)) => json!({
                "skill": i.build.main_name(),
                "stats": i.stats.len(),
                "weapon_sets": i.weapon_sets,
                "weapon_set": i.weapon_set,
                "weapon_set_shown": i.shown_set(self.weapon_set),
                "weapon_set_note": i.weapon_set_note(self.weapon_set),
            }),
            Some(Err(e)) => json!({ "error": e }),
        };
        json!({
            "open": self.open,
            "info": info,
            "problem": self.problem,
            "rows": rows,
            "weights": trader::weights_text(&self.weights),
            "stat_search": self.stat_search,
            "max_level": self.max_level,
            "required": self.required.iter().map(|r| json!({
                "id": r.id,
                "text": r.text,
                "min": r.min,
            })).collect::<Vec<_>>(),
            "mod_search": self.mod_search,
            "stats_list": match &self.stats_list {
                None => json!(null),
                Some(Ok(l)) => json!(l.len()),
                Some(Err(e)) => json!({ "error": e }),
            },
            "status": self.status,
            "uniques": self.uniques,
            "sort": self.sort.label(),
            "total": self.total().0.map(|m| m.to_string()),
        })
    }
}

/// The window, while open. Closing it sets `t.open` false.
pub fn window(
    ctx: &egui::Context,
    t: &mut Trader,
    upgrades: &mut Upgrades,
    fold: &mut super::title_bar::Fold,
) {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        .with_inner_size([720.0, 760.0])
        .with_min_inner_size(fold.least([480.0, 320.0]));
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("trader"),
        builder,
        |ui, _class| {
            let bar = super::title_bar::show(ui, WINDOW_TITLE, fold);
            if bar.closed {
                t.open = false;
                return;
            }
            if bar.folded {
                return;
            }
            egui::CentralPanel::default().show(ui, |ui| {
                super::look::across(ui, |ui| contents(ui, t, upgrades, f32::INFINITY))
            });
            super::title_bar::resize_edges(ui);
        },
    );
}

/// The Trader: in its window, or in the panel for a harness run. The rows
/// are at most `height` tall.
pub fn contents(ui: &mut Ui, t: &mut Trader, upgrades: &mut Upgrades, height: f32) {
    if let Some(problem) = &t.problem {
        super::no_build::show(ui, problem);
        return;
    }
    // Above what waits for PoB: what was found is there to be read at once.
    let slots: Vec<(String, String)> = t
        .rows
        .iter()
        .map(|r| (r.slot.clone(), r.label.clone()))
        .collect();
    super::upgrade_watch::strip(ui, upgrades, &slots, &t.weighs());
    super::look::separator(ui);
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
            super::gem_icons::skill_label(
                ui,
                skill,
                RichText::new(format!(
                    "The best upgrade for each slot, by Path of Building's numbers for {skill}{whose}."
                ))
                .color(MUTED),
            );
        }
    }
    weapon_set_picker(ui, t);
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
            // Said rather than left out: a build without a socket would
            // otherwise look as if the window couldn't search for jewels.
            if !t.rows.iter().any(|r| r.jewel.is_some()) {
                ui.label(
                    RichText::new("Jewels: allocate a jewel socket on the passive tree first.")
                        .color(MUTED),
                );
            }
        });
    if let Some((slot, c)) = clicked {
        match c {
            RowClick::FindBest => t.find_best(&slot),
            RowClick::Open(url) => t.uses.push(TraderUse::Open(url)),
            RowClick::OpenListing(i) => t.open_listing(&slot, i),
            RowClick::Equip => t.equip(&slot),
            RowClick::Clear => {
                if let Some(row) = t.row(&slot) {
                    row.clear();
                }
            }
        }
    }
    super::look::separator(ui);
    let (total, priced, picked) = t.total();
    let mut clear_all = false;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                t.rows.iter().any(|r| r.step != Step::Idle),
                egui::Button::new("Clear all"),
            )
            .on_hover_text("Clear every slot's results")
            .clicked()
        {
            clear_all = true;
        }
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
    if clear_all {
        t.clear_all();
    }
}

/// "Weapon set: I / II (/ III)", as PoB's Items tab's buttons: the weapon
/// slots listed are that set's, and PoB's numbers are worked out in it
/// (driver.lua's in_weapon_set). Shown only for a build with more than one
/// set. It starts on the set the main skill is used in, and a line under
/// it explains a skill the build keeps to one set
/// (`TraderInfo::weapon_set_note`).
fn weapon_set_picker(ui: &mut Ui, t: &mut Trader) {
    let Some(Ok(info)) = &t.info else {
        return;
    };
    let count = info.weapon_sets.unwrap_or(0);
    if count < 2 {
        return;
    }
    let in_use = info.weapon_set_in_use.unwrap_or(1);
    let shown = info.shown_set(t.weapon_set);
    let note = info.weapon_set_note(t.weapon_set);
    let mut pick = None;
    ui.horizontal_wrapped(|ui| {
        ui.label("Weapon set");
        for set in 1..=count {
            let label = trader::roman(set);
            if ui
                .selectable_label(shown == set, label)
                .on_hover_text(if set == in_use {
                    format!("Weapon set {label}: the one your build has in use")
                } else {
                    format!("Weapon set {label}: its weapons, and PoB's numbers worked out in it")
                })
                .clicked()
                && shown != set
            {
                pick = Some(set);
            }
        }
    });
    // On a line of its own: beside the buttons it pushed them about as it
    // came and went.
    if let Some(note) = note {
        ui.label(RichText::new(note).color(MUTED));
    }
    if let Some(set) = pick {
        t.pick_weapon_set(set);
    }
}

/// With "Skill rotation DPS" weighed: which of the build's kept rotations
/// it plays out, as Next passives' picker beside Rank by. A rotation whose
/// enemies die measures clear speed, which is said beside it: what only
/// helps a long fight weighs little in a search by it. Until 2026-12-22 it
/// was played at one enemy life, where more damage often saved no use at
/// all, and Ches's ring search by "Mapping" weighed only Skill Speed; over
/// a range of lives (`pricer_core::rotation`'s lives.rs) damage counts too.
fn rotation_picker(ui: &mut Ui, t: &mut Trader) {
    if !t.weights.iter().any(|w| w.stat == trader::ROTATION_STAT) {
        return;
    }
    let Some(Ok(info)) = &t.info else {
        return;
    };
    let choices = info.rotations.clone();
    if choices.is_empty() {
        ui.label(
            RichText::new(
                "No skill rotation is kept for this build: make one in the Skill rotation window.",
            )
            .color(BAD),
        );
        return;
    }
    // The pick, or the Skill rotation window's (first) when none or gone.
    let shown = t
        .rotation
        .as_ref()
        .and_then(|n| choices.iter().find(|c| &c.name == n))
        .unwrap_or(&choices[0])
        .clone();
    ui.horizontal_wrapped(|ui| {
        ui.label("Rotation");
        egui::ComboBox::from_id_salt("trader-rotation")
            .selected_text(&shown.name)
            .show_ui(ui, |ui| {
                for c in &choices {
                    if ui.selectable_label(c.name == shown.name, &c.name).clicked() {
                        t.rotation = Some(c.name.clone());
                    }
                }
            });
        if shown.kills {
            ui.label(
                RichText::new("its enemies die: this weighs how fast packs die, not a long fight")
                    .color(MUTED),
            );
        } else if let Some(s) = shown.fight {
            ui.label(
                RichText::new(format!(
                    "over a boss fight of about {s:.0} s, as the rotation is set"
                ))
                .color(MUTED),
            );
        }
    });
}

enum RowClick {
    FindBest,
    Open(String),
    /// The listing at this index in the row's `found`.
    OpenListing(usize),
    Equip,
    Clear,
}

/// The search's options: status, sort, listings, and the weights.
fn options(ui: &mut Ui, t: &mut Trader) {
    let before = (
        t.weights.clone(),
        t.augments,
        t.listings,
        t.rotation.clone(),
        t.uniques,
    );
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
        ui.label("Highest level");
        ui.add(
            egui::TextEdit::singleline(&mut t.max_level)
                .hint_text("any")
                .desired_width(30.0),
        )
        .on_hover_text(
            "The highest level an item may need: your character's level in the build, \
             unless you change it (empty: any)",
        );
        // After the level's box, not before: where the row wraps, a lone box
        // was cut off from its "Highest level" (seen on Ches's PC).
        ui.checkbox(&mut t.uniques, "Uniques too").on_hover_text(
            "Path of Building also tries every unique in the slot, and the three that help \
             most are looked up on the trade site and ranked with the rares",
        );
        ui.toggle_value(&mut t.show_options, "Search weights...");
        let label = match t.required.len() {
            0 => "Must have...".to_owned(),
            n => format!("Must have ({n})..."),
        };
        ui.toggle_value(&mut t.show_required, label)
            .on_hover_text("Mods every search must have, like at least 10 Dexterity");
    });
    if t.show_options {
        egui::Frame::group(ui.style()).show(ui, |ui| weights(ui, t));
    }
    let required_before = t.required.clone();
    if t.show_required {
        t.want_stats();
        egui::Frame::group(ui.style()).show(ui, |ui| required(ui, t));
    }
    let changed_weights = before.0 != t.weights;
    let held = ui.input(|i| i.pointer.any_down());
    t.options_changed(
        changed_weights || before.1 != t.augments || before.3 != t.rotation,
        changed_weights
            || before.2 != t.listings
            || before.4 != t.uniques
            || required_before != t.required,
        held,
    );
}

/// "Must have...": mods every search must have, each with its least value.
fn required(ui: &mut Ui, t: &mut Trader) {
    ui.label(
        RichText::new(
            "Every \"Find best\" only finds items with all of these, on top of PoB's weights. \
             Leave the least value empty for any.",
        )
        .color(MUTED),
    );
    let mut remove = None;
    egui::Grid::new("trader-required")
        .num_columns(4)
        .show(ui, |ui| {
            for (i, r) in t.required.iter_mut().enumerate() {
                ui.label(RichText::new(r.kind()).color(MUTED));
                ui.label(&r.text);
                // While it's typed the box shows what was typed, not the
                // number read from it: "1." reads as 1, and shown as "1"
                // again no decimal (nor a minus sign) could be typed.
                let id = ui.make_persistent_id(("trader-least", &r.id));
                let mut text = ui
                    .data(|d| d.get_temp::<String>(id))
                    .unwrap_or_else(|| r.min.map(|m| m.to_string()).unwrap_or_default());
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .hint_text("at least")
                        .desired_width(60.0),
                );
                if edit.changed() {
                    let text = text.trim();
                    if text.is_empty() {
                        r.min = None;
                    } else if let Ok(v) = text.parse::<f64>()
                        && v.is_finite()
                    {
                        r.min = Some(v);
                    }
                }
                if edit.has_focus() {
                    ui.data_mut(|d| d.insert_temp(id, text));
                } else {
                    ui.data_mut(|d| d.remove::<String>(id));
                }
                if t_remove_button(ui) {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
    if let Some(i) = remove {
        t.required.remove(i);
    }
    let list = match &t.stats_list {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Getting the trade site's mods...");
            });
            return;
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("No list of mods: {e}"));
            if ui.button("Try again").clicked() {
                t.stats_list = None;
            }
            return;
        }
        Some(Ok(list)) => list,
    };
    let mut added: Option<(String, String)> = None;
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("trader-add-mod")
            .selected_text("Add a mod")
            .height(360.0)
            .width(420.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                let search = ui.add(
                    egui::TextEdit::singleline(&mut t.mod_search)
                        .hint_text("Search mods (\"dex\", \"pseudo life\")")
                        .desired_width(f32::INFINITY),
                );
                // Enter in the box takes the first match. Read now: once the
                // box is focused again below, `lost_focus` says no.
                let enter = search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if !enter && ui.memory(|m| m.focused().is_none()) {
                    search.request_focus();
                }
                if t.mod_search.trim().is_empty() {
                    ui.label(RichText::new("Type to find a mod").color(MUTED));
                    return;
                }
                let mut shown = 0;
                let mut more = 0;
                for (id, text) in list {
                    if t.required.iter().any(|r| &r.id == id)
                        || !trader::stat_matches(id, text, &t.mod_search)
                    {
                        continue;
                    }
                    if shown == MOD_MATCHES {
                        more += 1;
                        continue;
                    }
                    shown += 1;
                    let pick = ui.selectable_label(
                        false,
                        format!("{}  {}", text, trader::stat_kind(id).to_lowercase()),
                    );
                    let entered = shown == 1 && enter;
                    if pick.clicked() || entered {
                        added = Some((id.clone(), text.clone()));
                    }
                }
                if shown == 0 {
                    ui.label(RichText::new("No mod matches").color(MUTED));
                } else if more > 0 {
                    ui.label(
                        RichText::new(format!("{more} more: add a word to narrow it")).color(MUTED),
                    );
                }
                if added.is_some() {
                    ui.close();
                }
            });
        if !t.required.is_empty() && ui.button("Clear").clicked() {
            t.required.clear();
        }
    });
    if let Some((id, text)) = added {
        t.mod_search.clear();
        t.required.push(Required {
            id,
            text,
            min: None,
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
        stats.iter().find(|s| s.stat == stat).map_or_else(
            || {
                // The rotation's stat is offered only while the build
                // keeps a rotation; a weight kept from before still
                // reads as words (its search then says what's missing).
                if stat == trader::ROTATION_STAT {
                    "Skill rotation DPS".to_owned()
                } else {
                    stat.to_owned()
                }
            },
            |s| s.label.clone(),
        )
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
                let name = ui.label(label(&w.stat));
                if w.stat == trader::ROTATION_STAT {
                    name.on_hover_text(
                        "The DPS of the build's skill rotation (the Skill rotation window's), \
                         played out for every mod PoB weighs and every listing it scores. \
                         Slower than PoB's own stats: one calculation per step.",
                    );
                }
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
    rotation_picker(ui, t);
    ui.horizontal(|ui| {
        let mut added: Option<String> = None;
        egui::ComboBox::from_id_salt("trader-add-stat")
            .selected_text("Add a stat")
            .height(320.0)
            // A click in the search box mustn't close it.
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                let search = ui.add(
                    egui::TextEdit::singleline(&mut t.stat_search)
                        .hint_text("Search stats")
                        .desired_width(f32::INFINITY),
                );
                // Typing goes straight into it when the list opens.
                // Enter in the box takes the first match. Read now: once the
                // box is focused again below, `lost_focus` says no.
                let enter = search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if !enter && ui.memory(|m| m.focused().is_none()) {
                    search.request_focus();
                }
                let mut shown = 0;
                for s in &stats {
                    if t.weights.iter().any(|w| w.stat == s.stat) || !s.matches(&t.stat_search) {
                        continue;
                    }
                    shown += 1;
                    let pick = ui.selectable_label(false, &s.label);
                    let entered = shown == 1 && enter;
                    if pick.clicked() || entered {
                        added = Some(s.stat.clone());
                    }
                }
                if shown == 0 {
                    ui.label(RichText::new("No stat matches").color(MUTED));
                }
                if added.is_some() {
                    ui.close();
                }
            });
        if let Some(stat) = added {
            t.stat_search.clear();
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
            .selected_text(PRICE_TYPES[t.max_price_type].label)
            .show_ui(ui, |ui| {
                for (i, p) in PRICE_TYPES.iter().enumerate() {
                    ui.selectable_value(&mut t.max_price_type, i, p.label);
                }
            })
            .response
            .on_hover_text(
                "Exalted, chaos or divine: listings in any currency worth up to this much \
                 (chaos and divines are turned into exalted at poe.ninja's rates). \
                 \"Listings only\": only listings priced in that currency.",
            );
    });
}

fn t_remove_button(ui: &mut Ui) -> bool {
    ui.small_button("x").on_hover_text("Leave it out").clicked()
}

/// A jewel socket's "Regular / Time-Lost / ...": the kind of jewel its
/// search looks for (PoB asks the same in its popup). Nothing for a slot
/// that isn't one, or takes only regular jewels. Another kind picked
/// clears what was found: it was the old kind's.
fn jewel_picker(ui: &mut Ui, r: &mut Row) {
    let Some(jewel) = r.jewel.as_ref().filter(|j| j.kinds.len() > 1) else {
        return;
    };
    let kinds = jewel.kinds.clone();
    let mut kind = r.kind;
    egui::ComboBox::from_id_salt(("trader-jewel", &r.slot))
        .selected_text(kind.label())
        .show_ui(ui, |ui| {
            for k in kinds {
                ui.selectable_value(&mut kind, k, k.label());
            }
        })
        .response
        .on_hover_text(
            "The kind of jewel to look for. Time-Lost jewels change the passives around \
             the socket. The others are uniques whose mods differ from one to the next: \
             the search finds the ones that suit your build.",
        );
    if kind != r.kind {
        r.clear();
        r.kind = kind;
    }
}

/// The kind of item an off-hand's search looks for: the kind worn, as PoB's
/// Trader would, until another is picked. "Every kind" looks for each held
/// kind and ranks what they all found together, so nobody has to compare
/// four searches by hand. Another pick clears what was found, as a jewel
/// socket's does.
fn hand_picker(ui: &mut Ui, r: &mut Row) {
    let Some(hand) = r.hand.as_ref().filter(|h| h.kinds.len() > 1) else {
        return;
    };
    let mut kind = r.hand_kind.clone();
    let every = hand.every.join(", ");
    egui::ComboBox::from_id_salt(("trader-hand", &r.slot))
        .selected_text(&kind)
        // All of them without scrolling: ten one-handed kinds and "Every
        // kind" are a little more than a list's usual height.
        .height(320.0)
        .show_ui(ui, |ui| {
            if hand.every.len() > 1 {
                ui.selectable_value(&mut kind, EVERY_KIND.to_owned(), EVERY_KIND)
                    .on_hover_text(format!("{every}: a search for each, ranked together"));
                ui.separator();
            }
            for k in &hand.kinds {
                ui.selectable_value(&mut kind, k.clone(), k);
            }
        })
        .response
        .on_hover_text("The kind of off-hand to look for: whatever fits beside your weapon.");
    if kind != r.hand_kind {
        r.clear();
        r.hand_kind = kind;
    }
}

/// What's worn in the slot; for a socket on the tree, which one it is too.
fn worn_text(r: &Row) -> Option<String> {
    let worn = r.worn.as_deref();
    let Some(jewel) = &r.jewel else {
        return worn.map(str::to_owned);
    };
    let worn = worn.unwrap_or("Empty");
    Some(match &jewel.near {
        Some(near) => format!("{worn} (near {near})"),
        None => worn.to_owned(),
    })
}

/// A slot's row: its name and worn item, Find best, and what was found.
fn row(ui: &mut Ui, t: &mut Trader, i: usize) -> Option<RowClick> {
    let sort = t.sort;
    let r = &mut t.rows[i];
    let mut click = None;
    // A jewel socket's text says which socket it is. The buttons that come
    // with results squeezed it to "Empty (ne…" (seen on Ches's PC,
    // 2026-12-23), so then it goes on a line of its own.
    // (An off-hand's list of kinds takes the same room.)
    let below = (r.jewel.is_some() || r.hand.is_some()) && !r.found.is_empty();
    ui.horizontal(|ui| {
        ui.add_sized(
            [92.0, 18.0],
            egui::Label::new(RichText::new(&r.label).strong()).truncate(),
        );
        if r.busy() {
            ui.spinner();
            let part = r.run.as_ref().and_then(|run| run.parts.get(run.at));
            let doing = match (&r.step, part) {
                (Step::Weighing, Some(Part::TryUniques)) => "PoB is trying each one...",
                (Step::Weighing, _) => "PoB is weighing the mods...",
                (Step::Searching, _) => "Searching...",
                _ => "PoB is scoring them...",
            };
            let text = match (&r.run, part) {
                (Some(run), Some(part)) if run.parts.len() > 1 => {
                    // Which of several kinds; the uniques after them have
                    // no number, as how many there'll be isn't known yet.
                    let of = match part {
                        Part::Weighted(_) if run.weighted() > 1 => {
                            format!(" ({} of {})", run.at + 1, run.weighted())
                        }
                        _ => String::new(),
                    };
                    format!("{}{of}: {doing}", part.name())
                }
                _ => doing.to_owned(),
            };
            ui.label(RichText::new(text).color(MUTED));
        } else {
            jewel_picker(ui, r);
            hand_picker(ui, r);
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
            if let Some(url) = r.page()
                && ui
                    .button("Open search")
                    .on_hover_text("The whole search on the trade site")
                    .clicked()
            {
                click = Some(RowClick::Open(url.clone()));
            }
            if r.picked.is_some()
                && ui
                    .button("Put in build")
                    .on_hover_text(
                        "The picked listing is added to your build and worn here, and the build saved \
                         (the old file is kept in the app's cache).",
                    )
                    .clicked()
            {
                click = Some(RowClick::Equip);
            }
            if !r.found.is_empty() && ui.small_button("x").on_hover_text("Clear").clicked() {
                click = Some(RowClick::Clear);
            }
        }
        if let Some(text) = worn_text(r).filter(|_| !below) {
            ui.add(egui::Label::new(RichText::new(text).color(MUTED)).truncate());
        }
    });
    if let Some(text) = worn_text(r).filter(|_| below) {
        ui.label(RichText::new(text).color(MUTED));
    }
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
        // Room beside the list for the score and "Travel to hideout"; more
        // while "Open" stands beside it (no POESESSID saved, or a seller
        // met in person), or the row outgrows and widens the window.
        let beside = if super::travel::ready(ui.ctx(), &r.found[picked].result) {
            240.0
        } else {
            290.0
        };
        let width = ui.available_width() - beside;
        super::dropdown::combo(
            ui,
            ("trader-row", &r.slot),
            order.len(),
            |c| c.selected_text(shown).width(width),
            |ui, search| {
                for &j in &order {
                    let f = &r.found[j];
                    if let Some(resp) = search.value(ui, &mut choice, j, listing_text(f)) {
                        resp.on_hover_ui(|ui| tooltip(ui, f));
                    }
                }
            },
        )
        .response
        .on_hover_ui(|ui| tooltip(ui, &r.found[picked]));
        r.picked = Some(choice);
        if let Some(s) = r.found[choice].score.as_ref() {
            score_label(ui, s);
        }
        // Ches's ask (2026-12-19, and 2026-12-22 "instead of Open"): buy
        // what the Trader found without going to the trade site's page for
        // it. "Open" stays wherever travelling can't be done: a seller met
        // in person, or no POESESSID saved (the button logs in first then).
        let listing = &r.found[choice].result;
        if !super::travel::ready(ui.ctx(), listing) {
            let open = ui
                .add_enabled(!r.opening, egui::Button::new("Open"))
                .on_hover_text("This listing on the trade site");
            if open.clicked() {
                click = Some(RowClick::OpenListing(choice));
            }
        }
        super::travel::button(ui, listing, "Travel to hideout");
    });
    super::travel::note(ui, [r.found[picked].result.id.as_str()]);
    if r.opening {
        ui.label(RichText::new("Finding the listing on the trade site...").color(MUTED));
    }
    if let Some(e) = &r.open_failed {
        ui.colored_label(BAD, format!("Couldn't open the listing: {e}"));
    }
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
pub fn tooltip(ui: &mut Ui, f: &Found) {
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

    /// The window with "Uniques too" off: a "Find best" is then the
    /// weighted searches alone, which most of these tests are about.
    fn rares_only() -> Trader {
        Trader {
            uniques: false,
            ..Trader::new()
        }
    }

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
                "stats": [{"stat": "FullDPS", "label": "Full DPS"}],
                "level": 23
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
    fn the_highest_level_follows_the_character_unless_changed_by_hand() {
        let mut t = rares_only();
        let with_level = |level: u32| {
            let TraderAnswer::Info(mut i) = info(&["Helmet"]) else {
                unreachable!()
            };
            i.level = Some(level);
            i
        };
        t.use_info(with_level(23));
        assert_eq!(t.max_level, "23");
        assert_eq!(t.options().max_level, Some(23));
        t.use_info(with_level(24));
        assert_eq!(t.max_level, "24");
        t.max_level = "40".into();
        t.use_info(with_level(25));
        assert_eq!(t.max_level, "40");
        t.max_level.clear();
        t.use_info(with_level(26));
        assert_eq!(t.max_level, "26");
    }

    #[test]
    fn the_required_mods_go_with_the_search_and_clear_all_empties_every_done_slot() {
        let mut t = rares_only();
        t.open = true;
        t.refresh();
        let [(info_id, TraderAsk::Info { .. })] = t.take_asks()[..] else {
            panic!("the build's facts first");
        };
        t.answered(info_id, Ok(info(&["Helmet", "Ring 1"])));
        t.required = vec![Required {
            id: "pseudo.pseudo_total_dexterity".into(),
            text: "+# total to Dexterity".into(),
            min: Some(10.0),
        }];
        for slot in ["Helmet", "Ring 1"] {
            t.find_best(slot);
            let asks = t.take_asks();
            let (qid, TraderAsk::Query { .. }) = &asks[0] else {
                panic!("PoB's search");
            };
            let weighted = json!({"stats": [{"type": "weight", "filters": [{"id": "x"}]}]});
            t.answered(*qid, Ok(TraderAnswer::Query(weighted)));
        }
        let searches = t.take_searches();
        assert_eq!(
            searches[0].query["stats"][1],
            json!({"type": "and", "filters": [
                {"id": "pseudo.pseudo_total_dexterity", "value": {"min": 10.0}}
            ]})
        );
        // The Helmet's failed; the ring's is still out.
        t.found(searches[0].id, Err("too complex".into()));
        assert!(matches!(t.rows[0].step, Step::Failed(_)));
        t.clear_all();
        assert_eq!(t.rows[0].step, Step::Idle);
        assert_eq!(t.rows[0].worn.as_deref(), Some("Old"));
        assert_eq!(t.rows[1].step, Step::Searching);
    }

    /// A Trader with `slots`, each found two listings and scored once.
    fn scored(slots: &[&str]) -> Trader {
        let mut t = rares_only();
        t.open = true;
        t.refresh();
        let [(info_id, TraderAsk::Info { .. })] = t.take_asks()[..] else {
            panic!("the build's facts first");
        };
        t.answered(info_id, Ok(info(slots)));
        for slot in slots {
            t.find_best(slot);
            let asks = t.take_asks();
            let (qid, TraderAsk::Query { .. }) = &asks[0] else {
                panic!("PoB's search");
            };
            t.answered(*qid, Ok(TraderAnswer::Query(json!({"stats": []}))));
            let searches = t.take_searches();
            t.found(searches[0].id, Ok(found(&["a", "b"])));
            let asks = t.take_asks();
            let (sid, TraderAsk::Score { .. }) = &asks[0] else {
                panic!("PoB's scores");
            };
            t.answered(*sid, Ok(TraderAnswer::Scores(vec![Score::default(); 2])));
        }
        assert!(t.settled());
        t
    }

    /// A jewel socket's kind goes with its search and no other slot's, and
    /// stays through a refresh; another kind clears what was found.
    #[test]
    fn a_jewel_socket_is_searched_for_the_kind_picked() {
        let facts = || {
            serde_json::from_value::<TraderInfo>(json!({"slots": [
                {"slot": "Helmet", "item": "Old"},
                {"slot": "Jewel 60735", "label": "Jewel 1", "item": "Lost Spark", "jewel": {
                    "kinds": ["Base", "Radius", "Megalomaniac"], "worn": "Radius",
                    "near": "Honed Instincts"}},
                {"slot": "Jewel 61419", "label": "Jewel 2", "jewel": {"kinds": ["Base"]}},
            ]}))
            .unwrap()
        };
        let mut t = rares_only();
        t.use_info(facts());
        assert_eq!(t.rows[1].label, "Jewel 1");
        assert_eq!(
            worn_text(&t.rows[1]).as_deref(),
            Some("Lost Spark (near Honed Instincts)")
        );
        assert_eq!(worn_text(&t.rows[2]).as_deref(), Some("Empty"));
        assert_eq!(t.rows[1].kind, JewelKind::TimeLost, "the kind it holds");
        t.rows[1].kind = JewelKind::Megalomaniac;
        t.use_info(facts());
        for slot in ["Helmet", "Jewel 60735", "Jewel 61419"] {
            t.find_best(slot);
        }
        let kinds: Vec<Option<JewelKind>> = t
            .take_asks()
            .into_iter()
            .map(|(_, ask)| match ask {
                TraderAsk::Query { options, .. } => options.jewel,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                None,
                Some(JewelKind::Megalomaniac),
                Some(JewelKind::Regular)
            ]
        );
        // Cleared, it's the same socket still.
        t.rows[1].clear();
        assert_eq!(t.rows[1].label, "Jewel 1");
        assert_eq!(t.rows[1].kind, JewelKind::Megalomaniac);
        assert!(t.rows[1].jewel.is_some());
    }

    fn off_hand() -> TraderInfo {
        serde_json::from_value(json!({"slots": [
            {"slot": "Helmet", "item": "Old"},
            {"slot": "Weapon 2", "item": "Doom Ward", "hand": {
                "kinds": ["Shield", "Buckler", "Focus", "Dagger"], "worn": "Shield",
                "every": ["Shield", "Buckler", "Focus"]}},
        ]}))
        .unwrap()
    }

    /// The kind and the job's id of the one query waiting.
    fn kind_asked(t: &mut Trader) -> (u64, Option<String>) {
        let mut asks = t.take_asks();
        assert_eq!(asks.len(), 1, "{asks:?}");
        match asks.remove(0) {
            (id, TraderAsk::Query { options, .. }) => (id, options.kind),
            other => panic!("{other:?}"),
        }
    }

    /// An off-hand is searched for the kind it holds until another is
    /// picked, and no other slot's search has a kind.
    #[test]
    fn an_off_hand_is_searched_for_the_kind_picked() {
        let mut t = rares_only();
        t.use_info(off_hand());
        t.find_best("Helmet");
        assert_eq!(kind_asked(&mut t).1, None);
        t.find_best("Weapon 2");
        assert_eq!(kind_asked(&mut t).1.as_deref(), Some("Shield"));
        t.rows[1].clear();
        t.rows[1].hand_kind = "Focus".into();
        // The pick stays through a refresh.
        t.use_info(off_hand());
        t.find_best("Weapon 2");
        assert_eq!(kind_asked(&mut t).1.as_deref(), Some("Focus"));
        // Unless the main hand no longer allows it.
        let mut bow = off_hand();
        bow.slots[1].hand = Some(HandSlot {
            kinds: vec!["Quiver".into()],
            worn: "Quiver".into(),
            every: vec!["Quiver".into()],
        });
        t.use_info(bow);
        assert_eq!(t.rows[1].hand_kind, "Quiver");
    }

    /// "Every kind": one search after the other, all their listings scored
    /// together, each keeping its own search's page.
    #[test]
    fn every_kind_is_searched_in_turn_and_scored_together() {
        let mut t = rares_only();
        t.listings = 20;
        t.use_info(off_hand());
        t.rows[1].hand_kind = EVERY_KIND.into();
        t.find_best("Weapon 2");
        for (kind, listing) in [("Shield", "s"), ("Buckler", "b"), ("Focus", "f")] {
            let (id, asked) = kind_asked(&mut t);
            assert_eq!(asked.as_deref(), Some(kind));
            t.answered(id, Ok(TraderAnswer::Query(json!({}))));
            let searches = t.take_searches();
            assert_eq!(searches.len(), 1);
            // Three kinds of ten, not three of twenty.
            assert_eq!(searches[0].want, 10);
            let mut found = found(&[listing]);
            found.url = format!("https://example.com/{listing}");
            t.found(searches[0].id, Ok(found));
        }
        let asks = t.take_asks();
        let [(id, TraderAsk::Score { items, .. })] = asks.as_slice() else {
            panic!("{asks:?}");
        };
        assert_eq!(items.len(), 3);
        let gains = [1.0, 2.0, 9.0].map(|g| score_of(g).remove(0));
        t.answered(*id, Ok(TraderAnswer::Scores(gains.into())));
        let row = &t.rows[1];
        assert_eq!(row.step, Step::Done);
        assert_eq!(row.total, 3);
        assert_eq!(row.picked, Some(2), "the focus gains most");
        assert_eq!(row.page().unwrap(), "https://example.com/f");
        assert!(row.run.is_none());
        // Searched again, the old listings go with the first new answer.
        t.find_best("Weapon 2");
        let (id, _) = kind_asked(&mut t);
        t.answered(id, Ok(TraderAnswer::Query(json!({}))));
        let id = t.take_searches()[0].id;
        t.found(id, Ok(found(&["new"])));
        assert_eq!(t.rows[1].found.len(), 1);
    }

    /// A kind PoB can't weigh is passed over; a search the site refuses
    /// ends the run (the next would be refused too), what the others found
    /// is kept, and the row says which kinds weren't looked for.
    #[test]
    fn a_refused_kind_ends_the_run_and_keeps_what_was_found() {
        let mut t = rares_only();
        t.use_info(off_hand());
        t.rows[1].hand_kind = EVERY_KIND.into();
        t.find_best("Weapon 2");
        let (id, _) = kind_asked(&mut t);
        t.answered(id, Err("found no mods".into()));
        let (id, kind) = kind_asked(&mut t);
        assert_eq!(kind.as_deref(), Some("Buckler"));
        t.answered(id, Ok(TraderAnswer::Query(json!({}))));
        let id = t.take_searches()[0].id;
        t.found(id, Ok(found(&["b"])));
        let (id, _) = kind_asked(&mut t);
        t.answered(id, Ok(TraderAnswer::Query(json!({}))));
        let id = t.take_searches()[0].id;
        t.found(id, Err("Rate limited, try again in 40s".into()));
        assert_eq!(t.rows[1].step, Step::Scoring);
        assert_eq!(t.rows[1].found.len(), 1);
        let note = t.rows[1].note.clone().unwrap();
        assert!(
            note.contains("Shield not searched: found no mods"),
            "{note}"
        );
        assert!(note.contains("Focus not searched: Rate limited"), "{note}");
        // Refused from the start: no more is asked, and the row says why.
        let mut t = rares_only();
        t.use_info(off_hand());
        t.rows[1].hand_kind = EVERY_KIND.into();
        t.find_best("Weapon 2");
        let (id, _) = kind_asked(&mut t);
        t.answered(id, Ok(TraderAnswer::Query(json!({}))));
        let id = t.take_searches()[0].id;
        t.found(id, Err("Not signed in".into()));
        assert!(t.take_asks().is_empty());
        assert!(matches!(&t.rows[1].step, Step::Failed(e) if e.contains("Not signed in")));
        assert!(!t.rows[1].busy());
    }

    fn pick(name: &str) -> UniquePick {
        UniquePick {
            name: name.into(),
            base: "Hunter Hood".into(),
            score: 5.0,
        }
    }

    /// The one job waiting, which must be PoB trying its uniques: its id,
    /// the kinds and the names left out.
    fn uniques_asked(t: &mut Trader) -> (u64, Vec<String>, Vec<String>) {
        let mut asks = t.take_asks();
        assert_eq!(asks.len(), 1, "{asks:?}");
        match asks.remove(0) {
            (
                id,
                TraderAsk::Uniques {
                    kinds, mut skip, ..
                },
            ) => {
                skip.sort();
                (id, kinds, skip)
            }
            other => panic!("{other:?}"),
        }
    }

    /// "Uniques too" (Ches, 2026-12-24): after the rares, PoB picks the
    /// uniques that help, each is looked up by name, and all are scored
    /// and ranked together, each with its own search's page.
    #[test]
    fn uniques_are_looked_up_and_ranked_with_the_rares() {
        let mut t = Trader::new();
        let TraderAnswer::Info(i) = info(&["Helmet"]) else {
            unreachable!()
        };
        t.use_info(i);
        t.find_best("Helmet");
        let (id, _) = kind_asked(&mut t);
        t.answered(id, Ok(TraderAnswer::Query(json!({}))));
        let search = t.take_searches().remove(0);
        assert!(!search.unique);
        assert_eq!(search.want, trader::DEFAULT_LISTINGS, "as without them");
        t.found(search.id, Ok(found(&["rare"])));
        let (id, kinds, skip) = uniques_asked(&mut t);
        assert!(kinds.is_empty() && skip.is_empty());
        assert!(t.take_uses().is_empty(), "no limit, no prices needed");
        t.answered(
            id,
            Ok(TraderAnswer::Uniques(vec![pick("Goldrim"), pick("Crown")])),
        );
        for name in ["Goldrim", "Crown"] {
            assert!(!t.settled());
            let searches = t.take_searches();
            assert_eq!(searches.len(), 1, "one at a time");
            assert!(searches[0].unique);
            assert_eq!(searches[0].query["name"], name);
            assert_eq!(searches[0].want, trader::LISTINGS_PER_UNIQUE);
            let mut found = found(&[name]);
            found.url = format!("https://example.com/{name}");
            t.found(searches[0].id, Ok(found));
        }
        let asks = t.take_asks();
        let [(id, TraderAsk::Score { items, .. })] = asks.as_slice() else {
            panic!("{asks:?}");
        };
        assert_eq!(items.len(), 3);
        let gains = [1.0, 9.0, 2.0].map(|g| score_of(g).remove(0));
        t.answered(*id, Ok(TraderAnswer::Scores(gains.into())));
        let row = &t.rows[0];
        assert_eq!(row.step, Step::Done);
        assert_eq!(row.note, None);
        assert_eq!(row.picked_id(), Some("Goldrim"));
        assert_eq!(row.page().unwrap(), "https://example.com/Goldrim");
        assert!(t.settled());
    }

    /// With a most to pay, poe.ninja's prices come first and the uniques
    /// above it are left out; without prices, all are tried.
    #[test]
    fn uniques_above_the_most_to_pay_are_left_out() {
        let prices = UniquePrices {
            currency: "exalted".into(),
            per_divine: Some(100.0),
            prices: [("Cheap".to_owned(), 5.0), ("Dear".to_owned(), 300.0)].into(),
            rates: None,
        };
        for (answer, wanted) in [
            (Ok(prices), vec!["Dear".to_owned()]),
            (Err("no poe.ninja".to_owned()), vec![]),
        ] {
            let mut t = Trader::new();
            t.max_price = "2".into();
            t.max_price_type = PRICE_TYPES
                .iter()
                .position(|p| p.label == "divine")
                .unwrap();
            t.use_info(off_hand());
            t.rows[1].hand_kind = "Focus".into();
            t.find_best("Weapon 2");
            let (id, _) = kind_asked(&mut t);
            // PoB can't weigh the rares: the uniques are still tried.
            t.answered(id, Err("found no mods".into()));
            assert_eq!(t.take_uses(), [TraderUse::UniquePrices]);
            assert!(!t.settled() && t.take_asks().is_empty());
            t.priced(&answer);
            let (id, kinds, skip) = uniques_asked(&mut t);
            assert_eq!(kinds, ["Focus"]);
            assert_eq!(skip, wanted);
            t.answered(id, Ok(TraderAnswer::Uniques(vec![pick("Cheap")])));
            let search = t.take_searches().remove(0);
            // Converted to exalted by the app, as the rares' limit is.
            assert_eq!(search.price_in.as_deref(), Some("divine"));
            t.found(search.id, Ok(found(&["c"])));
            let note = t.rows[1].note.clone().unwrap();
            assert_eq!(note, "Focus not searched: found no mods");
            // Prices nobody waits for change nothing.
            t.take_asks();
            t.priced(&answer);
            assert!(t.take_asks().is_empty());
        }
    }

    /// The site refusing a unique's search ends the run: what was found is
    /// scored, and the row names what wasn't looked for. No unique that
    /// helps is said too, and isn't a failure.
    #[test]
    fn a_refused_unique_keeps_the_rares() {
        let start = || {
            let mut t = Trader::new();
            t.use_info(off_hand());
            t.find_best("Helmet");
            let (id, _) = kind_asked(&mut t);
            t.answered(id, Ok(TraderAnswer::Query(json!({}))));
            t
        };
        let mut t = start();
        let id = t.take_searches()[0].id;
        t.found(id, Ok(found(&["rare"])));
        let (id, ..) = uniques_asked(&mut t);
        t.answered(
            id,
            Ok(TraderAnswer::Uniques(vec![pick("Goldrim"), pick("Crown")])),
        );
        let id = t.take_searches()[0].id;
        t.found(id, Err("rate limited".into()));
        assert!(t.take_searches().is_empty());
        assert_eq!(t.rows[0].step, Step::Scoring);
        assert_eq!(
            t.rows[0].note.as_deref(),
            Some("Goldrim, Crown not searched: rate limited")
        );
        // Refused from the start: the site's words alone, nothing more sent.
        let mut t = start();
        let id = t.take_searches()[0].id;
        t.found(id, Err("Not signed in".into()));
        assert!(t.take_asks().is_empty());
        assert_eq!(t.rows[0].step, Step::Failed("Not signed in".into()));
        // Nothing at all found.
        let mut t = start();
        let id = t.take_searches()[0].id;
        t.found(id, Ok(found(&[])));
        let (id, ..) = uniques_asked(&mut t);
        t.answered(id, Ok(TraderAnswer::Uniques(vec![])));
        assert_eq!(t.rows[0].step, Step::Done);
        let note = t.rows[0].note.clone().unwrap();
        assert!(note.contains("No unique does better"), "{note}");
    }

    /// Uniques belong beside a socket's regular jewels only: the picker's
    /// other kinds are one unique each, and an item's own socket takes none.
    #[test]
    fn a_jewel_socket_looks_for_uniques_beside_regular_jewels_only() {
        let mut row = Row::new("Jewel 1".into(), None);
        assert!(row.takes_uniques());
        let socket = |kinds: Vec<JewelKind>| {
            Some(JewelSlot {
                kinds,
                ..JewelSlot::default()
            })
        };
        row.jewel = socket(JewelKind::ALL.to_vec());
        row.kind = JewelKind::Regular;
        assert!(row.takes_uniques());
        row.kind = JewelKind::Megalomaniac;
        assert!(!row.takes_uniques());
        row.kind = JewelKind::Regular;
        row.jewel = socket(vec![JewelKind::Regular]);
        assert!(!row.takes_uniques());
    }

    /// The build changed again while its facts were on their way: the late
    /// answer (of the build before) isn't shown, the next one is.
    #[test]
    fn facts_asked_before_a_change_are_not_shown() {
        let mut t = rares_only();
        t.open = true;
        t.build_changed(false);
        let [(before, TraderAsk::Info { .. })] = t.take_asks()[..] else {
            panic!("the build's facts");
        };
        t.build_changed(false);
        let [(after, TraderAsk::Info { .. })] = t.take_asks()[..] else {
            panic!("the build's facts again");
        };
        assert!(!t.answered(before, Ok(info(&["Helmet"]))));
        assert!(t.info.is_none() && t.rows.is_empty());
        assert!(t.answered(after, Ok(info(&["Helmet", "Jewel 1"]))));
        assert_eq!(t.rows.len(), 2);
    }

    /// Two sockets' searches find the same jewels: each row starts on one
    /// the other hasn't picked, until there is no other.
    #[test]
    fn one_listing_is_not_picked_in_two_rows() {
        let mut t = scored(&["Jewel 1", "Jewel 2", "Jewel 3"]);
        let picked = |t: &Trader| -> Vec<String> {
            t.rows
                .iter()
                .map(|r| r.picked_id().unwrap().to_owned())
                .collect()
        };
        assert_eq!(picked(&t), ["a", "b", "a"]);
        t.resort();
        assert_eq!(picked(&t), ["a", "b", "a"]);
    }

    /// PoB's scores for two listings, the first gaining `gain`. With the
    /// weight PoB gives beside it: the listings are ranked by that.
    fn score_of(gain: f64) -> Vec<Score> {
        vec![
            Score {
                weight: Some(1.0 + gain / 100.0),
                score: Some(gain),
                ..Score::default()
            },
            Score {
                weight: Some(1.0 + gain / 200.0),
                score: Some(gain / 2.0),
                ..Score::default()
            },
        ]
    }

    // Audit: a slider dragged across frames asked PoB to score every row
    // on every frame, and wrote the config on every frame.
    #[test]
    fn a_dragged_weight_asks_once_when_let_go() {
        let mut t = scored(&["Helmet"]);
        for _ in 0..5 {
            t.weights[0].weight -= 0.01;
            t.options_changed(true, true, true);
        }
        assert!(t.take_asks().is_empty(), "nothing while held");
        assert!(t.take_uses().is_empty(), "nothing kept while held");
        t.options_changed(false, false, false);
        assert_eq!(t.take_asks().len(), 1, "one scoring once let go");
        assert_eq!(t.take_uses().len(), 1, "kept once");
    }

    // Audit: a row still being scored wasn't scored again for new weights,
    // and the old weights' answer was shown as if current.
    #[test]
    fn only_the_newest_scoring_is_shown() {
        let mut t = scored(&["Helmet"]);
        t.options_changed(true, false, false);
        let asks = t.take_asks();
        let (old, TraderAsk::Score { .. }) = &asks[0] else {
            panic!("scored again");
        };
        // The weights change again before the first answer.
        t.options_changed(true, false, false);
        let asks = t.take_asks();
        let (new, TraderAsk::Score { .. }) = &asks[0] else {
            panic!("a row being scored is scored again for the new weights");
        };
        t.answered(*old, Ok(TraderAnswer::Scores(score_of(1.0))));
        assert_eq!(t.rows[0].step, Step::Scoring, "the stale answer is dropped");
        t.answered(*new, Ok(TraderAnswer::Scores(score_of(9.0))));
        assert_eq!(t.rows[0].step, Step::Done);
        assert_eq!(t.state()["rows"][0]["found"][0]["score"], 9.0);
    }

    // Audit: listings survived switching to another build, and a pick
    // could be put into the new build.
    #[test]
    fn another_build_clears_what_was_found_for_the_old_one() {
        let mut t = scored(&["Helmet"]);
        t.find_best("Helmet");
        let stale = t.take_asks()[0].0;
        t.build_changed(false);
        assert_eq!(t.rows[0].found.len(), 2, "the same build saved keeps them");
        t.build_changed(true);
        assert!(
            t.rows.is_empty(),
            "another build's slots come with its facts"
        );
        assert!(!t.answered(stale, Ok(TraderAnswer::Query(json!({})))));
        // The new build's facts are asked for afresh.
        assert!(matches!(t.take_asks()[..], [(_, TraderAsk::Info { .. })]));
    }

    /// The weapon set and rotation picked are the old build's: another
    /// character starts on its own.
    #[test]
    fn another_build_starts_on_its_own_weapon_set_and_rotation() {
        let mut t = scored(&["Helmet"]);
        t.open = true;
        t.pick_weapon_set(2);
        t.rotation = Some("Bossing".into());
        t.take_asks();
        t.build_changed(false);
        assert_eq!(t.weapon_set, Some(2), "the same build saved keeps them");
        assert!(t.rotation.is_some());
        t.take_asks();
        t.build_changed(true);
        assert!(matches!(
            t.take_asks()[..],
            [(_, TraderAsk::Info { weapon_set: None })]
        ));
        assert_eq!(t.rotation, None);
    }

    /// Weapon set II picked (Ches, 2026-12-21: a build with other weapons
    /// on each set): what was found in set I goes, set II's slots are
    /// asked for, and the searches and scores after go in set II.
    #[test]
    fn another_weapon_set_asks_its_slots_and_searches_in_it() {
        let mut t = scored(&["Weapon 1", "Helmet"]);
        t.pick_weapon_set(2);
        assert!(t.rows.is_empty(), "set I's results and weapon rows go");
        let [
            (
                info_id,
                TraderAsk::Info {
                    weapon_set: Some(2),
                },
            ),
        ] = t.take_asks()[..]
        else {
            panic!("set II's slots asked for");
        };
        t.answered(info_id, Ok(info(&["Weapon 1 Swap", "Helmet"])));
        assert_eq!(t.rows[0].slot, "Weapon 1 Swap");
        t.find_best("Helmet");
        let asks = t.take_asks();
        let (_, TraderAsk::Query { options, .. }) = &asks[0] else {
            panic!("PoB's search");
        };
        assert_eq!(options.weapon_set, Some(2));
        assert_eq!(options.query_request("Helmet")["weapon_set"], 2);
        // The same set again changes nothing.
        t.pick_weapon_set(2);
        assert!(t.take_asks().is_empty());
    }

    /// The rotation picked beside "Skill rotation DPS" goes with the
    /// searches, and picking another scores what was found again.
    #[test]
    fn the_picked_rotation_goes_with_the_search_and_rescores() {
        let mut t = scored(&["Helmet"]);
        t.rotation = Some("Bossing".into());
        t.options_changed(true, false, false);
        let asks = t.take_asks();
        let (_, TraderAsk::Score { options, .. }) = &asks[0] else {
            panic!("scored again for the other rotation: {asks:?}");
        };
        assert_eq!(options.rotation.as_deref(), Some("Bossing"));
    }

    /// Audit (2026-12-26): the least value of a "Must have" mod was shown
    /// from the number read so far, so "1." became "1" as it was typed and
    /// "1.5" ended as 15 (and "-5" as 5).
    #[test]
    fn a_least_value_can_be_typed_with_decimals() {
        for (typed, wanted) in [("1.5", 1.5), ("-5", -5.0), ("0.25", 0.25)] {
            let mut t = rares_only();
            t.required = vec![Required {
                id: "explicit.stat_1".into(),
                text: "#% of Physical Damage Leeched as Life".into(),
                min: None,
            }];
            let ctx = egui::Context::default();
            // Tab goes to the first box there is: the least value's.
            let tab = egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let keys = typed.chars().map(|c| Some(egui::Event::Text(c.into())));
            for event in [None, Some(tab), None].into_iter().chain(keys) {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700.0, 500.0),
                    )),
                    events: event.into_iter().collect(),
                    ..Default::default()
                };
                // (egui panics over font textures dropped unpainted.)
                let mut out = ctx.run_ui(input, |ui| required(ui, &mut t));
                out.textures_delta.clear();
            }
            assert_eq!(t.required[0].min, Some(wanted), "typed {typed}");
        }
    }

    /// Audit (2026-12-26): "Put in build" scores every row again (what's
    /// worn changed), and that threw away the listings picked by hand in
    /// the other rows: the next "Put in build" then put in another item
    /// than the one picked. Other weights still pick the best afresh.
    #[test]
    fn putting_an_item_in_keeps_the_other_picks() {
        let mut t = scored(&["Helmet", "Ring 1"]);
        let answer = |t: &mut Trader| {
            for (id, ask) in t.take_asks() {
                let answer = match ask {
                    TraderAsk::Score { .. } => TraderAnswer::Scores(score_of(9.0)),
                    TraderAsk::Info { .. } => info(&["Helmet", "Ring 1"]),
                    TraderAsk::Equip { .. } => TraderAnswer::Equipped {
                        backup: "b.xml".into(),
                    },
                    other => panic!("{other:?}"),
                };
                t.answered(id, Ok(answer));
            }
        };
        // Listings of its own: with the first row's, the best would be
        // left alone as taken there, and the pick kept by chance.
        for (f, id) in t.rows[1].found.iter_mut().zip(["c", "d"]) {
            f.result.id = id.into();
        }
        // The second listing, not the best.
        t.rows[0].picked = Some(0);
        t.rows[1].picked = Some(1);
        t.equip("Helmet");
        answer(&mut t); // put in: scored again
        answer(&mut t);
        assert_eq!(t.rows[1].step, Step::Done);
        assert_eq!(t.rows[0].picked, Some(0), "the one just put in");
        assert_eq!(t.rows[1].picked, Some(1), "picked by hand");
        t.rows[0].picked = Some(1);
        t.options_changed(true, false, false);
        answer(&mut t);
        assert_eq!(t.rows[0].picked, Some(0), "other weights: the best again");
    }

    // Audit: a double-click on "Put in build" put the item in twice.
    #[test]
    fn put_in_build_goes_once_at_a_time() {
        let mut t = scored(&["Helmet"]);
        t.rows[0].picked = Some(0);
        t.equip("Helmet");
        t.equip("Helmet");
        let asks = t.take_asks();
        assert_eq!(asks.len(), 1, "{asks:?}");
        assert!(matches!(asks[0].1, TraderAsk::Equip { .. }));
    }

    #[test]
    fn find_best_goes_pob_then_the_site_then_pob_again() {
        let mut t = rares_only();
        t.open = true;
        t.refresh();
        let [(info_id, TraderAsk::Info { .. })] = t.take_asks()[..] else {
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
        assert_eq!(searches[0].want, trader::DEFAULT_LISTINGS);
        t.found(searches[0].id, Ok(found(&["a", "b"])));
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
        let mut t = rares_only();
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
    fn open_asks_for_that_listing_s_page_once_and_says_if_it_failed() {
        let mut t = rares_only();
        t.refresh();
        let id = t.take_asks()[0].0;
        t.answered(id, Ok(info(&["Helmet"])));
        t.rows[0].found = vec![Found::new(result("a")), Found::new(result("b"))];
        t.open_listing("Helmet", 1);
        t.open_listing("Helmet", 1);
        let uses = t.take_uses();
        assert_eq!(uses.len(), 1, "one search while one is out");
        let TraderUse::OpenListing { slot, listing } = &uses[0] else {
            panic!("the listing's page");
        };
        assert_eq!((slot.as_str(), listing.id.as_str()), ("Helmet", "b"));
        assert_eq!(t.state()["rows"][0]["opening"], true);
        assert_eq!(t.listing_page("Helmet", Err("rate limited".into())), None);
        assert_eq!(t.state()["rows"][0]["open_failed"], "rate limited");
        t.open_listing("Helmet", 0);
        assert_eq!(t.state()["rows"][0]["open_failed"], json!(null));
        assert_eq!(
            t.listing_page("Helmet", Ok("https://x/y".into())),
            Some("https://x/y".into())
        );
        assert_eq!(t.state()["rows"][0]["opening"], false);
    }

    #[test]
    fn marks_come_off_a_pob_line() {
        assert_eq!(
            strip_marks("{enchant}{rune}10% increased Armour"),
            "10% increased Armour"
        );
        assert_eq!(strip_marks("+80 to maximum Life"), "+80 to maximum Life");
    }

    /// Ches (2026-12-22): "Most to pay" in exalted, chaos or divines. A
    /// worth in chaos or divines goes to PoB as typed, with no currency
    /// option (so listings in any currency count), and the search carries
    /// the currency for the app to convert to exalted; the site's own
    /// "listings only" filters go as its option and need no converting.
    #[test]
    fn the_most_to_pay_can_be_in_chaos_or_divines() {
        let mut t = rares_only();
        t.max_price = "2".into();
        let pick = |t: &mut Trader, label: &str| {
            t.max_price_type = PRICE_TYPES.iter().position(|p| p.label == label).unwrap();
        };
        pick(&mut t, "divine");
        let o = t.options();
        assert_eq!(o.max_price, Some(2.0));
        assert_eq!(o.max_price_type, None);
        assert_eq!(t.price_in(&o).as_deref(), Some("divine"));
        pick(&mut t, "chaos");
        assert_eq!(t.price_in(&t.options()).as_deref(), Some("chaos"));
        // Exalted is what the site reads already.
        pick(&mut t, "exalted");
        assert_eq!(t.price_in(&t.options()), None);
        // The site's filter: its option, no converting.
        pick(&mut t, "divine listings only");
        let o = t.options();
        assert_eq!(o.max_price_type.as_deref(), Some("divine"));
        assert_eq!(t.price_in(&o), None);
        // No limit typed: nothing to convert.
        pick(&mut t, "divine");
        t.max_price.clear();
        assert_eq!(t.price_in(&t.options()), None);
    }
}
