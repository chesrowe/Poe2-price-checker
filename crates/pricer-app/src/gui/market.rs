//! "Market at a glance", opened from the menu button (`menu.rs`): the
//! rates between divine, exalted and chaos, and a tab for each poe.ninja
//! exchange category, dearest first.
//!
//! The last tab, "Recent checks", lists what was priced lately (kept in
//! `history.json`), each with a button to check it again.
//!
//! A tab is fetched when first shown and again when its answer is an hour
//! old (poe.ninja's answers are kept an hour anyway), so browsing the tabs
//! costs one request each at most.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::alerts::{Baselines, Move};
use pricer_core::history::{Entry, History, ago};
use pricer_core::kalguuran;
use pricer_core::market::{self, KeyRates, Row, TABS, Tab};
use pricer_core::price::{Money, age_text};
use pricer_core::runeshape;
use pricer_core::waystone::Mark;
use pricer_net::pricer::MarketQuote;

use super::flips::FlipsTab;
use super::panel::{BAD, MUTED, PRICE, RISING, chart, money};
use super::shop::ShopTab;
use super::stash_search::StashTab;
use super::textures::Icons;

/// The width of a recent check's name.
const TITLE_WIDTH: f32 = 190.0;

/// The Recent checks tab's index (after the poe.ninja tabs).
pub const RECENT: usize = TABS.len();

/// The Favourites tab's index.
pub const FAVOURITES: usize = TABS.len() + 1;
/// The Live alerts tab's index.
pub const LIVE: usize = TABS.len() + 2;
/// The My shop tab's index: the user's own listings (`super::shop`).
pub const SHOP: usize = TABS.len() + 3;
/// The Stash search tab's index: text for the game's own search box.
pub const STASH: usize = TABS.len() + 4;
/// The Flips tab's index: what to buy and sell on (`super::flips`).
pub const FLIPS: usize = TABS.len() + 5;
/// How many new listings an alert keeps.
const HITS_KEPT: usize = 30;

/// A live search alert: a trade search the site tells about new listings.
pub struct LiveAlert {
    pub id: u64,
    /// The item searched for, as the panel titled it.
    pub title: String,
    pub search_id: String,
    /// The search on the trade site.
    pub url: String,
    pub state: LiveState,
    /// The newest listings first.
    pub hits: Vec<Hit>,
    /// Listings not yet seen in the Live tab.
    pub unseen: usize,
    /// New listings that couldn't be fetched, and the last reason.
    pub missed: usize,
    pub missed_why: Option<String>,
    /// Which run of its socket is current: each start or stop moves it on,
    /// so news a stopped or replaced run had already sent is dropped.
    run: u64,
}

pub enum LiveState {
    Connecting,
    Live,
    /// Closed (`None`) or failed; not reopened by itself.
    Ended(Option<String>),
}

/// A new listing a live alert found.
pub struct Hit {
    pub title: String,
    pub price: Option<Money>,
    pub seller: String,
    pub at: Instant,
}

impl LiveAlert {
    pub fn new(id: u64, title: String, search_id: String, url: String) -> Self {
        Self {
            id,
            title,
            search_id,
            url,
            state: LiveState::Connecting,
            hits: Vec::new(),
            unseen: 0,
            missed: 0,
            missed_why: None,
            run: 0,
        }
    }

    /// A new run of its socket begins: the run to start it with. What the
    /// last run couldn't fetch is forgotten (its listings stay).
    pub fn begin(&mut self) -> u64 {
        self.run += 1;
        self.state = LiveState::Connecting;
        self.missed = 0;
        self.missed_why = None;
        self.run
    }

    /// Its socket is stopped (`why`: shown, when not the user's Stop); what
    /// that run still had on its way is dropped.
    pub fn stop(&mut self, why: Option<String>) {
        self.run += 1;
        self.state = LiveState::Ended(why);
    }

    /// Whether its socket is open or opening.
    pub fn running(&self) -> bool {
        !matches!(self.state, LiveState::Ended(_))
    }

    /// What run `run` of its socket said (ignored from a run since stopped).
    pub fn heard(&mut self, run: u64, event: pricer_net::live::Event) {
        use pricer_net::live::Event;
        if run != self.run {
            return;
        }
        match event {
            Event::Live => self.state = LiveState::Live,
            Event::Found(found) => {
                // Listings came: the socket is live, whether or not the site
                // said so first.
                if matches!(self.state, LiveState::Connecting) {
                    self.state = LiveState::Live;
                }
                for r in found {
                    let price = r.listing.price.as_ref().map(|p| Money {
                        amount: p.amount,
                        currency: p.currency.clone(),
                    });
                    self.hits.insert(
                        0,
                        Hit {
                            title: r.item.details().title,
                            price,
                            seller: r.listing.account.name.clone(),
                            at: Instant::now(),
                        },
                    );
                    self.unseen += 1;
                }
                self.hits.truncate(HITS_KEPT);
            }
            Event::FetchFailed { listings, error } => {
                tracing::warn!(%error, listings, alert = self.id, "a live alert's listings couldn't be fetched");
                self.missed += listings;
                self.unseen += listings;
                self.missed_why = Some(error);
            }
            Event::Ended(why) => self.state = LiveState::Ended(why),
        }
    }
}

/// What the window was used for, for the app to act on.
pub enum MarketUse {
    /// Price this item text again (Recent checks).
    CheckAgain(String),
    /// Forget every recent check.
    Clear,
    /// Star or unstar a row (`market::favourite_key`).
    ToggleFavourite(String),
    /// The price moves listed have been seen.
    Seen,
    /// Stop, reopen or remove a live alert.
    StopLive(u64),
    RestartLive(u64),
    RemoveLive(u64),
    /// Open this in the browser.
    Open(String),
    /// Show this account's shop (empty: the one signed in).
    ShopAccount(String),
    /// Put this search on the clipboard, for the game's search box.
    CopySearch(String),
    /// Mark a waystone mod to avoid, to want, or neither.
    MarkWaystone(String, Option<Mark>),
    /// Open the Settings (the gear in the Market window's title bar).
    Settings,
}

/// A tab's answer is asked for again once this old.
const STALE: Duration = Duration::from_secs(3600);
/// A tab that couldn't be fetched is asked for again after this: soon
/// enough that one failure (the network not up after sleep) doesn't end its
/// alerts, seldom enough to stay gentle with a poe.ninja that is down.
const RETRY: Duration = Duration::from_secs(15 * 60);
const ICON: f32 = 22.0;

/// A tab's board, as far as it got. A board once got is kept while it is
/// refreshed and after a refresh fails, so its favourites' rows (and price
/// moves) don't vanish meanwhile.
pub enum Loaded {
    Asking,
    Got {
        quote: Box<MarketQuote>,
        at: Instant,
        /// A refresh is on its way.
        asking: bool,
        /// The last refresh failed: why, and when.
        failed: Option<(String, Instant)>,
    },
    /// Never got: the first ask failed.
    Failed {
        error: String,
        at: Instant,
    },
}

pub struct Market {
    /// The window is up.
    pub open: bool,
    /// The tab shown: an index into [`TABS`], [`RECENT`] or [`FAVOURITES`].
    pub tab: usize,
    /// The starred rows (the config's `market_favourites`), kept in step by
    /// the app.
    pub favourites: Vec<String>,
    /// Flag favourites that moved this many percent (0: off), from the
    /// config, kept in step by the app.
    pub alert_pct: u32,
    /// Each favourite's price when last seen, and the moves since.
    pub baselines: Baselines,
    pub moves: Vec<Move>,
    /// The baselines changed and want saving.
    pub baselines_changed: bool,
    /// The live search alerts.
    pub live: Vec<LiveAlert>,
    /// The converter: this many of `convert_from` in `convert_to` (ids).
    pub convert_amount: f64,
    pub convert_from: String,
    pub convert_to: String,
    /// The My shop tab.
    pub shop: ShopTab,
    /// The Stash search tab.
    pub stash: StashTab,
    /// The Flips tab.
    pub flips: FlipsTab,
    /// The recent checks, for the Recent tab.
    pub history: History,
    /// The Runeshape Rewards tab: only this kind of reward
    /// (`runeshape::SECTIONS`), or all of them, dearest first.
    pub reward_kind: Option<&'static str>,
    /// Only rows whose name holds this.
    pub filter: String,
    pub boards: HashMap<&'static str, Loaded>,
    /// The settings `boards` were asked with: another league or display
    /// currency drops them (see [`Market::use_settings`]).
    pub boards_for: BoardsFor,
}

/// The settings a board depends on: the league it is of, and the currency
/// its prices are shown in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoardsFor {
    pub league: String,
    pub display: String,
}

impl BoardsFor {
    pub fn of(config: &pricer_core::Config) -> Self {
        Self {
            league: config.league.clone(),
            display: config.display_currency.clone(),
        }
    }
}

impl Market {
    pub fn new(shop: ShopTab, stash: StashTab, flips: FlipsTab) -> Self {
        Self {
            shop,
            stash,
            flips,
            open: false,
            tab: 0,
            favourites: Vec::new(),
            alert_pct: 0,
            baselines: Baselines::default(),
            moves: Vec::new(),
            baselines_changed: false,
            live: Vec::new(),
            boards_for: BoardsFor::default(),
            convert_amount: 1.0,
            convert_from: "divine".to_owned(),
            convert_to: "exalted".to_owned(),
            history: History::default(),
            reward_kind: None,
            filter: String::new(),
            boards: HashMap::new(),
        }
    }

    /// Text in the search box: every tab's rows are searched, not the
    /// shown tab's alone.
    pub fn searching(&self) -> bool {
        !self.filter.trim().is_empty()
    }

    /// Shows tab `tab` (an index into [`TABS`], [`RECENT`], [`FAVOURITES`]
    /// or [`LIVE`]), leaving a search: the tab is what's shown, not the
    /// search's results.
    pub fn show_tab(&mut self, tab: usize) {
        self.tab = tab;
        self.filter.clear();
    }

    /// Boards for these settings from now on: another league or display
    /// currency drops the boards loaded (they are asked for again), so the
    /// tabs never show the old league's prices and the price-move alerts
    /// never set one league's price against another's.
    pub fn use_settings(&mut self, settings: BoardsFor) {
        if self.boards_for == settings {
            return;
        }
        self.boards_for = settings;
        self.boards.clear();
        self.recheck();
    }

    /// The worker's pricer was made again (Settings saved, a config step,
    /// Reload data): a tab that failed, for want of one (no contact email
    /// yet) or with the old one, is asked for again at once rather than
    /// after [`RETRY`]. Loaded boards stay.
    pub fn pricer_rebuilt(&mut self) {
        self.boards
            .retain(|_, b| !matches!(b, Loaded::Failed { .. }));
        for board in self.boards.values_mut() {
            if let Loaded::Got { failed, .. } = board {
                *failed = None;
            }
        }
    }

    /// The tabs whose last answer was an error, with it (the harness's
    /// state).
    pub fn board_errors(&self) -> std::collections::BTreeMap<&'static str, &str> {
        self.boards
            .iter()
            .filter_map(|(kind, b)| match b {
                Loaded::Failed { error, .. }
                | Loaded::Got {
                    failed: Some((error, _)),
                    ..
                } => Some((*kind, error.as_str())),
                _ => None,
            })
            .collect()
    }

    /// A tab's answer, made with the settings `made_for` (`None`: no pricer
    /// was ready): dropped if those are no longer the settings in use.
    pub fn answered_for(
        &mut self,
        tab: &'static Tab,
        made_for: Option<BoardsFor>,
        result: Result<Box<MarketQuote>, String>,
    ) {
        if made_for.is_some_and(|f| f != self.boards_for) {
            return;
        }
        self.answered(tab, result);
    }

    pub fn answered(&mut self, tab: &'static Tab, result: Result<Box<MarketQuote>, String>) {
        let now = Instant::now();
        match (result, self.boards.get_mut(tab.kind)) {
            (Ok(quote), _) => {
                self.boards.insert(
                    tab.kind,
                    Loaded::Got {
                        quote,
                        at: now,
                        asking: false,
                        failed: None,
                    },
                );
            }
            (Err(error), Some(Loaded::Got { asking, failed, .. })) => {
                *asking = false;
                *failed = Some((error, now));
            }
            (Err(error), _) => {
                self.boards
                    .insert(tab.kind, Loaded::Failed { error, at: now });
            }
        }
        self.recheck();
    }

    /// The favourites on the loaded boards, with their keys.
    fn favourite_rows<'a>(
        boards: &'a HashMap<&'static str, Loaded>,
        favourites: &[String],
    ) -> Vec<(String, &'a Row)> {
        favourites
            .iter()
            .filter_map(|key| {
                let (tab, id) = market::favourite(key)?;
                match boards.get(tab.kind)? {
                    Loaded::Got { quote, .. } => quote
                        .board
                        .rows
                        .iter()
                        .find(|r| r.id == id)
                        .map(|r| (key.clone(), r)),
                    _ => None,
                }
            })
            .collect()
    }

    /// Works out the price moves again (a board came, the favourites or the
    /// threshold changed).
    pub fn recheck(&mut self) {
        self.baselines.keep_only(&self.favourites);
        let rows = Self::favourite_rows(&self.boards, &self.favourites);
        // The league the boards are of (all are asked of the same one).
        let league = self
            .boards
            .values()
            .find_map(|b| match b {
                Loaded::Got { quote, .. } => Some(quote.league.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let (moves, added) = self.baselines.moves(&rows, self.alert_pct, &league);
        self.moves = moves;
        self.baselines_changed |= added;
    }

    /// The moves listed are seen: today's prices become their baselines.
    pub fn seen(&mut self) {
        let keys: Vec<String> = self.moves.iter().map(|m| m.key.clone()).collect();
        let rows = Self::favourite_rows(&self.boards, &self.favourites);
        self.baselines.seen(&rows, &keys);
        self.baselines_changed = true;
        self.recheck();
    }

    /// "Try again" on a tab whose refresh failed: it is due at once. (A
    /// refresh only starts once the board is an hour old, so without the
    /// failure the board is stale again.)
    pub fn retry(&mut self, kind: &str) {
        if let Some(Loaded::Got { failed, .. }) = self.boards.get_mut(kind) {
            *failed = None;
        }
    }

    /// The tab to fetch now, if the one shown has no answer or a stale one
    /// (marked as asked for).
    pub fn wanted(&mut self) -> Option<&'static Tab> {
        self.wanted_at(Instant::now())
    }

    /// [`Market::wanted`] as of `now`.
    fn wanted_at(&mut self, now: Instant) -> Option<&'static Tab> {
        let due = |tab: &Tab| match self.boards.get(tab.kind) {
            None => true,
            Some(Loaded::Got { asking: true, .. } | Loaded::Asking) => false,
            Some(Loaded::Got {
                failed: Some((_, failed)),
                ..
            }) => now.saturating_duration_since(*failed) > RETRY,
            Some(Loaded::Got { at, .. }) => now.saturating_duration_since(*at) > STALE,
            Some(Loaded::Failed { at, .. }) => now.saturating_duration_since(*at) > RETRY,
        };
        let favourite_due = || self.favourite_tabs().into_iter().find(|t| due(t));
        // The tab shown (favourites: their tabs, one at a time); else, with
        // alerts on, a favourite's tab that is an hour old, window open or
        // not.
        let shown = if !self.open {
            None
        } else if self.searching() {
            // A search covers every tab: the shown one first, then the rest
            // in order, one at a time.
            TABS.get(self.tab)
                .filter(|t| due(t))
                .or_else(|| TABS.iter().find(|t| due(t)))
        } else if self.tab == FAVOURITES {
            favourite_due()
        } else {
            TABS.get(self.tab).filter(|t| due(t))
        };
        let tab = shown.or_else(|| (self.alert_pct > 0).then(favourite_due).flatten())?;
        match self.boards.get_mut(tab.kind) {
            Some(Loaded::Got { asking, .. }) => *asking = true,
            _ => {
                self.boards.insert(tab.kind, Loaded::Asking);
            }
        }
        Some(tab)
    }

    /// Whether the Kalguuran gems are in use: their tab is shown, or one is
    /// a favourite (another reward starred there needs no trade search). (A search over every tab isn't a reason to start pricing
    /// them on the trade site.)
    pub fn uses_gems(&self) -> bool {
        let gems = |tab: &Tab| tab.kind == kalguuran::KIND;
        let starred = |key: &String| {
            market::favourite(key).is_some_and(|(tab, id)| gems(tab) && kalguuran::is_gem_id(id))
        };
        self.shows_gems() || self.favourites.iter().any(starred)
    }

    /// Whether the Kalguuran gems' tab is on screen.
    pub fn shows_gems(&self) -> bool {
        self.open
            && !self.searching()
            && TABS
                .get(self.tab)
                .is_some_and(|t| t.kind == kalguuran::KIND)
    }

    /// Whether the My shop tab is on screen.
    pub fn shows_shop(&self) -> bool {
        self.open && !self.searching() && self.tab == SHOP
    }

    /// Whether the Flips tab is on screen.
    pub fn shows_flips(&self) -> bool {
        self.open && !self.searching() && self.tab == FLIPS
    }

    /// Whether the Kalguuran gems' tab has an answer that a newly found
    /// price should replace. While one is on its way it may have missed the
    /// price, so the caller waits.
    pub fn can_remake_gems(&self) -> bool {
        matches!(
            self.boards.get(kalguuran::KIND),
            Some(Loaded::Got { asking: false, .. })
        )
    }

    /// The tabs the favourites are on, once each.
    fn favourite_tabs(&self) -> Vec<&'static Tab> {
        let mut tabs: Vec<&'static Tab> = Vec::new();
        for (tab, _) in self.favourites.iter().filter_map(|k| market::favourite(k)) {
            if !tabs.contains(&tab) {
                tabs.push(tab);
            }
        }
        tabs
    }

    /// A row on any loaded board, by id: what the converter offers.
    fn rows(&self) -> Vec<&Row> {
        let mut rows: Vec<&Row> = Vec::new();
        for tab in TABS {
            if let Some(Loaded::Got { quote, .. }) = self.boards.get(tab.kind) {
                for r in &quote.board.rows {
                    // A Runeshape reward is another tab's item, or a stack
                    // of it: not a thing of its own to convert.
                    if r.base.is_none() && r.divines.is_some() && !rows.iter().any(|o| o.id == r.id)
                    {
                        rows.push(r);
                    }
                }
            }
        }
        rows
    }

    /// The rates between the main currencies, from any tab's answer.
    fn key_rates(&self) -> Option<KeyRates> {
        self.boards.values().find_map(|l| match l {
            Loaded::Got { quote, .. } => quote.key_rates,
            _ => None,
        })
    }

    /// Whether what's shown has its answers (or failed): for `preview`
    /// and the harness's "ready". A board being asked for again (stale)
    /// isn't settled, and a search covers every tab (it asks them all).
    /// Audit: both counted as settled, so a harness "ready" passed while
    /// the rows were still coming and the checks after it read old ones.
    pub fn settled(&self) -> bool {
        let done = |tab: &Tab| {
            matches!(
                self.boards.get(tab.kind),
                Some(Loaded::Got { asking: false, .. } | Loaded::Failed { .. })
            )
        };
        if self.searching() {
            return TABS.iter().all(done);
        }
        if self.tab == FAVOURITES {
            return self.favourite_tabs().into_iter().all(done);
        }
        if self.tab == SHOP {
            return self.shop.settled();
        }
        if self.tab == STASH {
            return true;
        }
        if self.tab == FLIPS {
            return self.flips.settled();
        }
        if self.tab == LIVE {
            return self
                .live
                .iter()
                .all(|a| !a.hits.is_empty() || a.missed > 0 || !a.running());
        }
        TABS.get(self.tab).is_none_or(done)
    }
}

/// The Market window's title (found by it, to give it the exe's icon).
pub const WINDOW_TITLE: &str = "Market at a glance";

/// The market window, when open, at `at` (its top left in screen pixels;
/// the app puts it there exactly once it exists). Closing it sets `m.open`
/// false.
pub fn window(
    ctx: &egui::Context,
    at: (i32, i32),
    m: &mut Market,
    icons: &mut Icons,
    fold: &mut super::title_bar::Fold,
) -> Option<MarketUse> {
    // The builder takes points (scaled by the UI scale): near enough on a
    // monitor of another scale, and corrected in pixels when it is found.
    let ppp = ctx.pixels_per_point().max(0.1);
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        .with_position([at.0 as f32 / ppp, at.1 as f32 / ppp])
        .with_inner_size([540.0, 620.0])
        .with_min_inner_size(fold.least([360.0, 300.0]));
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("market"),
        builder,
        |ui, _class| {
            let bar = super::title_bar::show_with(ui, WINDOW_TITLE, true, fold);
            if bar.closed {
                m.open = false;
                return None;
            }
            if bar.folded {
                // The gear is on the folded bar too.
                return bar.settings.then_some(MarketUse::Settings);
            }
            let used = egui::CentralPanel::default()
                .show(ui, |ui| {
                    super::look::across(ui, |ui| contents(ui, m, icons, f32::INFINITY))
                })
                .inner;
            super::title_bar::resize_edges(ui);
            // The gear: the Settings, without leaving the game.
            if bar.settings {
                return Some(MarketUse::Settings);
            }
            used
        },
    )
}

/// The name of tab `tab`, as its button says.
fn tab_name(tab: usize) -> &'static str {
    match tab {
        RECENT => "Recent checks",
        FAVOURITES => "Favourites",
        LIVE => "Live",
        SHOP => "My shop",
        STASH => "Stash search",
        FLIPS => "Flips",
        i => TABS.get(i).map_or("Market at a glance", |t| t.label),
    }
}

/// The market's contents: in its window, or in the panel for `preview`.
/// The list is at most `height` tall (it fills its window otherwise).
pub fn contents(ui: &mut Ui, m: &mut Market, icons: &mut Icons, height: f32) -> Option<MarketUse> {
    let mut used = None;
    // Dressed as currency, in the game's look: its header bar names the tab.
    super::look::set_dress(ui.ctx(), None);
    if super::look::current(ui.ctx()).is_some() {
        let name = if m.searching() {
            "Search, every tab"
        } else {
            tab_name(m.tab)
        };
        super::look::heading(ui, name);
    }
    if !m.moves.is_empty() {
        used = moves(ui, &m.moves, m.alert_pct);
    }
    if let Some(k) = m.key_rates() {
        key_rates(ui, icons, &k);
        converter(ui, m, &k, icons);
        ui.add_space(4.0);
    }
    // While searching, no tab is picked: the results are every tab's.
    let searching = m.searching();
    let shown = m.tab;
    let picked = move |tab: usize| !searching && shown == tab;
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(picked(FAVOURITES), "Favourites")
            .on_hover_text("The rows you starred, from every tab")
            .clicked()
        {
            m.show_tab(FAVOURITES);
        }
        if ui
            .selectable_label(picked(SHOP), "My shop")
            .on_hover_text("What you have for sale, checked against today's prices")
            .clicked()
        {
            m.show_tab(SHOP);
        }
        if ui
            .selectable_label(picked(STASH), "Stash search")
            .on_hover_text(
                "Text for the game's search box: light up the waystones or gear you want",
            )
            .clicked()
        {
            m.show_tab(STASH);
        }
        // Counted as the live alerts are: found since the tab was looked at.
        let label = match m.flips.unseen() {
            0 => "Flips".to_owned(),
            n => format!("Flips ({n} new)"),
        };
        if ui
            .selectable_label(picked(FLIPS), label)
            .on_hover_text("Things for sale under their price, to buy and sell on")
            .clicked()
        {
            m.show_tab(FLIPS);
        }
        for (i, tab) in TABS.iter().enumerate() {
            if ui.selectable_label(picked(i), tab.label).clicked() {
                m.show_tab(i);
            }
        }
        if ui
            .selectable_label(picked(RECENT), "Recent checks")
            .clicked()
        {
            m.show_tab(RECENT);
        }
        if super::live_shown() {
            let unseen: usize = m.live.iter().map(|a| a.unseen).sum();
            let label = if unseen > 0 {
                format!("Live ({unseen} new)")
            } else {
                "Live".to_owned()
            };
            if ui.selectable_label(picked(LIVE), label).clicked() {
                m.show_tab(LIVE);
            }
        }
    });
    ui.add(
        egui::TextEdit::singleline(&mut m.filter)
            .hint_text("Search every tab by name")
            .desired_width(f32::INFINITY),
    );
    super::look::separator(ui);
    let filter = m.filter.trim().to_lowercase();
    if m.searching() {
        return search(ui, m, &filter, icons, height).or(used);
    }
    if m.tab == LIVE {
        for a in &mut m.live {
            a.unseen = 0;
        }
        return live(ui, &m.live, icons, height).or(used);
    }
    if m.tab == SHOP {
        return super::shop::contents(ui, &mut m.shop, icons, height).or(used);
    }
    if m.tab == STASH {
        return super::stash_search::contents(ui, &mut m.stash, height).or(used);
    }
    if m.tab == FLIPS {
        return super::flips::contents(ui, &mut m.flips, icons, height).or(used);
    }
    if m.tab == FAVOURITES {
        return favourites(ui, m, &filter, icons, height).or(used);
    }
    let Some(tab) = TABS.get(m.tab) else {
        return recent(ui, &m.history, &filter, height).or(used);
    };
    let mut retry = false;
    match m.boards.get(tab.kind) {
        None | Some(Loaded::Asking) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("Asking poe.ninja for {}...", tab.label));
            });
        }
        Some(Loaded::Failed { error, .. }) => {
            ui.label(RichText::new(error).color(BAD));
            if ui.button("Try again").clicked() {
                m.boards.remove(tab.kind);
            }
        }
        Some(Loaded::Got {
            quote,
            at,
            asking,
            failed,
        }) => {
            header(ui, quote, board_age(quote.age, *at, Instant::now()));
            if *asking {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("refreshing...").small().color(MUTED));
                });
            } else if let Some((error, _)) = failed {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Couldn't refresh ({error}); these are the last prices, \
                             asked for again later"
                        ))
                        .small()
                        .color(BAD),
                    );
                    retry = ui.small_button("Try again").clicked();
                });
            }
            // Some tabs come in sections (the uncut gems: spirit, skill,
            // support), each under its heading.
            let mut rows: Vec<(Option<&str>, &'static Tab, &Row)> =
                market::sectioned(tab, &quote.board.rows)
                    .into_iter()
                    .map(|(head, r)| (head, tab, r))
                    .collect();
            if quote.rewards.is_some() {
                reward_kinds(ui, &mut m.reward_kind);
                match m.reward_kind {
                    Some(kind) => rows.retain(|(head, ..)| *head == Some(kind)),
                    // One list, dearest first, with no headings: the page in
                    // the game mixes the kinds, and the first of its rewards
                    // met going down this list is the one to make.
                    None => rows = quote.board.rows.iter().map(|r| (None, tab, r)).collect(),
                }
            }
            used = board(ui, &rows, &filter, &m.favourites, icons, height).or(used);
        }
    }
    if retry {
        m.retry(tab.kind);
    }
    used
}

/// The Live tab: each alert with its state and newest listings.
fn live(ui: &mut Ui, alerts: &[LiveAlert], icons: &mut Icons, height: f32) -> Option<MarketUse> {
    let mut used = None;
    if alerts.is_empty() {
        ui.label(
            RichText::new(
                "No live alerts. After a trade search, press \"Live alert\" in the panel \
                 (it needs your POESESSID in Settings).",
            )
            .color(MUTED),
        );
        return None;
    }
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for a in alerts {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&a.title).strong());
                    let (state, color) = match &a.state {
                        LiveState::Connecting => ("connecting...".to_owned(), MUTED),
                        LiveState::Live => ("live".to_owned(), RISING),
                        LiveState::Ended(None) => ("stopped".to_owned(), MUTED),
                        LiveState::Ended(Some(why)) => (why.clone(), BAD),
                    };
                    ui.label(RichText::new(state).small().color(color));
                    match a.state {
                        LiveState::Ended(_) => {
                            if ui
                                .small_button("Reopen")
                                .on_hover_text("Open the live search again")
                                .clicked()
                            {
                                used = Some(MarketUse::RestartLive(a.id));
                            }
                            if ui.small_button("Remove").clicked() {
                                used = Some(MarketUse::RemoveLive(a.id));
                            }
                        }
                        _ => {
                            if ui.small_button("Stop").clicked() {
                                used = Some(MarketUse::StopLive(a.id));
                            }
                        }
                    }
                    if ui.small_button("Open on trade site").clicked() {
                        used = Some(MarketUse::Open(a.url.clone()));
                    }
                });
                if a.missed > 0 {
                    let why = a.missed_why.as_deref().unwrap_or("");
                    ui.label(
                        RichText::new(format!(
                            "{} new listing{} couldn't be fetched (last: {why}); \
                             \"Open on trade site\" shows them",
                            a.missed,
                            if a.missed == 1 { "" } else { "s" }
                        ))
                        .small()
                        .color(BAD),
                    );
                }
                if a.hits.is_empty() && a.missed == 0 {
                    ui.label(RichText::new("No new listings yet.").small().color(MUTED));
                }
                egui::Grid::new(("hits", a.id))
                    .num_columns(4)
                    .spacing([10.0, 3.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for h in &a.hits {
                            ui.label(RichText::new(age_text(h.at.elapsed())).small().color(MUTED));
                            match &h.price {
                                Some(p) => {
                                    money(ui, icons, p, PRICE, None);
                                }
                                None => {
                                    ui.label(RichText::new("no price").small().color(MUTED));
                                }
                            }
                            ui.label(&h.title);
                            ui.label(RichText::new(&h.seller).small().color(MUTED));
                            ui.end_row();
                        }
                    });
                super::look::separator(ui);
            }
        });
    used
}

/// "Price moves since you last looked": the favourites that moved, and
/// "Seen" to make today's prices the new baselines.
fn moves(ui: &mut Ui, moves: &[Move], pct: u32) -> Option<MarketUse> {
    let mut used = None;
    egui::Frame::new()
        .fill(Color32::from_rgb(34, 30, 20))
        .corner_radius(4.0)
        .inner_margin(6.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Price moves since you last looked")
                        .strong()
                        .color(PRICE),
                )
                .on_hover_text(format!(
                    "Favourites that moved {pct}% or more (alert_move_pct); \
                         refreshed hourly while the overlay runs"
                ));
                if ui
                    .small_button("Seen")
                    .on_hover_text("Clear these: today's prices become the new mark")
                    .clicked()
                {
                    used = Some(MarketUse::Seen);
                }
            });
            for m in moves {
                let color = if m.pct >= 0.0 { RISING } else { BAD };
                ui.label(RichText::new(m.text()).color(color));
            }
        });
    ui.add_space(4.0);
    used
}

/// The Favourites tab: the starred rows, from the boards of their tabs
/// (each fetched as the others are).
fn favourites(
    ui: &mut Ui,
    m: &Market,
    filter: &str,
    icons: &mut Icons,
    height: f32,
) -> Option<MarketUse> {
    if m.favourites.is_empty() {
        ui.label(RichText::new("Nothing starred yet: click a row's star on any tab.").color(MUTED));
        return None;
    }
    let mut rows: Vec<(Option<&str>, &'static Tab, &Row)> = Vec::new();
    let mut waiting = false;
    for (tab, id) in m.favourites.iter().filter_map(|k| market::favourite(k)) {
        match m.boards.get(tab.kind) {
            Some(Loaded::Got { quote, .. }) => {
                if let Some(r) = quote.board.rows.iter().find(|r| r.id == id) {
                    rows.push((None, tab, r));
                }
            }
            None | Some(Loaded::Asking) => waiting = true,
            Some(Loaded::Failed { .. }) => {}
        }
    }
    if waiting {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Asking poe.ninja...");
        });
    }
    board(ui, &rows, filter, &m.favourites, icons, height)
}

/// "Convert [1] [Divine Orb] = 908 [Exalted Orb]": any two items on the
/// loaded boards, or the main currencies.
fn converter(ui: &mut Ui, m: &mut Market, k: &KeyRates, icons: &mut Icons) {
    // The main currencies, from the key rates (a divine is 1).
    let mut options: Vec<(String, String, f64)> = vec![("divine".into(), "Divine Orb".into(), 1.0)];
    if let Some(de) = k.divine_in_exalted.filter(|v| *v > 0.0) {
        options.push(("exalted".into(), "Exalted Orb".into(), 1.0 / de));
    }
    if let Some(dc) = k.divine_in_chaos.filter(|v| *v > 0.0) {
        options.push(("chaos".into(), "Chaos Orb".into(), 1.0 / dc));
    }
    for r in m.rows() {
        if !options.iter().any(|(id, ..)| *id == r.id)
            && let Some(d) = r.divines
        {
            options.push((r.id.clone(), r.name.clone(), d));
        }
    }
    let worth = |id: &str| options.iter().find(|(o, ..)| o == id).map(|(_, _, d)| *d);
    let name = |id: &str| {
        options
            .iter()
            .find(|(o, ..)| o == id)
            .map_or(id.to_owned(), |(_, n, _)| n.clone())
    };
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::DragValue::new(&mut m.convert_amount)
                .range(0.0..=1_000_000.0)
                .speed(1.0),
        )
        .on_hover_text("Convert: this many of the first is worth the second");
        pick(ui, "convert-from", &mut m.convert_from, &options, &name);
        ui.label("=");
        let result = worth(&m.convert_from)
            .zip(worth(&m.convert_to))
            .and_then(|(from, to)| market::convert(m.convert_amount, from, to));
        let shown = Money {
            amount: result.unwrap_or(0.0),
            currency: m.convert_to.clone(),
        };
        match result {
            Some(_) if icons.get(ui.ctx(), &m.convert_to).is_some() => {
                money(ui, icons, &shown, PRICE, None);
            }
            Some(v) => {
                ui.label(RichText::new(pricer_core::price::amount_text(v)).color(PRICE));
            }
            None => {
                ui.label(RichText::new("?").color(MUTED));
            }
        }
        pick(ui, "convert-to", &mut m.convert_to, &options, &name);
        if ui
            .small_button("swap")
            .on_hover_text("Swap the two")
            .clicked()
        {
            std::mem::swap(&mut m.convert_from, &mut m.convert_to);
        }
    });
}

/// A gem's price this old says so: past a refresh, so it only shows on one
/// whose turn hasn't come.
const OLD_GEM_PRICE: Duration = kalguuran::REFRESH_IN_USE;

/// How long ago `at` (Unix seconds) was.
fn looked_up_age(at: u64) -> Duration {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .saturating_sub(Duration::from_secs(at))
}

/// A star button, drawn (the fonts have no star): filled when starred.
fn star(ui: &mut Ui, filled: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::click());
    let c = rect.center();
    let points: Vec<egui::Pos2> = (0..10)
        .map(|i| {
            let r = if i % 2 == 0 { 7.0 } else { 3.0 };
            let a = std::f32::consts::PI * (i as f32) / 5.0 - std::f32::consts::FRAC_PI_2;
            c + egui::vec2(a.cos(), a.sin()) * r
        })
        .collect();
    let color = if filled || response.hovered() {
        PRICE
    } else {
        MUTED
    };
    let fill = if filled { color } else { Color32::TRANSPARENT };
    ui.painter().add(egui::Shape::Path(egui::epaint::PathShape {
        points,
        closed: true,
        fill,
        stroke: egui::Stroke::new(1.0, color).into(),
    }));
    response
}

/// A drop-down of the converter's items.
fn pick(
    ui: &mut Ui,
    id: &str,
    chosen: &mut String,
    options: &[(String, String, f64)],
    name: &dyn Fn(&str) -> String,
) {
    // Searchable: the list holds every currency on the loaded boards
    // (dozens), the list Ches asked a search box for.
    let shown = name(chosen);
    super::dropdown::combo(
        ui,
        id,
        options.len(),
        |c| c.selected_text(shown).width(110.0).height(320.0),
        |ui, search| {
            for (option, label, _) in options {
                search.value(ui, chosen, option.clone(), label);
            }
        },
    );
}

/// The Recent checks tab: newest first, each with when, what and the price
/// found, and a button to check it again.
fn recent(ui: &mut Ui, history: &History, filter: &str, height: f32) -> Option<MarketUse> {
    let mut used = None;
    if history.entries.is_empty() {
        ui.label(RichText::new("Nothing checked yet.").color(MUTED));
        return None;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            used = recent_grid(ui, &matching_checks(history, filter), now);
        });
    ui.add_space(4.0);
    if ui
        .small_button("Clear")
        .on_hover_text("Forget the recent checks")
        .clicked()
    {
        used = Some(MarketUse::Clear);
    }
    used
}

/// The recent checks whose title holds `filter` (lower case; empty: all).
fn matching_checks<'a>(history: &'a History, filter: &str) -> Vec<&'a Entry> {
    history
        .entries
        .iter()
        .filter(|e| filter.is_empty() || e.title.to_lowercase().contains(filter))
        .collect()
}

/// The recent checks' rows: when, what, the price found, and "Check again"
/// (`now` in seconds since 1970).
fn recent_grid(ui: &mut Ui, entries: &[&Entry], now: u64) -> Option<MarketUse> {
    let mut used = None;
    egui::Grid::new("recent")
        .num_columns(4)
        .min_col_width(0.0)
        .spacing([10.0, 6.0])
        .striped(true)
        .show(ui, |ui| {
            for e in entries {
                ui.label(
                    RichText::new(ago(now.saturating_sub(e.at)))
                        .color(MUTED)
                        .small(),
                );
                // A fixed width: a long name is cut short (whole on hover).
                ui.scope(|ui| {
                    ui.set_width(TITLE_WIDTH);
                    ui.add(egui::Label::new(&e.title).truncate())
                        .on_hover_text(&e.title);
                });
                ui.label(RichText::new(e.found.text()).color(PRICE));
                if ui
                    .small_button("Check again")
                    .on_hover_text("Price it again now")
                    .clicked()
                {
                    used = Some(MarketUse::CheckAgain(e.text.clone()));
                }
                ui.end_row();
            }
        });
    used
}

/// The rows of every tab whose name holds `filter` (lower case), in the
/// tabs' order: what a search finds on the boards loaded.
fn search_rows<'a>(m: &'a Market, filter: &str) -> Vec<(Option<&'a str>, &'static Tab, &'a Row)> {
    let mut rows = Vec::new();
    for tab in TABS {
        if let Some(Loaded::Got { quote, .. }) = m.boards.get(tab.kind) {
            // Under the tab's section headings (the uncut gems' kinds).
            rows.extend(
                market::sectioned(tab, &quote.board.rows)
                    .into_iter()
                    // A reward that is one of another tab's item is found
                    // there; a stack ("10x Divine Orb") is only here.
                    .filter(|(_, r)| r.base.as_ref() != Some(&r.id))
                    .filter(|(_, r)| r.name.to_lowercase().contains(filter))
                    .map(|(head, r)| (head, tab, r)),
            );
        }
    }
    rows
}

/// A search: the matching rows of every tab (each named), then the
/// matching recent checks. Tabs not loaded yet are asked for, one at a
/// time (see [`Market::wanted`]).
fn search(
    ui: &mut Ui,
    m: &Market,
    filter: &str,
    icons: &mut Icons,
    height: f32,
) -> Option<MarketUse> {
    let mut used = None;
    let waiting = TABS
        .iter()
        .filter(|t| matches!(m.boards.get(t.kind), None | Some(Loaded::Asking)))
        .count();
    if waiting > 0 {
        ui.horizontal(|ui| {
            ui.spinner();
            let tabs = if waiting == 1 { "tab" } else { "tabs" };
            ui.label(
                RichText::new(format!("Asking poe.ninja for {waiting} more {tabs}..."))
                    .small()
                    .color(MUTED),
            );
        });
    }
    let rows = search_rows(m, filter);
    let checks = matching_checks(&m.history, filter);
    if rows.is_empty() && checks.is_empty() {
        if waiting == 0 {
            ui.label(RichText::new("Nothing on any tab holds that.").color(MUTED));
        }
        return None;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, height.is_finite()])
        .show(ui, |ui| {
            if !rows.is_empty() {
                let refs: Vec<_> = rows.iter().collect();
                used = board_grid(ui, &refs, true, &m.favourites, icons);
            }
            if !checks.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new("Recent checks").strong());
                if let Some(u) = recent_grid(ui, &checks, now) {
                    used = Some(u);
                }
            }
        });
    used
}

/// "1 divine = 49.8 exalted = 20.7 chaos · 1 exalted = 0.42 chaos", with icons.
fn key_rates(ui: &mut Ui, icons: &mut Icons, k: &KeyRates) {
    let one = |id: &str| Money {
        amount: 1.0,
        currency: id.to_owned(),
    };
    let of = |amount: f64, id: &str| Money {
        amount,
        currency: id.to_owned(),
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if let (Some(de), Some(dc)) = (k.divine_in_exalted, k.divine_in_chaos) {
            money(ui, icons, &one("divine"), PRICE, None);
            ui.label("=");
            money(ui, icons, &of(de, "exalted"), PRICE, None);
            ui.label("=");
            money(ui, icons, &of(dc, "chaos"), PRICE, None);
        }
        if let Some(ec) = k.exalted_in_chaos {
            ui.label(RichText::new(" · ").color(MUTED));
            money(ui, icons, &one("exalted"), PRICE, None);
            ui.label("=");
            money(ui, icons, &of(ec, "chaos"), PRICE, None);
        }
    });
}

/// "poe.ninja, league, age · price of one · 7 days".
/// How old a board is: poe.ninja's age for it when fetched (`fetched`),
/// plus the time since it came (`got`).
fn board_age(fetched: Duration, got: Instant, now: Instant) -> Duration {
    fetched + now.saturating_duration_since(got)
}

/// The board's source and `age`: poe.ninja's age for it when fetched, plus
/// the time since (a board is kept while it refreshes, and after a failed
/// refresh).
fn header(ui: &mut Ui, quote: &MarketQuote, age: Duration) {
    if let Some(rewards) = &quote.rewards {
        return rewards_header(ui, quote, rewards, age);
    }
    ui.label(
        RichText::new(format!(
            "poe.ninja, {}, {} · price of one · 7 days",
            quote.league,
            match age_text(age).as_str() {
                "now" => "just fetched".to_owned(),
                a => format!("{a} old"),
            }
        ))
        .small()
        .color(MUTED),
    );
}

/// The kinds of reward to pick from: all of them, or one.
fn reward_kinds(ui: &mut Ui, picked: &mut Option<&'static str>) {
    ui.horizontal_wrapped(|ui| {
        // "All rewards", not "All": the harness finds buttons by their text.
        ui.selectable_value(picked, None, "All rewards");
        for &kind in runeshape::SECTIONS {
            // The Market has Currency and Runes tabs too: say which these are.
            ui.selectable_value(picked, Some(kind), kind)
                .on_hover_text(format!("Only the rewards of this kind: {kind}"));
        }
    });
}

/// The Runeshape rewards' sources, and which have no price. poe.ninja
/// doesn't list most of the gems, so they are looked up on the trade site
/// one by one.
fn rewards_header(ui: &mut Ui, quote: &MarketQuote, rewards: &runeshape::Status, age: Duration) {
    let gems = &rewards.gems;
    let mut text = format!(
        "the game's Runeshape Combinations, priced by poe.ninja (gems: the trade site), {}",
        quote.league
    );
    if age >= Duration::from_secs(3600) {
        text += &format!(", up to {} old", age_text(age));
    }
    ui.label(RichText::new(text).small().color(MUTED))
        .on_hover_text(
            "A reward of several (\"3x Chaos Orb\") is priced whole. A gem is what the \
             cheapest instant buyout asks, at any gem level, \
             looked up again while you use this tab once three hours \
             old, the dearest first. Random uniques and random \
             currency aren't listed: they have no one price.",
        );
    if !rewards.unavailable.is_empty() {
        ui.label(
            RichText::new(format!(
                "Missing for now, poe.ninja didn't answer: {}",
                rewards.unavailable.join(", ")
            ))
            .small()
            .color(BAD),
        );
    }
    // Folded: at first it is every gem, which would push the prices away.
    let mut list = |id: &str, title: String, names: &[String]| {
        if names.is_empty() {
            return;
        }
        egui::CollapsingHeader::new(RichText::new(title).small().color(MUTED))
            .id_salt(id)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for name in names {
                        super::gem_icons::skill_label_small(ui, name, RichText::new(name).small());
                    }
                });
            });
    };
    list(
        "gems unpriced",
        format!(
            "{} gems still to price, about one a minute",
            gems.unpriced.len()
        ),
        &gems.unpriced,
    );
    list(
        "gems none listed",
        format!("{} gems with none on sale", gems.none_listed.len()),
        &gems.none_listed,
    );
    list(
        "rewards no price",
        format!("{} with no price on poe.ninja", rewards.no_price.len()),
        &rewards.no_price,
    );
}

/// Rows of a board (or the favourites), each with a star to toggle, and a
/// heading above each row whose section differs from the one before.
fn board(
    ui: &mut Ui,
    rows: &[(Option<&str>, &'static Tab, &Row)],
    filter: &str,
    favourites: &[String],
    icons: &mut Icons,
    height: f32,
) -> Option<MarketUse> {
    let mut used = None;
    let rows: Vec<_> = rows
        .iter()
        .filter(|(_, _, r)| filter.is_empty() || r.name.to_lowercase().contains(filter))
        .collect();
    if rows.is_empty() {
        ui.label(RichText::new("Nothing here.").color(MUTED));
        return None;
    }
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, height.is_finite()])
        .show(ui, |ui| {
            used = board_grid(ui, &rows, false, favourites, icons);
        });
    used
}

/// The rows' grid: star, icon, name, price, change, chart (and, with
/// `named`, the tab each is on), with a heading above each row whose
/// section differs from the one before.
fn board_grid(
    ui: &mut Ui,
    rows: &[&(Option<&str>, &'static Tab, &Row)],
    named: bool,
    favourites: &[String],
    icons: &mut Icons,
) -> Option<MarketUse> {
    let mut used = None;
    egui::Grid::new("market")
        .min_col_width(0.0)
        .num_columns(if named { 7 } else { 6 })
        .spacing([8.0, 4.0])
        .striped(true)
        .show(ui, |ui| {
            let mut section = None;
            for (head, tab, r) in rows {
                if head.is_some() && *head != section {
                    section = *head;
                    // In the name column, so the columns keep their widths.
                    ui.label("");
                    ui.label("");
                    ui.label(RichText::new(head.unwrap_or_default()).strong());
                    ui.end_row();
                }
                let key = market::favourite_key(tab, &r.id);
                let starred = favourites.contains(&key);
                let hint = if starred {
                    "Unstar"
                } else {
                    "Star: add to Favourites"
                };
                let star = star(ui, starred);
                let label = if starred { "Unstar" } else { "Star" };
                star.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
                if star.on_hover_text(hint).clicked() {
                    used = Some(MarketUse::ToggleFavourite(key));
                }
                let gem = tab.kind == kalguuran::KIND && r.base.is_none();
                match icons.get(ui.ctx(), r.base.as_ref().unwrap_or(&r.id)) {
                    // A gem's picture is the game's, by its name.
                    _ if gem => super::gem_icons::show(ui, &r.name, ICON),
                    Some(icon) => {
                        ui.add(egui::Image::new(&icon).fit_to_exact_size(egui::vec2(ICON, ICON)));
                    }
                    None => {
                        ui.allocate_exact_size(egui::vec2(ICON, ICON), egui::Sense::hover());
                    }
                }
                ui.label(&r.name);
                if named {
                    ui.label(RichText::new(tab.label).small().color(MUTED));
                }
                if r.thin {
                    let why = if gem {
                        "Few on sale, or the next one asks far more: the price may be off"
                    } else {
                        "Rarely traded lately on poe.ninja: the price may be off"
                    };
                    money(ui, icons, &r.price, MUTED, None).on_hover_text(why);
                } else {
                    money(ui, icons, &r.price, PRICE, None);
                }
                // Whole percents: under half a percent is no change.
                let change = r.change.map(f64::round);
                let color = match change {
                    Some(c) if c > 0.0 => RISING,
                    Some(c) if c < 0.0 => BAD,
                    _ => MUTED,
                };
                let text = match change {
                    None => String::new(),
                    Some(0.0) => "0%".to_owned(),
                    Some(c) => format!("{c:+}%"),
                };
                match r
                    .looked_up
                    .map(looked_up_age)
                    .filter(|a| *a >= OLD_GEM_PRICE)
                {
                    // The trade site gives gems no weekly change, so its
                    // place says how old the price is: it may have crashed.
                    Some(age) if change.is_none() => {
                        ui.label(
                            RichText::new(format!("{} old", age_text(age)))
                                .small()
                                .color(MUTED),
                        )
                        .on_hover_text(
                            "Looked up on the trade site then. While this tab is in use, \
                             old prices are looked up again, the dearest first.",
                        );
                    }
                    _ => {
                        ui.label(RichText::new(text).small().color(color));
                    }
                }
                match &r.sparkline {
                    Some(trend) => chart(ui, trend, egui::vec2(48.0, 14.0), color),
                    None => {
                        ui.label("");
                    }
                }
                ui.end_row();
            }
        });
    used
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A market whose My shop tab keeps nothing and asks for nothing.
    fn market() -> Market {
        let nowhere = std::path::Path::new("no-such");
        Market::new(
            ShopTab::new(nowhere, true, false),
            StashTab::new(nowhere, false),
            FlipsTab::new(nowhere, true, false),
        )
    }

    #[test]
    fn news_from_a_stopped_or_replaced_run_is_dropped() {
        use pricer_net::live::Event;
        let mut a = LiveAlert::new(1, "t".into(), "Q".into(), "u".into());
        let first = a.begin();
        a.heard(first, Event::Live);
        assert!(matches!(a.state, LiveState::Live));
        a.stop(None);
        // The socket's "live" was already on its way when Stop was pressed.
        a.heard(first, Event::Live);
        assert!(matches!(a.state, LiveState::Ended(None)), "stays stopped");
        assert!(!a.running());
        let second = a.begin();
        // The first run's end arrives after Reopen.
        a.heard(first, Event::Ended(Some("old".into())));
        assert!(a.running(), "the new run is still going");
        a.heard(second, Event::Live);
        assert!(matches!(a.state, LiveState::Live));
    }

    /// A fetched listing at `amount` exalted from `seller`.
    fn fetched(seller: &str, amount: f64) -> pricer_core::trade::FetchResult {
        serde_json::from_str(&format!(
            r#"{{"id":"x","listing":{{"indexed":"2026-12-12T10:00:00Z",
                "account":{{"name":"{seller}"}},
                "price":{{"type":"~price","amount":{amount},"currency":"exalted"}}}},
                "item":{{"name":"Doom Bite","typeLine":"Withered Wand"}}}}"#
        ))
        .unwrap()
    }

    #[test]
    fn new_listings_go_first_are_counted_and_only_the_latest_kept() {
        use pricer_net::live::Event;
        let mut a = LiveAlert::new(1, "t".into(), "Q".into(), "u".into());
        let run = a.begin();
        a.heard(run, Event::Live);
        a.heard(run, Event::Found(vec![fetched("Old#1", 5.0)]));
        a.heard(
            run,
            Event::Found(vec![fetched("New#1", 7.0), fetched("New#2", 8.0)]),
        );
        assert_eq!(a.unseen, 3);
        let sellers: Vec<&str> = a.hits.iter().map(|h| h.seller.as_str()).collect();
        assert_eq!(sellers, ["New#2", "New#1", "Old#1"], "newest first");
        assert_eq!(a.hits[0].title, "Doom Bite, Withered Wand");
        assert_eq!(a.hits[0].price.as_ref().map(|p| p.amount), Some(8.0));

        let many: Vec<_> = (0..HITS_KEPT + 5).map(|i| fetched("S", i as f64)).collect();
        a.heard(run, Event::Found(many));
        assert_eq!(a.hits.len(), HITS_KEPT, "only the latest are kept");
        assert_eq!(a.unseen, 3 + HITS_KEPT + 5, "but all are counted as news");

        // The socket closes by itself: ended, no reason.
        a.heard(run, Event::Ended(None));
        assert!(!a.running());
        assert!(matches!(a.state, LiveState::Ended(None)));
    }

    #[test]
    fn listings_make_an_alert_live_even_if_the_site_never_said_so() {
        use pricer_net::live::Event;
        let mut a = LiveAlert::new(1, "t".into(), "Q".into(), "u".into());
        let run = a.begin();
        assert!(matches!(a.state, LiveState::Connecting));
        a.heard(run, Event::Found(vec![fetched("S#1", 1.0)]));
        assert!(matches!(a.state, LiveState::Live));
        // An ended alert's late listings don't revive it.
        a.stop(None);
        a.heard(a.run, Event::Found(vec![fetched("S#2", 1.0)]));
        assert!(matches!(a.state, LiveState::Ended(None)));
    }

    #[test]
    fn a_board_asked_again_or_a_search_isnt_settled_yet() {
        let mut m = market();
        let ritual = market::tab("Ritual").unwrap();
        m.tab = TABS.iter().position(|t| t == ritual).unwrap();
        let got = |asking| Loaded::Got {
            quote: omen_board(1.0),
            at: Instant::now(),
            asking,
            failed: None,
        };
        m.boards.insert(ritual.kind, got(true));
        assert!(!m.settled(), "being asked for again");
        m.boards.insert(ritual.kind, got(false));
        assert!(m.settled());
        m.filter = "omen".into();
        assert!(!m.settled(), "a search waits for every tab");
    }

    #[test]
    fn the_live_tab_settles_once_each_alert_has_news_or_ended() {
        use pricer_net::live::Event;
        let mut m = market();
        m.tab = LIVE;
        assert!(m.settled(), "no alerts");
        let mut a = LiveAlert::new(1, "t".into(), "Q".into(), "u".into());
        let run = a.begin();
        m.live.push(a);
        assert!(!m.settled(), "connecting, nothing yet");
        m.live[0].heard(
            run,
            Event::FetchFailed {
                listings: 1,
                error: "rate limited".into(),
            },
        );
        assert!(m.settled(), "a missed listing is news too");
        let mut b = LiveAlert::new(2, "t".into(), "Q2".into(), "u".into());
        b.begin();
        b.stop(Some("refused".into()));
        m.live.push(b);
        assert!(m.settled(), "an ended alert is settled");
    }

    #[test]
    fn seen_makes_today_s_prices_the_marks() {
        let mut m = market();
        m.favourites = vec!["Ritual:omen-of-light".to_owned()];
        m.alert_pct = 15;
        m.baselines.league = "Standard".to_owned();
        m.baselines
            .seen
            .insert("Ritual:omen-of-light".to_owned(), divines(1.0));
        let tab = m.wanted().unwrap();
        m.answered(tab, Ok(omen_board(2.0)));
        assert_eq!(m.moves.len(), 1);
        m.baselines_changed = false;
        m.seen();
        assert!(m.moves.is_empty());
        assert_eq!(m.baselines.seen["Ritual:omen-of-light"], divines(2.0));
        assert!(m.baselines_changed, "saved after");
        // Unstarring drops its mark.
        m.favourites.clear();
        m.recheck();
        assert!(m.baselines.seen.is_empty());
    }

    #[test]
    fn only_the_shown_tab_or_a_due_favourite_is_asked_for() {
        let mut m = market();
        assert!(m.wanted().is_none(), "window shut, no alerts: nothing");
        m.open = true;
        m.tab = 0;
        let first = m.wanted().expect("the shown tab, never loaded");
        assert_eq!(first.kind, TABS[0].kind);
        assert!(m.wanted().is_none(), "asked: not again while asking");
        m.tab = RECENT;
        assert!(m.wanted().is_none(), "Recent checks asks poe.ninja nothing");
        m.tab = LIVE;
        assert!(m.wanted().is_none(), "nor does Live");
        // Alerts off: a favourite's tab waits for the window.
        m.open = false;
        m.favourites = vec!["Ritual:omen-of-light".to_owned()];
        m.alert_pct = 0;
        assert!(m.wanted().is_none());
        m.alert_pct = 15;
        assert_eq!(m.wanted().map(|t| t.kind), Some("Ritual"));
    }

    #[test]
    fn a_search_asks_for_every_tab_one_at_a_time_the_shown_one_first() {
        let mut m = market();
        m.open = true;
        m.tab = 2;
        m.filter = "  ".to_owned();
        assert!(!m.searching(), "blanks are no search");
        assert_eq!(m.wanted().map(|t| t.kind), Some(TABS[2].kind));
        m.filter = "omen".to_owned();
        assert!(m.searching());
        let mut asked = vec![TABS[2].kind];
        while let Some(tab) = m.wanted() {
            asked.push(tab.kind);
        }
        let mut every: Vec<_> = TABS.iter().map(|t| t.kind).collect();
        assert_eq!(asked[0], TABS[2].kind);
        asked.sort_unstable();
        every.sort_unstable();
        assert_eq!(asked, every, "each tab once");
        // From Recent checks too: the search is the same wherever it starts.
        let mut m = market();
        m.open = true;
        m.show_tab(RECENT);
        m.filter = "omen".to_owned();
        assert_eq!(m.wanted().map(|t| t.kind), Some(TABS[0].kind));
    }

    #[test]
    fn a_search_finds_rows_on_any_tab_and_picking_a_tab_ends_it() {
        let mut m = market();
        m.open = true;
        m.tab = 0;
        m.answered(market::tab("Ritual").unwrap(), Ok(omen_board(2.0)));
        m.filter = "Omen".to_owned();
        let found: Vec<_> = search_rows(&m, &m.filter.trim().to_lowercase())
            .iter()
            .map(|(_, t, r)| (t.kind, r.name.clone()))
            .collect();
        assert_eq!(found, vec![("Ritual", "Omen of Light".to_owned())]);
        assert!(search_rows(&m, "rune").is_empty());
        m.show_tab(1);
        assert_eq!(m.tab, 1);
        assert!(!m.searching(), "a tab picked shows the tab");
    }

    /// The Runeshape Rewards tab repeats other tabs' items: a search shows
    /// each once, and starring one there doesn't start the gems' look-ups.
    #[test]
    fn a_runeshape_reward_is_no_second_find_and_no_reason_to_price_gems() {
        let mut m = market();
        let rewards = market::tab(kalguuran::KIND).unwrap();
        let mut quote = omen_board(2.0);
        let one = &mut quote.board.rows[0];
        one.base = Some(one.id.clone());
        let mut stack = one.clone();
        stack.id += "-x3";
        stack.name = "3x Omen of Light".to_owned();
        quote.board.rows.push(stack);
        m.answered(market::tab("Ritual").unwrap(), Ok(omen_board(2.0)));
        m.answered(rewards, Ok(quote));
        let found: Vec<_> = search_rows(&m, "omen")
            .iter()
            .map(|(_, t, r)| (t.kind, r.name.clone()))
            .collect();
        assert_eq!(
            found,
            [
                ("Ritual", "Omen of Light".to_owned()),
                (kalguuran::KIND, "3x Omen of Light".to_owned()),
            ]
        );
        m.favourites = vec![market::favourite_key(rewards, "olroths-saga")];
        assert!(!m.uses_gems());
        m.favourites = vec![market::favourite_key(rewards, "skyfall")];
        assert!(m.uses_gems());
    }

    #[test]
    fn a_board_ages_from_poe_ninja_s_age_plus_the_time_since() {
        let got = Instant::now();
        let minute = Duration::from_secs(60);
        assert_eq!(board_age(minute, got, got), minute);
        assert_eq!(board_age(minute, got, got + 90 * minute), 91 * minute);
        assert_eq!(
            age_text(board_age(Duration::ZERO, got, got + 2 * 60 * minute)),
            "2h"
        );
    }

    #[test]
    fn listings_that_couldn_t_be_fetched_are_counted_not_lost() {
        use pricer_net::live::Event;
        let mut a = LiveAlert::new(1, "t".into(), "Q".into(), "u".into());
        let run = a.begin();
        a.heard(
            run,
            Event::FetchFailed {
                listings: 2,
                error: "rate limited".into(),
            },
        );
        assert_eq!((a.missed, a.unseen), (2, 2));
        assert_eq!(a.missed_why.as_deref(), Some("rate limited"));
        a.begin();
        assert_eq!((a.missed, a.missed_why), (0, None), "Reopen starts afresh");
    }

    fn divines(amount: f64) -> Money {
        Money {
            amount,
            currency: "divine".to_owned(),
        }
    }

    /// A Ritual board with one omen worth `divines`.
    fn omen_board(divines: f64) -> Box<MarketQuote> {
        Box::new(MarketQuote {
            league: "Standard".to_owned(),
            tab: market::tab("Ritual").unwrap(),
            board: market::Board {
                rows: vec![Row {
                    id: "omen-of-light".to_owned(),
                    name: "Omen of Light".to_owned(),
                    price: Money {
                        amount: divines,
                        currency: "divine".to_owned(),
                    },
                    divines: Some(divines),
                    value: None,
                    change: None,
                    sparkline: None,
                    volume: None,
                    thin: false,
                    base: None,
                    looked_up: None,
                }],
            },
            key_rates: None,
            age: Duration::ZERO,
            rewards: None,
        })
    }

    /// A Ritual board of `league` with one omen worth `divines`.
    fn omen_board_of(league: &str, divines: f64) -> Box<MarketQuote> {
        let mut quote = omen_board(divines);
        quote.league = league.to_owned();
        quote
    }

    fn settings(league: &str) -> BoardsFor {
        BoardsFor {
            league: league.to_owned(),
            display: "divine".to_owned(),
        }
    }

    /// A league saved in Settings: the old league's boards go, an answer
    /// asked for before the change is dropped, and the new league's prices
    /// start new marks, with no move flagged. Fifth audit, finding 7.
    #[test]
    fn another_league_drops_the_boards_and_flags_no_move() {
        let mut m = market();
        m.favourites = vec!["Ritual:omen-of-light".to_owned()];
        m.alert_pct = 15;
        m.use_settings(settings("Old"));
        let tab = m.wanted().unwrap();
        m.answered_for(tab, Some(settings("Old")), Ok(omen_board_of("Old", 1.0)));
        assert!(m.moves.is_empty());
        assert_eq!(m.baselines.league, "Old");

        m.use_settings(settings("New"));
        assert!(m.boards.is_empty(), "the old league's boards go");
        assert!(m.moves.is_empty());
        // Asked for again, for the new league.
        let tab = m.wanted().unwrap();
        assert_eq!(tab.kind, "Ritual");
        // The old pricer's answer, on its way when the league changed.
        m.answered_for(tab, Some(settings("Old")), Ok(omen_board_of("Old", 1.0)));
        assert!(
            matches!(m.boards.get("Ritual"), Some(Loaded::Asking)),
            "dropped: still asking for the new league's"
        );
        m.answered_for(tab, Some(settings("New")), Ok(omen_board_of("New", 1.4)));
        assert!(m.moves.is_empty(), "40% above the old league's is no move");
        assert_eq!(m.baselines.league, "New");
        assert_eq!(m.baselines.seen["Ritual:omen-of-light"], divines(1.4));

        // Another display currency drops the boards too.
        m.use_settings(BoardsFor {
            league: "New".to_owned(),
            display: "exalted".to_owned(),
        });
        assert!(m.boards.is_empty());
        // The same settings again change nothing.
        let tab = m.wanted().unwrap();
        m.answered(tab, Ok(omen_board_of("New", 1.4)));
        m.use_settings(BoardsFor {
            league: "New".to_owned(),
            display: "exalted".to_owned(),
        });
        assert!(m.boards.contains_key("Ritual"));
    }

    #[test]
    fn a_refresh_keeps_the_board_and_its_moves_even_when_it_fails() {
        let mut m = market();
        m.favourites = vec!["Ritual:omen-of-light".to_owned()];
        m.alert_pct = 15;
        m.baselines.league = "Standard".to_owned();
        m.baselines
            .seen
            .insert("Ritual:omen-of-light".to_owned(), divines(1.0));
        let tab = m.wanted().unwrap();
        m.answered(tab, Ok(omen_board(1.5)));
        assert_eq!(m.moves.len(), 1, "it moved 50%");

        // The hourly refresh: the board stays while it is asked for...
        let later = Instant::now() + STALE + Duration::from_secs(1);
        assert_eq!(m.wanted_at(later).map(|t| t.kind), Some("Ritual"));
        m.recheck();
        assert_eq!(m.moves.len(), 1, "still there while refreshing");
        assert!(m.wanted_at(later).is_none(), "asked once");
        // ...and after the refresh fails, until it is asked again.
        m.answered(tab, Err("poe.ninja is down".to_owned()));
        assert_eq!(m.moves.len(), 1, "a failed refresh keeps the last prices");
        assert!(m.wanted().is_none(), "not again at once");
        // "Try again" makes it due at once: the board is an hour old (a
        // refresh starts only then) and its refresh failed just now.
        let got = Instant::now();
        let failed_at = got + STALE + Duration::from_secs(2);
        let now = failed_at + Duration::from_secs(1);
        let mut tried = market();
        tried.boards.insert(
            "Ritual",
            Loaded::Got {
                quote: omen_board(1.5),
                at: got,
                asking: false,
                failed: Some(("down".to_owned(), failed_at)),
            },
        );
        tried.open = true;
        tried.tab = TABS.iter().position(|t| t.kind == "Ritual").unwrap();
        assert!(tried.wanted_at(now).is_none(), "not before RETRY");
        tried.retry("Ritual");
        assert_eq!(tried.wanted_at(now).map(|t| t.kind), Some("Ritual"));
        let retry = Instant::now() + RETRY + Duration::from_secs(1);
        assert_eq!(m.wanted_at(retry).map(|t| t.kind), Some("Ritual"));
        m.answered(tab, Ok(omen_board(1.0)));
        assert!(m.moves.is_empty(), "back where it was");
    }

    #[test]
    fn a_favourite_tab_that_failed_is_asked_for_again_later() {
        let mut m = market();
        m.favourites = vec!["Ritual:omen-of-light".to_owned()];
        m.alert_pct = 15;
        let tab = m
            .wanted()
            .expect("alerts fetch a favourite's tab, window shut");
        assert_eq!(tab.kind, "Ritual");
        assert!(m.wanted().is_none(), "asked once");
        m.answered(tab, Err("poe.ninja is down".to_owned()));
        assert!(m.wanted().is_none(), "not again at once");
        assert!(
            matches!(m.boards.get("Ritual"), Some(Loaded::Failed { .. })),
            "the failure is kept"
        );
        // Moving time on, not the failure back: an Instant can't go back
        // past the machine's boot (a fresh CI runner).
        let later = Instant::now() + RETRY + Duration::from_secs(1);
        assert_eq!(
            m.wanted_at(later).map(|t| t.kind),
            Some("Ritual"),
            "again after RETRY"
        );
    }

    /// A tab opened before the contact email was set failed for want of a
    /// pricer; once Settings (or a config step) make one, it is asked for
    /// again at once, not 15 minutes later. Sixth audit, finding 2.
    #[test]
    fn a_tab_that_failed_without_a_pricer_is_asked_again_once_one_is_made() {
        let mut m = market();
        m.open = true;
        m.tab = TABS.iter().position(|t| t.kind == "Ritual").unwrap();
        let tab = m.wanted().unwrap();
        // No pricer: the worker answers at once, made for no settings.
        let no_contact = "Set your contact email in Settings (tray icon) first.";
        m.answered_for(tab, None, Err(no_contact.to_owned()));
        assert!(m.wanted().is_none(), "not again on its own before RETRY");

        m.pricer_rebuilt();
        assert_eq!(
            m.wanted().map(|t| t.kind),
            Some("Ritual"),
            "asked again with the new pricer"
        );
        m.answered_for(tab, Some(BoardsFor::default()), Ok(omen_board(1.0)));
        assert!(matches!(m.boards.get("Ritual"), Some(Loaded::Got { .. })));

        // A loaded board stays through a rebuild; a failed refresh of it is
        // tried again at once too.
        m.answered(tab, Err(no_contact.to_owned()));
        m.pricer_rebuilt();
        assert!(matches!(
            m.boards.get("Ritual"),
            Some(Loaded::Got { failed: None, .. })
        ));
    }
}
