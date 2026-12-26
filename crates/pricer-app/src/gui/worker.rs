//! The pricing side of the overlay: a tokio runtime on its own threads that
//! runs one check at a time and reports to the panel through a channel.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};

use pricer_core::query::QueryPlan;
use pricer_core::{Config, ParsedItem};
use pricer_net::NetError;
use pricer_net::pricer::{BulkQuote, Check, MarketQuote, Pricer, TradeQuote};

use crate::icons::ItemArt;
use tokio::runtime::Runtime;
use tokio::task::JoinHandle;

use eframe::egui;

use super::win::Area;

/// Where a check was asked for: the screen's work area, for a panel whose
/// saved place is on no screen.
#[derive(Debug, Clone, Copy)]
pub struct Anchor {
    pub area: Option<Area>,
}

/// What the worker tells the panel. `id` names the check it belongs to, so
/// answers to an older check are ignored.
pub enum ToUi {
    Started {
        id: u64,
        item: Box<ParsedItem>,
        anchor: Anchor,
    },
    Checked {
        id: u64,
        result: Result<Check, NetError>,
    },
    Searched {
        id: u64,
        result: Result<Box<TradeQuote>, NetError>,
    },
    /// The check `id`'s trade search, not sent: it waits for Search
    /// (`route::waits_for_search`).
    Planned {
        id: u64,
        plan: Box<QueryPlan>,
    },
    /// The bulk exchange's offers for the check `id`'s item.
    Bulk {
        id: u64,
        result: Result<Box<BulkQuote>, NetError>,
    },
    Failed {
        anchor: Anchor,
        message: String,
    },
    /// An item copied in the game that is the crafting advisor's: no price
    /// check was made of it.
    Crafting(Box<ParsedItem>),
    /// What the crafting advisor's currencies cost, in Exalted Orbs.
    CraftCosts(
        Result<
            (
                pricer_core::craft::advisor::Costs,
                pricer_core::price::Rates,
            ),
            NetError,
        >,
    ),
    /// What the item the crafting advisor asked about as `n` sells for.
    CraftWorth {
        n: u64,
        result: Result<Option<pricer_core::shop::Worth>, NetError>,
    },
    /// The crafting simulator's item, priced (`n`: which state of it).
    CraftPrice {
        n: u64,
        result: Result<Check, NetError>,
    },
    /// An Omen of Amelioration's price, for the Road to 100 (`None`:
    /// poe.ninja has none, or can't be asked).
    OmenPrice(Option<pricer_core::price::Money>),
    /// The app's PoB copy: what an update is doing, or did.
    PobCopy {
        /// For the Settings.
        note: String,
        /// The app had no copy before, and has one now.
        first: bool,
    },
    /// The crafting simulator's data, or why there is none.
    CraftData(Result<Arc<super::craft::Loaded>, String>),
    /// The currency icons on disk were checked or written: load them again.
    IconsReady,
    /// The game's fonts and tooltip art on disk were checked or written
    /// (or couldn't be: the look stays plain).
    GameUiReady,
    /// A "Market at a glance" tab's answer.
    Market {
        tab: &'static pricer_core::market::Tab,
        /// The settings it was asked with (`None`: no pricer was ready).
        made_for: Option<super::market::BoardsFor>,
        result: Result<Box<MarketQuote>, String>,
    },
    /// A Kalguuran gem looked up for the Market (`gem_scan`), with the
    /// `league` setting it was asked with.
    GemPriced {
        name: String,
        setting: String,
        result: Result<(String, Option<pricer_core::kalguuran::GemPrice>), NetError>,
    },
    /// The user's own listings ("My shop"), with the account and the
    /// `league` setting they were asked with.
    ShopRead {
        account: String,
        setting: String,
        result: Result<Box<pricer_net::pricer::ShopQuote>, NetError>,
    },
    /// One of them priced: what it is worth, and its search's page.
    ShopPriced {
        id: String,
        result: Result<(Option<pricer_core::shop::Worth>, Option<String>), NetError>,
    },
    /// A look of the flip finder: the watch as it is after it, and how it
    /// went.
    FlipLooked {
        watch: Box<pricer_core::flips::Watch>,
        result: Result<Option<pricer_net::pricer::FlipLook>, NetError>,
    },
    /// The Flips tab's currency list, with what it was asked with.
    CurrencyFlips {
        made_for: String,
        result: Result<pricer_net::pricer::CurrencyQuote, NetError>,
    },
    /// poe.ninja's price of one of each socketable found in the check
    /// `id`'s item, in `socketables::Socketed::filled`'s order.
    SocketPrices {
        id: u64,
        prices: Vec<Option<pricer_core::price::Money>>,
    },
    /// The check `id`'s item picture is in the cache (`None`: there is none).
    ItemArt {
        id: u64,
        art: Option<String>,
    },
    /// The update check's answer: the newest release, if one can be seen.
    Update(Result<Option<pricer_core::update::Release>, String>),
    /// The trade site's stats (id, text), for the Trader's required mods.
    TraderStats(Result<Vec<(String, String)>, String>),
    /// The page for a listing the Trader found, for the slot `slot`.
    TraderListingPage {
        slot: String,
        result: Result<String, String>,
    },
    /// What the Trader's search for a slot found.
    TraderFound {
        id: u64,
        result: Result<Box<pricer_net::pricer::TraderFound>, String>,
    },
    /// A newer release was installed over the program; it runs from the
    /// next start. `asked`: the user pressed "Update now".
    Installed {
        version: String,
        asked: bool,
    },
    /// "Update now" failed: why.
    InstallFailed(String),
    /// What the releases an update brought changed, newest first.
    ReleaseNotes(Vec<pricer_core::update::Notes>),
    /// A build shared (the Build window's Share): its link, or why not.
    Shared(Result<String, String>),
    /// poe.ninja's unique prices, for the build optimizer.
    UniquePrices(Result<pricer_core::optimize::UniquePrices, String>),
    /// What came of a "Travel to Hideout" press on listing `id`.
    Travel {
        id: String,
        result: Result<pricer_core::hideout::Outcome, String>,
    },
    /// What run `run` of live alert `alert`'s socket said.
    Live {
        alert: u64,
        run: u64,
        event: pricer_net::live::Event,
    },
}

pub struct Worker {
    runtime: Runtime,
    pricer: Mutex<Result<Arc<Pricer>, String>>,
    task: Mutex<Option<JoinHandle<()>>>,
    /// The crafting simulator's price check: beside the panel's, each
    /// stopping the one before it.
    craft_task: Mutex<Option<JoinHandle<()>>>,
    /// Which copied items are the crafting advisor's.
    follow: Mutex<Option<crate::craft_advisor::Follow>>,
    next_id: AtomicU64,
    tx: Sender<ToUi>,
    ctx: egui::Context,
    cache_dir: PathBuf,
    item_art: Arc<Mutex<ItemArt>>,
    /// A game folder for `item_art` that came while it was busy: taken up
    /// by the next picture task ([`point_item_art`]).
    item_art_next: Arc<Mutex<Option<String>>>,
    /// The live alerts' tasks, to stop them.
    lives: Mutex<std::collections::HashMap<u64, JoinHandle<()>>>,
    /// `preview --live`: live sockets go to the stand-in trade site (with
    /// a made-up session). Never set in the overlay.
    live_stand_in: bool,
    /// Held while PoB's copy is updated. The first start, a saved email and
    /// Settings' "Update" can all ask at once, and two fetches would write the
    /// same half-made folder.
    pob_updating: tokio::sync::Mutex<()>,
}

impl Worker {
    pub fn new(
        config: &Config,
        cache_dir: PathBuf,
        tx: Sender<ToUi>,
        ctx: egui::Context,
        live_stand_in: bool,
    ) -> anyhow::Result<Arc<Self>> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("pricer")
            .build()?;
        let worker = Arc::new(Self {
            runtime,
            pricer: Mutex::new(Err(String::new())),
            task: Mutex::new(None),
            craft_task: Mutex::new(None),
            follow: Mutex::new(None),
            next_id: AtomicU64::new(1),
            tx,
            ctx,
            cache_dir,
            item_art: Arc::new(Mutex::new(ItemArt::new(&config.game_dir))),
            item_art_next: Arc::new(Mutex::new(None)),
            lives: Mutex::new(std::collections::HashMap::new()),
            live_stand_in,
            pob_updating: tokio::sync::Mutex::new(()),
        });
        worker.reload(config);
        Ok(worker)
    }

    /// Where the chat with Claude runs its questions.
    pub fn runtime(&self) -> tokio::runtime::Handle {
        self.runtime.handle().clone()
    }

    /// Starts again from `config` (after Settings are saved, or Reload data),
    /// and brings the currency icons up to date.
    pub fn reload(self: &Arc<Self>, config: &Config) {
        // The same servers `check` uses: the real sites, or mocks named in the environment.
        let endpoints = crate::check::endpoints();
        let pricer = Pricer::new(config, &self.cache_dir, &endpoints)
            .map(|p| match live_base(self.live_stand_in, &endpoints) {
                Some(base) => p.with_live_base(base),
                None => p,
            })
            .map(Arc::new)
            .map_err(|e| match e {
                NetError::NoContact => {
                    "Set your contact email in Settings (tray icon) first.".to_owned()
                }
                e => e.to_string(),
            });
        if let Ok(pricer) = &pricer {
            self.update_icons(Arc::clone(pricer), config.game_dir.clone());
        }
        // The exchange's categories route stackables once read; until then
        // (and without them) stackables are routed by name.
        let (game_dir, cache_dir) = (config.game_dir.clone(), self.cache_dir.clone());
        self.runtime.spawn_blocking(move || {
            crate::game_data::load_and_apply(&game_dir, &cache_dir);
        });
        // The panel's fonts and frames: no network, so even before a contact
        // email is set.
        let (game_dir, cache_dir) = (config.game_dir.clone(), self.cache_dir.clone());
        let worker = Arc::clone(self);
        self.runtime.spawn_blocking(
            move || match crate::game_ui::update(&game_dir, &cache_dir) {
                Ok(outcome) => {
                    if outcome.written > 0 {
                        tracing::info!(
                            written = outcome.written,
                            game = %outcome.game_dir.display(),
                            "game fonts and tooltip art extracted"
                        );
                    }
                    worker.send(ToUi::GameUiReady);
                }
                Err(e) => {
                    tracing::warn!(error = %e, "no game fonts or tooltip art");
                    // Checked all the same: the look is settled (plain).
                    worker.send(ToUi::GameUiReady);
                }
            },
        );
        point_item_art(&self.item_art, &self.item_art_next, &config.game_dir);
        *self.pricer.lock().unwrap() = pricer;
    }

    /// Extracts the currency icons from the game's files if they are missing
    /// or the game was patched; quick when they are up to date. Never in the
    /// way of a check: it runs beside it, and a failure only means no icons.
    fn update_icons(self: &Arc<Self>, pricer: Arc<Pricer>, game_dir: String) {
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let list = match pricer.currency_list().await {
                Ok(list) => list,
                Err(e) => return tracing::warn!(error = %e, "no currency list, so no icons"),
            };
            let cache_dir = worker.cache_dir.clone();
            let updated = tokio::task::spawn_blocking(move || {
                crate::icons::update(&game_dir, &list, &cache_dir)
            })
            .await;
            match updated {
                Ok(Ok(outcome)) => {
                    if outcome.written > 0 {
                        tracing::info!(
                            written = outcome.written,
                            game = %outcome.game_dir.display(),
                            "currency icons extracted"
                        );
                    }
                    if !outcome.failed.is_empty() {
                        tracing::warn!(ids = ?outcome.failed, "no icon for some currencies");
                    }
                    worker.send(ToUi::IconsReady);
                }
                Ok(Err(e)) => tracing::warn!(error = %e, "no currency icons"),
                Err(e) => tracing::warn!(error = %e, "the icon task failed"),
            }
        });
    }

    /// Loads the crafting simulator's data: the game's mods (from the cache
    /// unless the game was patched) and Craft of Exile's pools and weights
    /// (kept a day).
    pub fn craft_data(self: &Arc<Self>, config: &Config) {
        let worker = Arc::clone(self);
        let (game_dir, email) = (config.game_dir.clone(), config.contact_email.clone());
        let pob_dir = crate::pob_calc::resolve(&self.cache_dir).ok();
        self.runtime.spawn(async move {
            let cache_dir = worker.cache_dir.clone();
            let result = load_craft(game_dir, email, cache_dir, pob_dir).await;
            if let Err(e) = &result {
                tracing::warn!(error = %e, "no crafting simulator data");
            }
            worker.send(ToUi::CraftData(result));
        });
    }

    /// Forgets the trade site's league and stat lists, so they are fetched again.
    pub fn forget_trade_lists(&self) {
        if let Err(e) = pricer_net::trade::forget_lists(&self.cache_dir) {
            tracing::warn!(error = %e, "could not forget the trade site's lists");
        }
    }

    pub(super) fn send_pob_copy(&self, note: String) {
        self.send(ToUi::PobCopy { note, first: false });
    }

    fn send(&self, message: ToUi) {
        let _ = self.tx.send(message);
        self.ctx.request_repaint();
    }

    fn pricer(&self) -> Result<Arc<Pricer>, String> {
        self.pricer.lock().unwrap().clone()
    }

    pub fn fail(&self, anchor: Anchor, message: impl Into<String>) {
        self.send(ToUi::Failed {
            anchor,
            message: message.into(),
        });
    }

    /// An item copied in the game (by the hotkey or by the player): the
    /// crafting advisor's, when it is the one being crafted, or a price
    /// check.
    pub fn copied(self: &Arc<Self>, item: ParsedItem, anchor: Anchor) {
        let follow = self.follow.lock().unwrap().clone();
        if follow.is_some_and(|f| f.takes(&item)) {
            return self.send(ToUi::Crafting(Box::new(item)));
        }
        self.check(item, anchor);
    }

    /// Which copied items are the crafting advisor's from now on.
    pub fn follow(&self, follow: Option<crate::craft_advisor::Follow>) {
        *self.follow.lock().unwrap() = follow;
    }

    /// Prices an item, cancelling the check before it if it is still running.
    pub fn check(self: &Arc<Self>, item: ParsedItem, anchor: Anchor) {
        self.check_with(item, anchor, false);
    }

    /// [`Worker::check`], with the trade search sent at once when `now`
    /// even for an item whose search waits for Search (a rare, by
    /// default): asked from the build optimizer's "Find similar on trade",
    /// the search is what was asked for.
    pub fn check_with(self: &Arc<Self>, item: ParsedItem, anchor: Anchor, now: bool) {
        let pricer = match self.pricer() {
            Ok(p) => p,
            Err(message) => return self.fail(anchor, message),
        };
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.send(ToUi::Started {
            id,
            item: Box::new(item.clone()),
            anchor,
        });
        // The picture, from EE2's list now, or from a listing once found.
        let listed = pricer_core::items::index()
            .art_for(&item)
            .map(str::to_owned);
        if let Some(art) = &listed {
            self.item_art(id, art.clone());
        }
        let worker = Arc::clone(self);
        // The socketables in its sockets, priced once the check's own
        // answer is out (poe.ninja's overviews, kept an hour).
        let socketables: Vec<String> = pricer_core::socketables::identify(&item)
            .map(|s| s.filled.into_iter().map(|(name, _)| name).collect())
            .unwrap_or_default();
        if !now && pricer.config().wait_for_search && pricer_core::route::waits_for_search(&item) {
            self.spawn(async move {
                let plan = Box::new(pricer.plan(&item).await);
                if listed.is_none() {
                    worker.send(ToUi::ItemArt { id, art: None });
                }
                worker.send(ToUi::Planned { id, plan });
                worker.price_sockets(pricer, id, socketables);
            });
            return;
        }
        self.spawn(async move {
            let result = pricer.check(&item).await;
            if listed.is_none() {
                let found = match &result {
                    Ok(Check::Trade(q)) => {
                        pricer_core::items::art_in_listings(&item, &q.summary.listings)
                    }
                    _ => None,
                };
                match found {
                    Some(art) => worker.item_art(id, art.to_owned()),
                    None => worker.send(ToUi::ItemArt { id, art: None }),
                }
            }
            worker.send(ToUi::Checked { id, result });
            worker.price_sockets(pricer, id, socketables);
        });
    }

    /// Prices the socketables found in the check `id`'s item, if any, in
    /// a task of its own: a search the panel starts meanwhile (which stops
    /// the check's task) must not leave them unpriced for good.
    fn price_sockets(self: &Arc<Self>, pricer: Arc<Pricer>, id: u64, names: Vec<String>) {
        if names.is_empty() {
            return;
        }
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let prices = pricer.socketable_prices(&names).await;
            worker.send(ToUi::SocketPrices { id, prices });
        });
    }

    /// Prices an Omen of Amelioration, for the Road to 100: poe.ninja's
    /// overview, as for a socketable (kept an hour).
    pub fn omen_price(self: &Arc<Self>) {
        // No contact yet, say: the window does without the price.
        let Ok(pricer) = self.pricer() else {
            return;
        };
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let names = [pricer_core::road::OMEN.to_owned()];
            let price = pricer.socketable_prices(&names).await.pop().flatten();
            worker.send(ToUi::OmenPrice(price));
        });
    }

    /// A question of the crafting advisor's, beside any check.
    pub fn craft_ask(self: &Arc<Self>, ask: crate::craft_advisor::Ask) {
        use crate::craft_advisor::Ask;
        let pricer = self.pricer().map_err(NetError::NotReady);
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            worker.send(match ask {
                Ask::Costs(names) => ToUi::CraftCosts(match pricer {
                    Ok(p) => p.exalted_prices(&names).await,
                    Err(e) => Err(e),
                }),
                Ask::Price(n, item) => ToUi::CraftWorth {
                    n,
                    result: match pricer {
                        Ok(p) => p.craft_worth(&item).await,
                        Err(e) => Err(e),
                    },
                },
            });
        });
    }

    /// Prices the crafting simulator's item, beside the panel's check
    /// (not in its place), stopping the simulator's check before it.
    pub fn craft_price(self: &Arc<Self>, n: u64, item: ParsedItem) {
        let pricer = match self.pricer() {
            Ok(p) => p,
            Err(e) => {
                let result = Err(NetError::NotReady(e));
                return self.send(ToUi::CraftPrice { n, result });
            }
        };
        let worker = Arc::clone(self);
        let handle = self.runtime.spawn(async move {
            let result = pricer.check(&item).await;
            worker.send(ToUi::CraftPrice { n, result });
        });
        if let Some(old) = self.craft_task.lock().unwrap().replace(handle) {
            old.abort();
        }
    }

    /// Extracts an item's picture beside the check (not aborted with it),
    /// then tells the panel.
    pub fn item_art(self: &Arc<Self>, id: u64, art: String) {
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let art_store = Arc::clone(&worker.item_art);
            let next = Arc::clone(&worker.item_art_next);
            let cache_dir = worker.cache_dir.clone();
            let wanted = art.clone();
            let got = tokio::task::spawn_blocking(move || {
                let mut store = art_store.lock().unwrap_or_else(PoisonError::into_inner);
                // A Settings save while the last picture was being made.
                if let Some(game_dir) = next.lock().unwrap_or_else(PoisonError::into_inner).take() {
                    store.point_at(&game_dir);
                }
                store.ensure(&cache_dir, &wanted)
            })
            .await;
            let art = match got {
                Ok(Ok(_)) => Some(art),
                Ok(Err(e)) => {
                    tracing::warn!(art, error = %e, "no item picture");
                    None
                }
                Err(e) => {
                    tracing::warn!(error = %e, "the picture task failed");
                    None
                }
            };
            worker.send(ToUi::ItemArt { id, art });
        });
    }

    /// Extracts these pictures (`Art/2DItems/...`) into the cache, then
    /// repaints: the textures look for them when drawn.
    pub fn pictures(self: &Arc<Self>, arts: Vec<String>) {
        let worker = Arc::clone(self);
        self.runtime.spawn_blocking(move || {
            let mut store = worker
                .item_art
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(game_dir) = worker
                .item_art_next
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
            {
                store.point_at(&game_dir);
            }
            for art in &arts {
                if let Err(e) = store.ensure(&worker.cache_dir, art) {
                    tracing::warn!(art, error = %e, "no picture");
                }
            }
            drop(store);
            worker.ctx.request_repaint();
        });
    }

    /// Runs an edited search for the check `id`.
    pub fn search(self: &Arc<Self>, id: u64, plan: QueryPlan) {
        // Without a pricer the panel still hears back, or it would spin on.
        let pricer = match self.pricer() {
            Ok(p) => p,
            Err(e) => {
                let result = Err(NetError::NotReady(e));
                return self.send(ToUi::Searched { id, result });
            }
        };
        let worker = Arc::clone(self);
        self.spawn(async move {
            let result = pricer.search(plan).await.map(Box::new);
            worker.send(ToUi::Searched { id, result });
        });
    }

    /// Asks the bulk exchange about the check `id`'s item.
    pub fn bulk(self: &Arc<Self>, id: u64, item: ParsedItem, min_stock: u32) {
        let pricer = match self.pricer() {
            Ok(p) => p,
            Err(e) => {
                let result = Err(NetError::NotReady(e));
                return self.send(ToUi::Bulk { id, result });
            }
        };
        let worker = Arc::clone(self);
        self.spawn(async move {
            let result = pricer.bulk(&item, Some(min_stock)).await.map(Box::new);
            worker.send(ToUi::Bulk { id, result });
        });
    }

    /// Fetches a "Market at a glance" tab, beside any check.
    pub fn market(self: &Arc<Self>, tab: &'static pricer_core::market::Tab) {
        let pricer = self.pricer();
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let made_for = pricer
                .as_ref()
                .ok()
                .map(|p| super::market::BoardsFor::of(p.config()));
            let result = match pricer {
                Ok(p) => p.market(tab).await.map(Box::new).map_err(|e| e.to_string()),
                Err(message) => Err(message),
            };
            worker.send(ToUi::Market {
                tab,
                made_for,
                result,
            });
        });
    }

    /// Looks up one Kalguuran gem on the trade site, beside any check
    /// (`gem_scan` decides when).
    pub fn price_gem(self: &Arc<Self>, name: String, setting: String, pause: std::time::Duration) {
        let pricer = self.pricer();
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let result = match pricer {
                Ok(p) => p.price_gem(&name, pause).await,
                Err(message) => Err(NetError::NotReady(message)),
            };
            worker.send(ToUi::GemPriced {
                name,
                setting,
                result,
            });
        });
    }

    /// Reads the account's own listings, beside any check. Its few requests
    /// are spaced out as the command line's are (`crate::shop::PAUSE`).
    pub fn read_shop(self: &Arc<Self>, account: String, setting: String) {
        let pricer = self.pricer();
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let result = match pricer {
                Ok(p) => p.shop(&account, crate::shop::pause()).await.map(Box::new),
                Err(message) => Err(NetError::NotReady(message)),
            };
            worker.send(ToUi::ShopRead {
                account,
                setting,
                result,
            });
        });
    }

    /// Prices one of the user's own listings, beside any check
    /// (`gui::shop` decides when).
    pub fn price_shop_item(self: &Arc<Self>, listing: Box<pricer_core::trade::FetchResult>) {
        let pricer = self.pricer();
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let result = match pricer {
                Ok(p) => p.shop_worth(&listing).await,
                Err(message) => Err(NetError::NotReady(message)),
            };
            worker.send(ToUi::ShopPriced {
                id: listing.id,
                result,
            });
        });
    }

    /// One look of the flip finder, beside any check (`gui::flips` decides
    /// when; the pricer sends it only into room to spare).
    pub fn flip_look(self: &Arc<Self>, ask: super::flips::Ask, own: Option<String>) {
        let pricer = self.pricer();
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let super::flips::Ask {
                watch,
                spend,
                profit,
                now,
            } = ask;
            let (watch, result) = match pricer {
                Ok(p) => {
                    p.flip_look(watch, &spend, &profit, own.as_deref(), now)
                        .await
                }
                Err(message) => (watch, Err(NetError::NotReady(message))),
            };
            worker.send(ToUi::FlipLooked {
                watch: Box::new(watch),
                result,
            });
        });
    }

    /// Reads the Flips tab's currency list (poe.ninja only).
    pub fn currency_flips(self: &Arc<Self>, made_for: String, spend: String) {
        let pricer = self.pricer();
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let result = match pricer {
                Ok(p) => p.currency_flips(&spend).await,
                Err(message) => Err(NetError::NotReady(message)),
            };
            worker.send(ToUi::CurrencyFlips { made_for, result });
        });
    }

    /// The Trader's search for a slot (PoB's weighted query), beside any
    /// check: a check doesn't stop it, nor it a check.
    /// On the real site it goes with the user's GGG sign-in (PoB's, with
    /// trade): the site takes weighted searches from no one else. A
    /// `unique`'s, by name, goes anonymously, as a price check's does.
    pub fn trader_search(
        self: &Arc<Self>,
        id: u64,
        query: serde_json::Value,
        unique: bool,
        want: usize,
        price_in: Option<String>,
        contact_email: String,
    ) {
        let pricer = self.pricer();
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let result = match pricer {
                Ok(p) => 'search: {
                    // A most-to-pay typed in chaos or divines goes to the
                    // site as exalted (it reads a bare price as exalted
                    // equivalent), at poe.ninja's rates. Without rates the
                    // search isn't sent: 2 divines read as 2 exalted would
                    // show only junk, with nothing to say why.
                    let query = match price_in {
                        Some(from) => {
                            let converted = p.current_rates().await.and_then(|r| {
                                pricer_core::trader::price_worth_in_exalted(&query, &from, &r)
                            });
                            match converted {
                                Some(q) => q,
                                None => {
                                    break 'search Err(format!(
                                        "The most to pay is in {from}, but poe.ninja's \
                                         currency rates aren't available to turn it into \
                                         exalted: try again shortly, or set it in exalted"
                                    ));
                                }
                            }
                        }
                        None => query,
                    };
                    if unique {
                        break 'search p
                            .unique_listings(&query, want)
                            .await
                            .map(Box::new)
                            .map_err(|e| e.to_string());
                    }
                    let bearer = if p.trades_on_the_real_site() {
                        crate::pob_import::trade_bearer(&contact_email, &worker.cache_dir)
                            .await
                            .map(Some)
                            .map_err(|e| format!("{e:#}"))
                    } else {
                        Ok(None)
                    };
                    match bearer {
                        Ok(bearer) => p
                            .trader_search(&query, want, bearer.as_ref())
                            .await
                            .map(Box::new)
                            .map_err(|e| e.to_string()),
                        Err(message) => Err(message),
                    }
                }
                Err(message) => Err(message),
            };
            worker.send(ToUi::TraderFound { id, result });
        });
    }

    /// The trade site's page for one listing the Trader found (one
    /// anonymous search: [`pricer_net::pricer::Pricer::listing_page`]).
    pub fn trader_listing_page(
        self: &Arc<Self>,
        slot: String,
        listing: Box<pricer_core::trade::FetchResult>,
    ) {
        let pricer = self.pricer();
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let result = match pricer {
                Ok(p) => p.listing_page(&listing).await.map_err(|e| e.to_string()),
                Err(message) => Err(message),
            };
            worker.send(ToUi::TraderListingPage { slot, result });
        });
    }

    /// What the build optimizer buys rares with: this worker's Pricer
    /// (one limiter for everything the app sends, rule 4) and runtime,
    /// for the optimizer's own thread to block on.
    pub fn rare_shop(
        &self,
        config: &pricer_core::Config,
        currency: String,
    ) -> Result<crate::optimize::RareShop, String> {
        Ok(crate::optimize::RareShop {
            pricer: self.pricer()?,
            handle: self.runtime.handle().clone(),
            cache_dir: self.cache_dir.clone(),
            contact: config.contact_email.clone(),
            want: config.trader_listings as usize,
            currency,
            copies: crate::optimize::copies_kept(),
        })
    }

    /// The trade site's stat list for the Trader (from disk when kept).
    pub fn trader_stats(self: &Arc<Self>) {
        let pricer = self.pricer();
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let result = match pricer {
                Ok(p) => p
                    .trade_stats()
                    .await
                    .map(|l| l.entries())
                    .map_err(|e| e.to_string()),
                Err(message) => Err(message),
            };
            worker.send(ToUi::TraderStats(result));
        });
    }

    /// A unique's trade search with every stat it can search for on.
    pub fn search_exact(self: &Arc<Self>, id: u64, item: ParsedItem) {
        let pricer = match self.pricer() {
            Ok(p) => p,
            Err(e) => {
                let result = Err(NetError::NotReady(e));
                return self.send(ToUi::Searched { id, result });
            }
        };
        let worker = Arc::clone(self);
        self.spawn(async move {
            let mut plan = pricer.plan(&item).await;
            for stat in &mut plan.stats {
                stat.enabled = stat.searchable();
            }
            let result = pricer.search(plan).await.map(Box::new);
            worker.send(ToUi::Searched { id, result });
        });
    }

    /// Starts live alert `alert` on the search `search_id` (beside checks,
    /// not in their place). Its socket's news comes back as `ToUi::Live`.
    pub fn live(
        self: &Arc<Self>,
        alert: u64,
        run: u64,
        search_id: String,
        session: pricer_net::live::Session,
    ) {
        let pricer = match self.pricer() {
            Ok(p) => p,
            Err(e) => {
                return self.send(ToUi::Live {
                    alert,
                    run,
                    event: pricer_net::live::Event::Ended(Some(e)),
                });
            }
        };
        let worker = Arc::clone(self);
        let handle = self.runtime.spawn(async move {
            let sender = Arc::clone(&worker);
            let socket = async move {
                pricer
                    .live(&search_id, &session, move |event| {
                        sender.send(ToUi::Live { alert, run, event });
                    })
                    .await;
            };
            // A socket that ends always says so; one whose task fails
            // can't, so it is said for it (else the alert stays "live").
            ended_even_if_it_fails(socket, move || {
                worker.send(ToUi::Live {
                    alert,
                    run,
                    event: pricer_net::live::Event::Ended(Some(
                        "the live alert failed unexpectedly (see the log); Reopen tries again"
                            .into(),
                    )),
                });
            })
            .await;
        });
        if let Some(old) = self.lives.lock().unwrap().insert(alert, handle) {
            old.abort();
        }
    }

    /// Presses "Travel to Hideout" for a listing (beside checks, which
    /// don't stop it): with the user's session, one search, one fetch and
    /// one press at most (`Pricer::travel_to_hideout`).
    pub fn travel(
        self: &Arc<Self>,
        press: super::travel::Press,
        session: pricer_net::live::Session,
    ) {
        let id = press.result.id.clone();
        let pricer = match self.pricer() {
            Ok(p) => p,
            Err(e) => {
                return self.send(ToUi::Travel { id, result: Err(e) });
            }
        };
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let result = super::travel::outcome(
                pricer
                    .travel_to_hideout(&press.result, &session, press.anyway)
                    .await,
            );
            match &result {
                // Never the session or the token: only what came of it.
                Ok(outcome) => tracing::info!(?outcome, "travel to hideout"),
                Err(e) => tracing::warn!(error = %e, "travel to hideout failed"),
            }
            worker.send(ToUi::Travel { id, result });
        });
    }

    /// Asks GitHub for the newest release (one request, when asked).
    pub fn check_update(self: &Arc<Self>, contact_email: String) {
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let url = crate::self_update::github_url();
            let result = pricer_net::update::latest(&contact_email, &url)
                .await
                .map_err(|e| e.to_string());
            worker.send(ToUi::Update(result));
        });
    }

    /// Installs `release` over `exe` ("Update now" in the Settings).
    pub fn install_update(
        self: &Arc<Self>,
        contact_email: String,
        release: pricer_core::update::Release,
        exe: PathBuf,
    ) {
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let message = match install(&contact_email, &release, exe).await {
                Ok(()) => ToUi::Installed {
                    version: release.tag_name,
                    asked: true,
                },
                Err(e) => ToUi::InstallFailed(e),
            };
            worker.send(message);
        });
    }

    /// Shares PoB's build `code` on `site` (as PoB's Share does); the link
    /// comes back as [`ToUi::Shared`]. `POE2_PRICER_SHARE_URL` points it at
    /// a stand-in.
    pub fn share_build(
        self: &Arc<Self>,
        contact_email: String,
        site: pricer_net::pob_share::ShareSite,
        code: String,
    ) {
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let base =
                std::env::var("POE2_PRICER_SHARE_URL").unwrap_or_else(|_| site.base().to_owned());
            let link = pricer_net::pob_share::share(&contact_email, site, &base, &code)
                .await
                .map_err(|e| e.to_string());
            match &link {
                Ok(link) => tracing::info!(%link, "the build shared"),
                Err(e) => tracing::warn!(error = %e, "the build not shared"),
            }
            worker.send(ToUi::Shared(link));
        });
    }

    /// poe.ninja's unique prices (each overview kept an hour), for the
    /// build optimizer and the Trader; they come back as [`ToUi::UniquePrices`].
    pub fn unique_prices(self: &Arc<Self>) {
        let pricer = match self.pricer() {
            Ok(p) => p,
            Err(e) => return self.send(ToUi::UniquePrices(Err(e))),
        };
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let result = pricer.unique_prices().await.map_err(|e| e.to_string());
            if let Err(e) = &result {
                tracing::warn!(error = %e, "no unique prices");
            }
            worker.send(ToUi::UniquePrices(result));
        });
    }

    /// Asks GitHub (one request) what the releases after `from` up to `to`
    /// changed, for the "Updated to" notice. A failure only leaves the
    /// notice without them.
    pub fn release_notes(
        self: &Arc<Self>,
        contact_email: String,
        from: Option<String>,
        to: String,
    ) {
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            let url = crate::self_update::github_url();
            match pricer_net::update::releases(&contact_email, &url).await {
                Ok(releases) => worker.send(ToUi::ReleaseNotes(pricer_core::update::notes_since(
                    &releases,
                    from.as_deref(),
                    &to,
                ))),
                Err(e) => tracing::warn!(error = %e, "release notes not fetched"),
            }
        });
    }

    /// Looks for a newer release a minute after start and then every
    /// [`CHECK_EVERY`](crate::self_update::CHECK_EVERY), and installs it
    /// over `exe`, while `settings()` (the contact email, and whether
    /// `auto_update` is on) allow. Ends once one is installed, or one
    /// couldn't be (it would only be downloaded again).
    pub fn auto_update(
        self: &Arc<Self>,
        settings: impl Fn() -> (String, bool) + Send + 'static,
        exe: PathBuf,
    ) {
        let worker = Arc::clone(self);
        // The schedule (and why it can't spin) is `every_while_allowed`'s.
        self.runtime.spawn(crate::self_update::every_while_allowed(
            std::time::Duration::from_secs(60),
            crate::self_update::CHECK_EVERY,
            settings,
            move |contact| {
                let worker = Arc::clone(&worker);
                let exe = exe.clone();
                async move {
                    let release = match pricer_net::update::latest(
                        &contact,
                        pricer_net::update::API_URL,
                    )
                    .await
                    {
                        Ok(Some(r))
                            if pricer_core::update::is_newer(&r.tag_name, pricer_net::VERSION) =>
                        {
                            r
                        }
                        Ok(_) => return true,
                        Err(e) => {
                            tracing::warn!(error = %e, "update check failed");
                            return true;
                        }
                    };
                    if pricer_core::update::exe_asset(&release).is_none() {
                        tracing::info!(version = %release.tag_name, "a newer release has no program to install");
                        return true;
                    }
                    match install(&contact, &release, exe).await {
                        Ok(()) => {
                            tracing::info!(version = %release.tag_name, "update installed; restarting when idle");
                            worker.send(ToUi::Installed {
                                version: release.tag_name,
                                asked: false,
                            });
                        }
                        Err(e) => tracing::warn!(error = %e, version = %release.tag_name, "update not installed"),
                    }
                    // Installed, or couldn't be (it would only be
                    // downloaded again): either way, no more checks.
                    false
                }
            },
        ));
    }

    /// Keeps the app's own copy of Path of Building up to date: a check 90 s
    /// after start (a few seconds with no copy yet, as nothing about builds
    /// works until it's in) and then every [`CHECK_EVERY`](crate::self_update::CHECK_EVERY),
    /// while `settings()` (the contact email, and whether `auto_update` is
    /// on) allow. Without a copy the
    /// first one is fetched then.
    pub fn auto_pob_update(
        self: &Arc<Self>,
        settings: impl Fn() -> (String, bool) + Send + 'static,
    ) {
        let worker = Arc::clone(self);
        self.runtime.spawn(crate::self_update::every_while_allowed(
            std::time::Duration::from_secs(if crate::pob_copy::in_use(&self.cache_dir).is_none() {
                3
            } else {
                90
            }),
            crate::self_update::CHECK_EVERY,
            settings,
            move |contact| {
                let worker = Arc::clone(&worker);
                async move {
                    run_pob_update(&worker, contact, false, false).await;
                    true
                }
            },
        ));
    }

    /// Fetches the app's first copy of PoB now (see [`Self::auto_pob_update`],
    /// which would only look again some minutes later).
    pub fn first_pob_copy(self: &Arc<Self>, contact: String) {
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            run_pob_update(&worker, contact, false, false).await;
        });
    }

    /// Fetches and checks PoB's newest release now (Settings' "Update"),
    /// even one held back.
    pub fn pob_update_now(self: &Arc<Self>, contact: String) {
        let worker = Arc::clone(self);
        self.runtime.spawn(async move {
            run_pob_update(&worker, contact, true, true).await;
        });
    }

    /// Stops live alert `alert`'s socket.
    pub fn stop_live(&self, alert: u64) {
        if let Some(handle) = self.lives.lock().unwrap().remove(&alert) {
            handle.abort();
        }
    }

    fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) {
        let handle = self.runtime.spawn(work);
        if let Some(old) = self.task.lock().unwrap().replace(handle) {
            old.abort();
        }
    }
}

/// Runs `work` as its own task and calls `failed` if that task panics.
/// Stopping the caller (aborting its task) stops `work` too.
async fn ended_even_if_it_fails(
    work: impl Future<Output = ()> + Send + 'static,
    failed: impl FnOnce(),
) {
    /// Aborts the inner task when the outer one is dropped (stopped).
    struct AbortOnDrop(tokio::task::AbortHandle);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let task = tokio::spawn(work);
    let _stop_with_me = AbortOnDrop(task.abort_handle());
    if let Err(e) = task.await
        && e.is_panic()
    {
        tracing::error!(error = %e, "a live alert's task failed");
        failed();
    }
}

/// Where live sockets open other than the real trade site: the stand-in,
/// only for `preview --live` (`stand_in`); `None` keeps the Pricer's own,
/// pathofexile.com, whatever stand-in the endpoints name.
fn live_base(stand_in: bool, endpoints: &pricer_net::pricer::Endpoints) -> Option<String> {
    stand_in.then(|| endpoints.trade.clone())
}

/// Whether a run is `preview --live`, the one case live sockets may open
/// at a stand-in (with a made-up session).
pub fn live_stand_in(job: Option<&super::Preview>) -> bool {
    job.is_some_and(|j| j.live)
}

/// Points the picture extractor at `game_dir` without waiting for it: a
/// picture being made holds it for an index load (seconds in a debug
/// build), and the caller is the UI thread saving the Settings. Busy, the
/// change is left for the next picture task. A panic while extracting (a
/// damaged game file) left it poisoned: it starts afresh, as only a cache.
fn point_item_art(store: &Mutex<ItemArt>, next: &Mutex<Option<String>>, game_dir: &str) {
    match store.try_lock() {
        Ok(mut art) => art.point_at(game_dir),
        Err(std::sync::TryLockError::Poisoned(p)) => *p.into_inner() = ItemArt::new(game_dir),
        Err(std::sync::TryLockError::WouldBlock) => {
            *next.lock().unwrap_or_else(PoisonError::into_inner) = Some(game_dir.to_owned());
        }
    }
}

/// Downloads `release`'s program and puts it in `exe`'s place.
async fn install(
    contact_email: &str,
    release: &pricer_core::update::Release,
    exe: PathBuf,
) -> Result<(), String> {
    let asset = pricer_core::update::exe_asset(release)
        .ok_or_else(|| format!("{} has no program to install", release.tag_name))?;
    let program = pricer_net::update::download(contact_email, asset)
        .await
        .map_err(|e| e.to_string())?;
    let shown = exe.display().to_string();
    tokio::task::spawn_blocking(move || crate::self_update::install(&exe, &program))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("couldn't replace {shown}: {e}"))
}

async fn load_craft(
    game_dir: String,
    email: String,
    cache_dir: PathBuf,
    pob_dir: Option<PathBuf>,
) -> Result<Arc<super::craft::Loaded>, String> {
    let game = {
        let cache_dir = cache_dir.clone();
        tokio::task::spawn_blocking(move || crate::craft_data::load(&game_dir, &cache_dir))
            .await
            .map_err(|e| e.to_string())?
    };
    let data = game.map_err(|e| format!("The game's files couldn't be read: {e:#}"))?;
    let client = pricer_net::coe::CoeClient::new(
        &email,
        &crate::craft_data::coe_url(),
        pricer_net::cache::DiskCache::new(cache_dir.join("coe")),
    )
    .map_err(|e| match e {
        NetError::NoContact => {
            "Set your contact email in Settings (tray icon) first: Craft of Exile's data is fetched with it."
                .to_owned()
        }
        e => e.to_string(),
    })?;
    let fetched = client
        .data()
        .await
        .map_err(|e| format!("Craft of Exile's data couldn't be fetched: {e}"))?;
    let kit = tokio::task::spawn_blocking(move || {
        let mut kit = pricer_core::craft::kit::Kit::new(data, fetched.data);
        if let Some(dir) = pob_dir {
            kit.uniques = crate::craft_data::pob_uniques(&dir);
            kit.data.blood = crate::craft_data::pob_blood(&dir);
        }
        kit
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(Arc::new(super::craft::Loaded {
        kit: Arc::new(kit),
        checked: fetched.checked_at,
        stale: fetched.stale,
    }))
}

/// One update of the app's PoB copy ([`crate::pob_copy::update`]), on a
/// blocking thread (the check runs PoB); what it does is told to the UI.
/// `asked`: by hand, so "already the newest" is said too.
async fn run_pob_update(worker: &Arc<Worker>, contact: String, force: bool, asked: bool) {
    // One at a time: whoever asks second has nothing to add.
    let Ok(_one) = worker.pob_updating.try_lock() else {
        return;
    };
    let handle = tokio::runtime::Handle::current();
    let cache = worker.cache_dir.clone();
    let w = Arc::clone(worker);
    let result = tokio::task::spawn_blocking(move || {
        let progress = |n: usize, total: usize| {
            if n == 0 || n.is_multiple_of(100) {
                w.send_pob_copy(format!(
                    "Fetching the build calculations: {n} of {total} files..."
                ));
            }
        };
        let check = |dir: &std::path::Path| {
            w.send_pob_copy("Checking the new build calculations...".to_owned());
            crate::pob_copy::check(dir, &cache)
        };
        crate::pob_copy::update(
            &handle,
            &contact,
            &cache,
            &crate::pob_copy::raw_base(),
            force,
            &check,
            &progress,
        )
    })
    .await;
    let first = matches!(
        &result,
        Ok(Ok(crate::pob_copy::Outcome::Switched { from: None, .. }))
    );
    let note = match result {
        Ok(Ok(outcome @ crate::pob_copy::Outcome::UpToDate { .. })) if !asked => {
            tracing::debug!(%outcome, "PoB copy");
            return;
        }
        Ok(Ok(outcome)) => {
            tracing::info!(%outcome, "PoB copy");
            format!("{outcome}.")
        }
        Ok(Err(e)) => {
            tracing::warn!(error = %format!("{e:#}"), "PoB copy not updated");
            format!("Couldn't update the build calculations: {e:#}")
        }
        Err(e) => format!("Couldn't update the build calculations: {e}"),
    };
    worker.send(ToUi::PobCopy { note, first });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_settings_save_doesnt_wait_for_a_picture_being_made() {
        let store = Arc::new(Mutex::new(ItemArt::new("")));
        let next = Mutex::new(None);
        // A picture being made: the extractor is held for a while.
        let (held_tx, held) = std::sync::mpsc::channel();
        let holder = Arc::clone(&store);
        let making = std::thread::spawn(move || {
            let _art = holder.lock().unwrap();
            held_tx.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_secs(2));
        });
        held.recv().unwrap();
        let started = std::time::Instant::now();
        point_item_art(&store, &next, r"D:\Games\PoE2");
        assert!(
            started.elapsed().as_millis() < 100,
            "{:?}",
            started.elapsed()
        );
        assert_eq!(next.lock().unwrap().as_deref(), Some(r"D:\Games\PoE2"));
        making.join().unwrap();
    }

    #[tokio::test]
    async fn a_failed_live_task_is_reported_and_stopping_stops_it() {
        // It panics: `failed` is called.
        let failed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&failed);
        ended_even_if_it_fails(async { panic!("socket bug") }, move || {
            flag.store(true, std::sync::atomic::Ordering::SeqCst)
        })
        .await;
        assert!(failed.load(std::sync::atomic::Ordering::SeqCst));

        // It ends: nothing more to say.
        let mut called = false;
        ended_even_if_it_fails(async {}, || called = true).await;
        assert!(!called);

        // Stopping the outer task (Stop, Forget) stops the inner one.
        let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
        let (started_tx, started) = tokio::sync::oneshot::channel::<()>();
        let outer = tokio::spawn(ended_even_if_it_fails(
            async move {
                let _held = tx; // dropped when this task is aborted
                started_tx.send(()).unwrap();
                std::future::pending::<()>().await;
            },
            || {},
        ));
        // The inner task is running (it holds `tx`) before the outer stops.
        started.await.unwrap();
        outer.abort();
        let _ = outer.await;
        let closed = tokio::time::timeout(std::time::Duration::from_secs(5), &mut rx).await;
        assert!(
            matches!(closed, Ok(Err(_))),
            "the inner task was dropped with the outer"
        );
    }

    #[test]
    fn only_preview_live_opens_live_sockets_at_a_stand_in() {
        let endpoints = pricer_net::pricer::Endpoints {
            trade: "http://127.0.0.1:8765".to_owned(),
            ninja: "http://127.0.0.1:8765".to_owned(),
        };
        assert_eq!(live_base(false, &endpoints), None, "the overlay");
        assert_eq!(
            live_base(true, &endpoints).as_deref(),
            Some("http://127.0.0.1:8765")
        );
        let job = |live| super::super::Preview {
            text: String::new(),
            out: std::path::PathBuf::new(),
            hover_row: None,
            at: (0, 0),
            screen: crate::screen::Screen::Main,
            bulk: false,
            search: false,
            hover_filler: false,
            live,
            market: None,
        };
        assert!(!live_stand_in(None), "the overlay has no preview job");
        assert!(!live_stand_in(Some(&job(false))));
        assert!(live_stand_in(Some(&job(true))));
    }
}
