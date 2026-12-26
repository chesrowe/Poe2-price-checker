//! The "My shop" window: everything the user has for sale, each asking
//! price judged against today's, with a better one where there is one; and
//! what left the shop since, asked about ("Did it sell?"), so that the
//! suggestions learn from real sales (`pricer_core::shop` has the rules
//! and the reasons).
//!
//! The trade site's limits shape it. A whole shop is far more searches than
//! a price check, and both draw on the same limits, so: nothing is sent
//! while the window is closed; the shop is read when it opens (if the last
//! reading is old) and then its items are priced one by one, half a minute
//! apart, dearest first, each kept half a day. As with the Market's gems
//! (`gem_scan`), every step is started by the app's own tick, so a closed
//! window simply stops and an opened one carries on.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, RichText, Ui};
use pricer_core::item::Rarity;
use pricer_core::price::{Money, age_text};
use pricer_core::shop::{self, Gone, Item, Judged, Reading, Shop, Shops, Verdict, Worth};
use pricer_core::trade::FetchResult;
use pricer_net::NetError;
use pricer_net::pricer::ShopQuote;
use serde_json::{Value, json};

use super::panel::{BAD, Failure, MUTED, PRICE, RISING};
use super::textures::Icons;

pub const WINDOW_TITLE: &str = "My shop";

/// The pause before the next item is priced: the pace the gem scan settled
/// on after faster ones drew penalties, and room for the user's own checks.
const PAUSE: Duration = pricer_core::kalguuran::PAUSE;
/// An item whose check failed is left this long, so that one the site
/// refuses neither holds up the others nor is asked for every minute.
const FAILED_WAIT: Duration = Duration::from_secs(3600);
/// After a failure that isn't one item's (the site is down).
const DOWN_WAIT: Duration = Duration::from_secs(5 * 60);

/// A request for the app to send.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// The shop of this account.
    Read(String),
    /// One item's price.
    Price(Box<FetchResult>),
}

/// Something pressed that only the app can do.
#[derive(Debug, Clone, PartialEq)]
pub enum Press {
    /// Open this page in the browser.
    Open(String),
    /// Keep this account name (empty: go by the sign-in).
    Account(String),
    Settings,
}

pub struct ShopWindow {
    pub open: bool,
    /// Whose shop: typed, or the account signed in. `None`: neither.
    account: Option<String>,
    /// The name box, and whether it is shown to change a known name.
    typed: String,
    changing: bool,
    /// The `league` setting the shop was last read with: another one is
    /// another shop.
    league: Option<String>,
    shops: Shops,
    /// The account and league shown.
    shown: Option<(String, String)>,
    /// A reading under way, for this account and league setting.
    reading: Option<(String, String)>,
    /// When the last reading was asked for, this run.
    read_at: Option<Instant>,
    failed: Option<Failure>,
    /// The item being priced.
    pricing: Option<String>,
    /// Items the user wants priced now, out of turn.
    wanted: Vec<String>,
    not_before: Option<Instant>,
    skip: HashMap<String, Instant>,
    pub pause: Duration,
    /// Whether requests may be sent: not from a harness or preview run on
    /// the real site (it would spend the user's quota).
    may_ask: bool,
    file: PathBuf,
    /// Whether what is learnt is written (not on a trial run over the
    /// user's own files).
    keep: bool,
    press: Option<Press>,
}

impl ShopWindow {
    pub fn new(cache_dir: &Path, scripted: bool, keep: bool) -> Self {
        let file = cache_dir.join(shop::FILE);
        let stand_in = crate::check::trade_is_a_stand_in();
        let shops = match std::fs::read_to_string(&file) {
            Ok(text) => Shops::from_json(&text).unwrap_or_else(|e| {
                // The user's own answers are in it: set aside, not lost.
                tracing::warn!(
                    error = e,
                    "the shop's file can't be read; kept as shop.json.bad"
                );
                if keep {
                    let _ = std::fs::rename(&file, file.with_extension("json.bad"));
                }
                Shops::default()
            }),
            Err(_) => Shops::default(),
        };
        Self {
            open: false,
            account: None,
            typed: String::new(),
            changing: false,
            league: None,
            shops,
            shown: None,
            reading: None,
            read_at: None,
            failed: None,
            pricing: None,
            wanted: Vec::new(),
            not_before: None,
            skip: HashMap::new(),
            pause: if stand_in { Duration::ZERO } else { PAUSE },
            may_ask: !scripted || stand_in,
            file,
            keep,
            press: None,
        }
    }

    /// Whose shop and which league, from the app, each frame it is open.
    pub fn configure(&mut self, account: Option<String>, league: &str) {
        if self.account != account || self.league.as_deref() != Some(league) {
            // Another shop: shown as last read, then read.
            let last = account.as_deref().and_then(|a| self.shops.latest(a));
            self.shown = last
                .filter(|s| league.is_empty() || s.league == league)
                .map(|s| (s.account.clone(), s.league.clone()));
            self.account = account;
            self.league = Some(league.to_owned());
            self.read_at = None;
            self.failed = None;
            self.not_before = None;
            self.wanted.clear();
        }
    }

    pub fn knows_account(&self) -> bool {
        self.account.is_some()
    }

    /// The name box is on screen, so the window must be able to take the
    /// keyboard.
    pub fn typing(&self) -> bool {
        self.account.is_none() || self.changing
    }

    fn shop(&self) -> Option<&Shop> {
        let (account, league) = self.shown.as_ref()?;
        self.shops
            .shops
            .iter()
            .find(|s| s.account == *account && s.league == *league)
    }

    fn shop_mut(&mut self) -> Option<&mut Shop> {
        let (account, league) = self.shown.as_ref()?;
        self.shops
            .shops
            .iter_mut()
            .find(|s| s.account == *account && s.league == *league)
    }

    /// Whether the shop is due to be read: asked for (`read_at` cleared
    /// and nothing kept that is fresh), or the last reading is old.
    fn read_due(&self, now: SystemTime) -> bool {
        if let Some(at) = self.read_at {
            return at.elapsed() >= shop::READ_AGAIN;
        }
        // Not asked this run: what was kept may still be fresh.
        let since_epoch = now
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.shop()
            .is_none_or(|s| since_epoch.saturating_sub(s.read) >= shop::READ_AGAIN.as_secs())
    }

    /// The request to send now, if any (marked as asked for).
    pub fn next_ask(&mut self, now: SystemTime) -> Option<Ask> {
        if !self.open || !self.may_ask || self.reading.is_some() || self.pricing.is_some() {
            return None;
        }
        let account = self.account.clone()?;
        // What the user pressed for goes ahead of the pause, as a price
        // check does; the limiter refuses it if it must.
        let pressed = !self.wanted.is_empty();
        if !pressed && self.not_before.is_some_and(|at| Instant::now() < at) {
            return None;
        }
        if self.read_due(now) {
            self.reading = Some((account.clone(), self.league.clone().unwrap_or_default()));
            self.read_at = Some(Instant::now());
            return Some(Ask::Read(account));
        }
        let at = Instant::now();
        self.skip.retain(|_, until| *until > at);
        while let Some(id) = self.wanted.pop() {
            let found = self
                .shop()
                .and_then(|s| s.items.iter().find(|i| i.listing.id == id))
                .map(|i| i.listing.clone());
            if let Some(listing) = found {
                self.pricing = Some(id);
                return Some(Ask::Price(Box::new(listing)));
            }
        }
        let listing = self
            .shop()?
            .next(now, |id| self.skip.contains_key(id))?
            .listing
            .clone();
        self.pricing = Some(listing.id.clone());
        Some(Ask::Price(Box::new(listing)))
    }

    /// When to look again (an idle overlay doesn't redraw by itself).
    pub fn wake(&self) -> Option<Duration> {
        if !self.open || !self.may_ask || self.account.is_none() {
            return None;
        }
        // The ages and a countdown shown move on meanwhile.
        let most = if self.failed.as_ref().is_some_and(Failure::counting) {
            Duration::from_secs(1)
        } else {
            Duration::from_secs(30)
        };
        let left = self
            .not_before
            .map(|at| at.saturating_duration_since(Instant::now()))
            .filter(|d| !d.is_zero());
        Some(left.unwrap_or(most).min(most))
    }

    /// The shop read, or why not.
    pub fn read(
        &mut self,
        account: &str,
        league: &str,
        result: Result<ShopQuote, NetError>,
        now: SystemTime,
    ) {
        // Of an account or league changed since: the right one is asked
        // for next.
        let current =
            self.account.as_deref() == Some(account) && self.league.as_deref() == Some(league);
        self.reading = None;
        if !current {
            return;
        }
        match result {
            Ok(quote) => {
                if quote.others > 0 {
                    tracing::warn!(
                        others = quote.others,
                        "the shop search showed other sellers"
                    );
                }
                self.failed = quote.stopped.map(Failure::new);
                self.shown = Some((account.to_owned(), quote.league.clone()));
                let shop = self.shops.of(account, &quote.league);
                // Found under another spelling of the name: that one is it.
                shop.account = account.to_owned();
                shop.update(
                    Reading {
                        listings: quote.listings,
                        missing: quote.missing,
                        divine: quote.divine,
                    },
                    now,
                );
                self.save();
            }
            Err(e) => self.refused(&e),
        }
    }

    /// An item priced, or why not.
    pub fn priced(
        &mut self,
        id: &str,
        result: Result<(Option<Worth>, Option<String>), NetError>,
        now: SystemTime,
    ) {
        if self.pricing.as_deref() == Some(id) {
            self.pricing = None;
        }
        match result {
            Ok((worth, url)) => {
                self.failed = None;
                // By its id, so a shop changed to meanwhile ignores it.
                if let Some(s) = self.shop_mut() {
                    s.priced(id, worth, url, now);
                }
                self.not_before = Some(Instant::now() + self.pause);
                self.save();
            }
            Err(e) => {
                let waits = matches!(
                    e,
                    NetError::RateLimited { .. }
                        | NetError::Penalized { .. }
                        | NetError::FailedRecently { .. }
                );
                if !waits {
                    self.skip
                        .insert(id.to_owned(), Instant::now() + FAILED_WAIT);
                }
                self.refused(&e);
            }
        }
    }

    /// A request failed: nothing more is sent until the wait it names is
    /// over (rule 4: never retried in a loop).
    fn refused(&mut self, e: &NetError) {
        let wait = match e {
            NetError::RateLimited { retry_in }
            | NetError::Penalized { retry_in, .. }
            | NetError::FailedRecently { retry_in, .. } => *retry_in + self.pause,
            _ => DOWN_WAIT,
        };
        self.not_before = Some(Instant::now() + wait);
        self.failed = Some(Failure::of(e));
    }

    fn save(&self) {
        if !self.keep {
            return;
        }
        let written = serde_json::to_vec(&self.shops)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| crate::config_file::write_atomically(&self.file, &bytes));
        if let Err(e) = written {
            tracing::warn!(error = format!("{e:#}"), "the shop couldn't be kept");
        }
    }

    /// What was pressed, for the app.
    pub fn take_press(&mut self) -> Option<Press> {
        self.press.take()
    }

    /// Whether nothing is under way or about to be (a harness's "ready").
    pub fn settled(&self) -> bool {
        let now = SystemTime::now();
        let waiting = self.not_before.is_some_and(|at| Instant::now() < at);
        self.reading.is_none()
            && self.pricing.is_none()
            && (self.account.is_none()
                || !self.may_ask
                || waiting
                || !(self.read_due(now)
                    || self
                        .shop()
                        .is_some_and(|s| s.next(now, |id| self.skip.contains_key(id)).is_some())))
    }

    /// The window's state, for the harness.
    pub fn state(&self) -> Value {
        let now = SystemTime::now();
        let shop = self.shop();
        json!({
            "open": self.open,
            "account": self.account,
            "league": shop.map(|s| &s.league),
            "failed": self.failed.as_ref().map(Failure::text),
            "missing": shop.map(|s| s.missing),
            "items": shop.map(|s| s.judged(now).iter().map(|(i, j)| json!({
                "id": i.listing.id,
                "title": i.title(),
                "ask": i.ask,
                "worth": i.worth.clone().flatten(),
                "verdict": j.verdict,
                "suggest": j.suggest,
            })).collect::<Vec<_>>()),
            "gone": shop.map(|s| s.gone.iter().map(|g| g.item.title()).collect::<Vec<_>>()),
            "sales": shop.map(|s| &s.sales),
        })
    }
}

/// The window's least size, in points.
pub const MIN_SIZE: [f32; 2] = [320.0, 220.0];

/// Draws the window; a drag begun on its bar or an edge, for the app to
/// follow (it doesn't take the keyboard, so Windows won't move it).
pub fn window(
    ctx: &egui::Context,
    s: &mut ShopWindow,
    icons: &mut Icons,
    fold: &mut super::title_bar::Fold,
) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard.
        .with_active(false)
        .with_inner_size([480.0, 600.0])
        .with_min_inner_size(fold.least(MIN_SIZE));
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("shop"),
            builder,
            |ui, _class| {
                let bar = super::title_bar::show(ui, WINDOW_TITLE, fold);
                if bar.closed {
                    s.open = false;
                    return;
                }
                if bar.folded {
                    return;
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    super::look::across(ui, |ui| contents(ui, s, icons, f32::INFINITY))
                });
                super::title_bar::resize_edges(ui);
            },
        )
    });
    hold
}

/// What a row's buttons were pressed for.
enum Used {
    PriceAgain(String),
    Open(String),
    Answer(String, bool),
}

/// The window's contents: in its window, or in the panel for a harness
/// run. The list is at most `height` tall.
pub fn contents(ui: &mut Ui, s: &mut ShopWindow, icons: &mut Icons, height: f32) {
    if s.typing() {
        name_box(ui, s);
        return;
    }
    let now = SystemTime::now();
    head(ui, s, icons, now);
    if let Some(f) = &s.failed {
        ui.colored_label(BAD, f.text());
    }
    let Some(shop) = s.shop() else {
        if s.failed.is_none() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Looking up what you have for sale...");
            });
        }
        return;
    };
    if shop.missing > 0 {
        ui.label(
            RichText::new(format!(
                "{} more couldn't be read, so nothing is taken for sold this time.",
                shop.missing
            ))
            .color(MUTED),
        );
    }
    let mut used = None;
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if !shop.gone.is_empty() {
                super::look::separator(ui);
                ui.label(RichText::new("Did these sell?").strong().size(16.0).color(PRICE))
                    .on_hover_text(
                        "They left your shop. A sale is a real price, so your answers make the suggestions here better",
                    );
                for g in shop.gone.iter().rev() {
                    gone(ui, shop, g, icons, &mut used);
                }
            }
            if shop.items.is_empty() {
                super::look::separator(ui);
                ui.label("Nothing for sale.");
                ui.label(
                    RichText::new("An item just put up can take a few minutes to show.")
                        .color(MUTED),
                );
            }
            let mut heading = None;
            for (item, judged) in shop.judged(now) {
                if heading != Some(judged.verdict) {
                    heading = Some(judged.verdict);
                    super::look::separator(ui);
                    let text = RichText::new(judged.verdict.label()).strong().size(16.0);
                    ui.label(text.color(colour(judged.verdict)));
                }
                let working = s.pricing.as_deref() == Some(&item.listing.id);
                row(ui, shop, item, judged, working, icons, now, &mut used);
            }
            if let Some((share, sales)) = shop.lean() {
                super::look::separator(ui);
                ui.label(RichText::new(lean_text(share, sales)).small().color(MUTED));
            }
        });
    match used {
        Some(Used::PriceAgain(id)) => {
            s.skip.remove(&id);
            s.wanted.push(id);
        }
        Some(Used::Open(url)) => s.press = Some(Press::Open(url)),
        Some(Used::Answer(id, sold)) => {
            if let Some(shop) = s.shop_mut() {
                shop.answer(&id, sold);
            }
            s.save();
        }
        None => {}
    }
}

/// Whose shop it is, when the app doesn't know (or is told another).
fn name_box(ui: &mut Ui, s: &mut ShopWindow) {
    ui.label("Whose shop? Type your account name, with its number:");
    let mut enter = false;
    ui.horizontal(|ui| {
        let edit = ui.add(
            egui::TextEdit::singleline(&mut s.typed)
                .hint_text("Name#1234")
                .desired_width(180.0),
        );
        enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        // The number is part of the name: without it the site finds nobody,
        // which would look like an empty shop.
        let whole = whole_name(&s.typed);
        if ui
            .add_enabled(whole, egui::Button::new("Show it"))
            .clicked()
            || (enter && whole)
        {
            s.press = Some(Press::Account(s.typed.trim().to_owned()));
            s.changing = false;
        }
        if s.changing && ui.button("Cancel").clicked() {
            s.changing = false;
        }
    });
    ui.horizontal_wrapped(|ui| {
        if s.changing {
            if ui.button("Use the account signed in").clicked() {
                s.press = Some(Press::Account(String::new()));
                s.changing = false;
            }
        } else {
            ui.label(
                RichText::new("Or sign in to GGG in Settings, and it is found by itself.")
                    .color(MUTED),
            );
            if ui.small_button("Open Settings").clicked() {
                s.press = Some(Press::Settings);
            }
        }
    });
}

/// `Name#1234`.
fn whole_name(name: &str) -> bool {
    name.trim().rsplit_once('#').is_some_and(|(n, number)| {
        !n.trim().is_empty() && !number.is_empty() && number.chars().all(|c| c.is_ascii_digit())
    })
}

/// The first lines: whose shop, how much is in it, when it was read.
fn head(ui: &mut Ui, s: &mut ShopWindow, icons: &mut Icons, now: SystemTime) {
    let account = s.account.clone().unwrap_or_default();
    let mut read_again = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(&account).strong());
        if ui
            .small_button("Change")
            .on_hover_text("Show another account's shop")
            .clicked()
        {
            s.typed.clone_from(&account);
            s.changing = true;
        }
        if s.reading.is_some() {
            ui.spinner();
            ui.label(RichText::new("reading...").color(MUTED));
        } else if let Some(shop) = s.shop() {
            let ago = now
                .duration_since(SystemTime::UNIX_EPOCH + Duration::from_secs(shop.read))
                .unwrap_or_default();
            let ago = match age_text(ago) {
                t if t == "now" => "just now".to_owned(),
                t => format!("{t} ago"),
            };
            ui.label(RichText::new(format!("read {ago}")).color(MUTED));
            read_again = ui
                .small_button("Read again")
                .on_hover_text("Look at the trade site for what you have for sale now")
                .clicked();
        }
    });
    if let Some(shop) = s.shop().filter(|s| !s.items.is_empty()) {
        let all: f64 = shop.items.iter().filter_map(|i| i.ask).sum();
        let left = shop.items.iter().filter(|i| i.worth.is_none()).count();
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{} for sale, asking", shop.items.len()));
            super::panel::money(ui, icons, &shop.shown(all), PRICE, None);
            ui.label("in all.");
            if left > 0 {
                ui.label(RichText::new(format!("{left} still to price.")).color(MUTED))
                    .on_hover_text(
                        "One every half minute while this window is open, to leave the trade site's limits to your own price checks",
                    );
            }
        });
    }
    if read_again {
        // A pressed button is one reading now, unless a wait is on.
        s.read_at = Instant::now().checked_sub(shop::READ_AGAIN);
        if s.read_at.is_none()
            && let Some(shop) = s.shop_mut()
        {
            // A PC up for less than that long has no such instant.
            shop.read = 0;
        }
        if s.failed.is_none() {
            s.not_before = None;
        }
    }
}

fn colour(v: Verdict) -> egui::Color32 {
    match v {
        Verdict::TooCheap | Verdict::TooDear => BAD,
        Verdict::Sitting => PRICE,
        Verdict::Fine => RISING,
        Verdict::Worthless | Verdict::Unknown | Verdict::Waiting => MUTED,
    }
}

/// How sales move the suggestions, in words.
fn lean_text(share: f64, sales: usize) -> String {
    let off = ((share - 1.0) * 100.0).round();
    if off == 0.0 {
        return format!("Your last {sales} sales went for about what the app says.");
    }
    let side = if off < 0.0 { "under" } else { "over" };
    format!(
        "Your last {sales} sales went for about {:.0}% {side} the app's figure, so these suggestions are moved to match.",
        off.abs()
    )
}

/// The item's picture, name (its mods in a hover) and asking price.
fn item_line(ui: &mut Ui, shop: &Shop, item: &Item, icons: &mut Icons) {
    let listed = &item.listing.item;
    let side = 28.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    let rarity = listed
        .rarity
        .as_deref()
        .or(listed.frame_type_id.as_deref())
        .unwrap_or("Normal");
    let art = pricer_core::inventory::art(
        &listed.name,
        Some(&listed.base_type),
        Some(&rarity.to_uppercase()),
    );
    if let Some(t) = art.and_then(|a| super::gem_icons::art_texture(ui.ctx(), &a)) {
        let size = t.resolution_vec2();
        let fit = (rect.width() / size.x).min(rect.height() / size.y);
        let at = egui::Rect::from_center_size(rect.center(), size * fit);
        egui::Image::new(&t).paint_at(ui, at);
    }
    let details = listed.details();
    let name =
        RichText::new(&details.title).color(super::look::dress(&Rarity::from_text(rarity)).colour);
    let label = ui.label(name);
    if !details.mods.is_empty() {
        label.on_hover_ui(|ui| {
            for m in &details.mods {
                ui.label(&m.text);
            }
        });
    }
    match (item.ask, &item.listing.listing.price) {
        // As the seller wrote it, not as it converts.
        (_, Some(p)) => {
            let asked = Money {
                amount: p.amount,
                currency: p.currency.clone(),
            };
            super::panel::money(ui, icons, &asked, PRICE, None);
        }
        (Some(ask), None) => {
            super::panel::money(ui, icons, &shop.shown(ask), PRICE, None);
        }
        (None, None) => {
            ui.label(RichText::new("no price").color(MUTED));
        }
    }
}

/// An item that left the shop, and the question.
fn gone(ui: &mut Ui, shop: &Shop, g: &Gone, icons: &mut Icons, used: &mut Option<Used>) {
    let id = &g.item.listing.id;
    ui.push_id(("gone", id), |ui| {
        ui.horizontal_wrapped(|ui| {
            item_line(ui, shop, &g.item, icons);
            if ui.button("Sold").clicked() {
                *used = Some(Used::Answer(id.clone(), true));
            }
            if ui
                .button("Not sold")
                .on_hover_text("You took it out, or used it")
                .clicked()
            {
                *used = Some(Used::Answer(id.clone(), false));
            }
        });
    });
}

/// An item for sale: what it asks, for how long, what it is worth and what
/// to ask instead.
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut Ui,
    shop: &Shop,
    item: &Item,
    judged: Judged,
    working: bool,
    icons: &mut Icons,
    now: SystemTime,
    used: &mut Option<Used>,
) {
    let id = &item.listing.id;
    let secs = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    ui.push_id(id, |ui| {
        ui.horizontal_wrapped(|ui| item_line(ui, shop, item, icons));
        ui.indent("more", |ui| {
            if let Some(suggest) = judged.suggest {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Ask").strong());
                    super::panel::money(ui, icons, &shop.shown(suggest), RISING, None);
                    ui.label(RichText::new("instead").strong());
                })
                .response
                .on_hover_text("Change it in the game, in your shop tab: the app only looks");
            }
            ui.horizontal_wrapped(|ui| {
                let mut facts = vec![match age_text(item.up_for(secs)) {
                    t if t == "now" => "just put up".to_owned(),
                    t => format!("up for {t}"),
                }];
                if let Some(tab) = &item.listing.listing.stash
                    && !tab.name.trim().is_empty()
                {
                    facts.push(format!("in \"{}\"", tab.name.trim()));
                }
                match &item.worth {
                    None => {}
                    Some(None) => facts.push("nothing like it to compare".to_owned()),
                    Some(Some(w)) => facts.push(worth_text(shop, w)),
                }
                ui.label(RichText::new(facts.join(" · ")).small().color(MUTED));
                if working {
                    ui.spinner();
                } else if ui
                    .small_button("Price again")
                    .on_hover_text("A trade search for this item now")
                    .clicked()
                {
                    *used = Some(Used::PriceAgain(id.clone()));
                }
                if let Some(url) = &item.url
                    && ui
                        .small_button("Compare")
                        .on_hover_text("Open the search it was priced by on the trade site")
                        .clicked()
                {
                    *used = Some(Used::Open(url.clone()));
                }
            });
        });
        ui.add_space(4.0);
    });
}

/// "sells at 40 to 50 ex (7 sellers)".
fn worth_text(shop: &Shop, w: &Worth) -> String {
    let (fast, fair) = (shop.shown(w.fast), shop.shown(w.fair));
    let price = if fast == fair {
        format!("{fair}")
    } else {
        format!("{fast} to {fair}")
    };
    let how = if w.at_least {
        "worth at least"
    } else if w.unsure {
        "worth roughly"
    } else {
        "worth"
    };
    format!("{how} {price} ({})", w.basis)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quote(ids: &[&str]) -> ShopQuote {
        let listing = |id: &&str| {
            let v = json!({
                "id": id,
                "listing": { "price": { "amount": 5.0, "currency": "exalted" } },
                "item": { "typeLine": "Ruby Ring", "baseType": "Ruby Ring", "ilvl": id.len() },
            });
            (serde_json::from_value(v).unwrap(), Some(5.0))
        };
        ShopQuote {
            league: "L".into(),
            listings: ids.iter().map(listing).collect(),
            divine: Some(200.0),
            total: ids.len() as u64,
            missing: 0,
            others: 0,
            stopped: None,
        }
    }

    fn opened(dir: &Path) -> ShopWindow {
        let mut s = ShopWindow::new(dir, false, true);
        s.pause = Duration::ZERO;
        s.open = true;
        s.configure(Some("Me#1".into()), "");
        s
    }

    /// Nothing is sent while the window is closed, or for no account; then
    /// the shop once, then an item at a time.
    #[test]
    fn the_shop_is_read_then_priced_one_item_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let mut s = opened(dir.path());
        s.open = false;
        assert_eq!(s.next_ask(now), None);
        s.open = true;
        assert_eq!(s.next_ask(now), Some(Ask::Read("Me#1".into())));
        assert_eq!(s.next_ask(now), None, "one at a time");
        s.read("Me#1", "", Ok(quote(&["a", "bb"])), now);
        for id in ["a", "bb"] {
            let Some(Ask::Price(l)) = s.next_ask(now) else {
                panic!("an item to price");
            };
            assert_eq!(l.id, id);
            assert_eq!(s.next_ask(now), None);
            s.priced(id, Ok((None, None)), now);
        }
        assert_eq!(s.next_ask(now), None);
        assert!(s.settled());
        // Opened again soon after, the kept reading does.
        let mut again = opened(dir.path());
        assert_eq!(again.next_ask(now), None);
        assert_eq!(again.shop().unwrap().items.len(), 2);
    }

    /// A refused request stops them all until its wait is over; an item
    /// that fails is left for the others.
    #[test]
    fn a_refusal_is_waited_out() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let mut s = opened(dir.path());
        s.next_ask(now);
        s.read("Me#1", "", Ok(quote(&["a", "bb"])), now);
        s.next_ask(now);
        let limited = NetError::RateLimited {
            retry_in: Duration::from_secs(60),
        };
        s.priced("a", Err(limited), now);
        assert_eq!(s.next_ask(now), None);
        s.not_before = None;
        assert!(matches!(s.next_ask(now), Some(Ask::Price(l)) if l.id == "a"));
        let refused = NetError::Status {
            service: "trade",
            status: 400,
        };
        s.priced("a", Err(refused), now);
        assert_eq!(s.next_ask(now), None);
        s.not_before = None;
        assert!(matches!(s.next_ask(now), Some(Ask::Price(l)) if l.id == "bb"));
    }

    /// An answer for an account no longer shown is dropped, and the one
    /// shown is asked for.
    #[test]
    fn another_account_s_answer_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let mut s = opened(dir.path());
        s.next_ask(now);
        s.configure(Some("Other#2".into()), "");
        s.read("Me#1", "", Ok(quote(&["a"])), now);
        assert!(s.shop().is_none());
        assert_eq!(s.next_ask(now), Some(Ask::Read("Other#2".into())));
    }

    /// A trial run over the user's own files writes nothing, and a file
    /// that can't be read is set aside, not written over.
    #[test]
    fn the_kept_sales_are_never_lost() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(shop::FILE);
        std::fs::write(&file, "{ not json").unwrap();
        ShopWindow::new(dir.path(), false, false);
        assert!(file.exists());
        ShopWindow::new(dir.path(), false, true);
        assert!(dir.path().join("shop.json.bad").exists());
    }

    #[test]
    fn a_name_needs_its_number() {
        assert!(whole_name(" Me#1234 "));
        for bad in ["Me", "Me#", "#12", "Me#12a"] {
            assert!(!whole_name(bad), "{bad}");
        }
    }
}
