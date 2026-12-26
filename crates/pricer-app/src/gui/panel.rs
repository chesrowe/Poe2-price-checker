//! What the price panel shows, drawn with egui. Buttons don't act here: they
//! return what was asked for, and the app does it.

use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::ParsedItem;
use pricer_core::bulk::BulkOffer;
use pricer_core::config::ListingStatus;
use pricer_core::estimate::{Confidence, Estimate};
use pricer_core::filler::{Filler, Removal};
use pricer_core::item::Rarity;
use pricer_core::map_effect::{MapEffect, RowEffect};
use pricer_core::pob::{CalcAnswer, CalcSlot, Yours};
use pricer_core::price::{Listing, Money, Seller, age_text, amount_text};
use pricer_core::query::{Listed, MinFilter, PriceIn, QueryPlan};
use pricer_core::route::{Route, route};
use pricer_core::triage::{Call, Triage};
use pricer_core::versus::{Verdict, Versus};
use pricer_core::waystone::{Check, Mark};
use pricer_net::error::NetError;
use pricer_net::pricer::{BulkQuote, NinjaQuote, TradeQuote};

use super::textures::Icons;

pub const WIDTH: f32 = 460.0;
pub(super) const MUTED: Color32 = Color32::from_gray(140);
pub(super) const PRICE: Color32 = Color32::from_rgb(232, 196, 104);
pub(super) const BAD: Color32 = Color32::from_rgb(230, 110, 100);

pub enum Content {
    Pricing,
    /// poe.ninja's price, and the bulk exchange's offers once asked for.
    Ninja {
        quote: Box<NinjaQuote>,
        bulk: Bulk,
        /// The bulk exchange's sellers must have at least this many (0: any).
        min_stock: u32,
        /// "Search exact rolls" (a unique) is running.
        searching: bool,
        /// Why the last "Search exact rolls" found nothing to show.
        failed: Option<Failure>,
    },
    /// A trade search not sent yet: its filters, waiting for Search.
    Planned {
        plan: Box<QueryPlan>,
        searching: bool,
        /// Why the last Search failed or was refused: shown above the
        /// filters, which stay as edited.
        failed: Option<Failure>,
    },
    /// A trade search, with the plan as the user is editing it.
    Trade {
        quote: Box<TradeQuote>,
        plan: Box<QueryPlan>,
        searching: bool,
        /// Why the last Search failed or was refused: shown above the
        /// filters; the listings found before stay.
        failed: Option<Failure>,
    },
    Error(Failure),
    /// "Market at a glance" in the panel (only `preview --market` and the
    /// harness do this).
    Market,
    /// The crafting simulator in the panel (only the harness and preview
    /// do this; the overlay opens its window).
    Craft,
    /// The crafting advisor in the panel (the same).
    Advisor,
    /// The campaign tracker in the panel (only the harness does this).
    Campaign,
    /// The Loot filter window in the panel (only the harness does this).
    LootFilter,
    /// The Trader (PoB's "Trade for these items"), for a harness run.
    Trader,
    /// Progress's screens from the game's log (`road::Tab`), for a harness
    /// run.
    Road,
    /// The note after a death, for a harness run.
    DeathNote,
    /// The upgrade watch's note, for a harness run.
    UpgradeNote,
    /// The flip finder's note, for a harness run.
    FlipNote,
    /// The menu button's list in the panel (only the harness does this).
    Menu,
    /// The "Ask Claude" window, for a harness run.
    Ask,
    /// The Check-up window, for a harness run.
    Checkup,
    /// The Character window, for a harness run.
    Sheet,
    /// The Calcs window, for a harness run.
    Calcs,
    /// The Skill rotation window, for a harness run.
    Rotation,
    /// The Configuration window, for a harness run.
    PobConfig,
    /// The Skills window, for a harness run.
    Skills,
    /// The Items window, for a harness run.
    Items,
    /// The passive tree window, for a harness run.
    Tree,
    /// The Build window, for a harness run.
    Build,
    /// The build optimizer's window, for a harness run.
    Optimizer,
    /// The Settings in the panel (only the harness does this).
    Settings,
    /// A word from the app (it was updated), with a link; closes by itself
    /// at `until`.
    Notice {
        text: String,
        url: Option<String>,
        /// What the releases it brought changed (empty until GitHub says).
        notes: Vec<pricer_core::update::Notes>,
        until: Instant,
    },
}

/// A request that failed or was refused, as the panel says it.
pub struct Failure {
    pub message: String,
    pub retry_at: Option<Instant>,
    /// The site itself blocked requests (a penalty), as opposed to the
    /// app pacing itself under its limits.
    pub blocked: bool,
}

impl Failure {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retry_at: None,
            blocked: false,
        }
    }

    /// A network error, with its wait when it has one.
    pub fn of(e: &NetError) -> Self {
        let (retry_at, blocked) = match e {
            NetError::RateLimited { retry_in } => (Some(Instant::now() + *retry_in), false),
            NetError::Penalized { retry_in, .. } => (Some(Instant::now() + *retry_in), true),
            _ => (None, false),
        };
        Self {
            message: e.to_string(),
            retry_at,
            blocked,
        }
    }

    /// What the panel says now: a wait counts down.
    pub fn text(&self) -> String {
        match self.retry_at {
            Some(at) => {
                let left = at.saturating_duration_since(Instant::now()).as_secs();
                if left > 0 && self.blocked {
                    format!(
                        "The trade site blocked requests (it counted too many): \
                         nothing is sent for {left}s"
                    )
                } else if left > 0 {
                    format!("Rate limited, try again in {left}s")
                } else {
                    "You can try again now.".to_owned()
                }
            }
            None => self.message.clone(),
        }
    }

    /// Whether a countdown is on, so the panel is drawn again.
    pub fn counting(&self) -> bool {
        self.retry_at.is_some()
    }
}

fn failure(ui: &mut Ui, failed: Option<&Failure>) {
    if let Some(f) = failed {
        ui.label(RichText::new(f.text()).color(BAD));
    }
}

/// The bulk exchange's offers for a stackable priced by poe.ninja.
pub enum Bulk {
    NotAsked,
    Asking,
    Got {
        quote: Box<BulkQuote>,
        /// The currency group shown.
        tab: usize,
    },
    Failed(String),
}

/// What a click on the panel asks for.
pub enum Action {
    Search(Box<QueryPlan>),
    SearchExact,
    /// The bulk exchange's offers for the item.
    Bulk,
    Open(String),
    /// Watch the trade search shown for new listings (a live alert).
    LiveAlert,
    /// Mark a waystone mod (by its lines' templates) to avoid, to want, or
    /// neither.
    MarkWaystone(Vec<String>, Option<Mark>),
    /// Open the Market's Stash search tab, on waystones.
    StashSearch,
    /// Open the item in the crafting simulator.
    Craft,
    /// Import the character into the PoB build now (signed in), or open
    /// the Settings to sign in.
    ImportPob,
    /// Write the build's plan (edits not saved) to its file.
    SavePlan,
    /// Drop the build's plan: back to the build as its file has it.
    DropPlan,
    /// Tell PoB's numbers by this skill of the build (empty: the build's
    /// own main skill), kept in the config.
    PobSkill(String),
    Close,
}

/// The PoB import, as the panel shows it beside the build's gear.
#[derive(Default)]
pub struct PobImport {
    /// Signed in to GGG: the button imports; else it opens the Settings.
    pub signed_in: bool,
    /// An import (or sign-in) is running.
    pub busy: bool,
    /// Why the last import failed.
    pub failed: Option<String>,
    /// The build has a plan (edits not saved): PoB's numbers include it.
    pub plan: bool,
    /// Why the last save or drop of the plan failed.
    pub plan_failed: Option<String>,
}

/// The build's plan, beside its note: Save or Drop, when clicked.
fn plan_line(ui: &mut Ui, import: &PobImport) -> Option<Action> {
    if !import.plan {
        return None;
    }
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("This build has planned changes not saved; the numbers include them.")
                .small()
                .color(egui::Color32::from_rgb(232, 196, 104)),
        )
        .on_hover_text(
            "Changes made in the app and kept as a plan: the build's file doesn't have them \
             yet, and the import waits while they're open.",
        );
        if ui
            .small_button("Save plan")
            .on_hover_text("Write them to the build's file (the old one is kept in the cache)")
            .clicked()
        {
            action = Some(Action::SavePlan);
        }
        if ui
            .small_button("Drop plan")
            .on_hover_text("Forget them: back to the build as its file has it")
            .clicked()
        {
            action = Some(Action::DropPlan);
        }
    });
    if let Some(why) = &import.plan_failed {
        ui.add(
            egui::Label::new(
                RichText::new(why)
                    .small()
                    .color(egui::Color32::from_rgb(232, 196, 104)),
            )
            .wrap(),
        );
    }
    action
}

/// "Import from game" beside the build's note: true when clicked.
fn import_button(ui: &mut Ui, import: &PobImport) -> bool {
    if import.busy {
        ui.spinner();
        ui.label(RichText::new("Importing...").small().color(MUTED));
        return false;
    }
    let button = ui.small_button("Import from game");
    if import.signed_in {
        button.on_hover_text(
            "Import your character's items, skills and passive tree into this build now, \
             then compare again",
        )
    } else {
        button.on_hover_text("Sign in to GGG in Settings first (Character import)")
    }
    .clicked()
}

/// Path of Building's own answer for the item, as the panel has it.
pub enum PobCalc {
    Asking,
    Got(Box<CalcAnswer>),
    Failed(String),
}

impl PobCalc {
    /// For the harness's state: `"asking"`, PoB's answer, or `{failed}`.
    pub fn json(&self) -> serde_json::Value {
        match self {
            PobCalc::Asking => serde_json::json!("asking"),
            PobCalc::Got(a) => serde_json::json!(a),
            PobCalc::Failed(e) => serde_json::json!({ "failed": e }),
        }
    }
}

/// What a waystone's mods do to the character: PoB's answer, or its wait.
pub struct MapCheck {
    /// The ask's id: an answer to an older one isn't this one's.
    pub id: u64,
    pub asked: pricer_core::map_effect::Asked,
    pub effect: Option<Result<MapEffect, String>>,
}

impl MapCheck {
    pub fn asking(&self) -> bool {
        self.effect.is_none()
    }

    pub fn answered(&mut self, answer: crate::build_asks::Reply) {
        let answer = crate::build_asks::answer_of!(answer, MapEffect);
        self.effect = Some(answer.and_then(|a| MapEffect::new(&self.asked, &a)));
    }

    /// For the harness's state: `"asking"`, the effect, or `{failed}`.
    pub fn json(&self) -> serde_json::Value {
        match &self.effect {
            None => serde_json::json!("asking"),
            Some(Ok(e)) => serde_json::json!(e),
            Some(Err(e)) => serde_json::json!({ "failed": e }),
        }
    }
}

/// What sits in the item's sockets (`socketables::identify`), and
/// poe.ninja's price of one of each once asked.
pub struct Sockets {
    pub found: pricer_core::socketables::Socketed,
    pub prices: Option<Vec<Option<Money>>>,
}

impl Sockets {
    /// For the harness's state.
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({ "found": self.found, "prices": self.prices })
    }
}

/// What the panel says about the item beside its price: the waystone
/// check, how it compares with the gear the PoB build wears, and what
/// PoB's own calculation says.
#[derive(Default)]
pub struct Beside<'a> {
    /// A rare's first look: trash or worth a search, from its mod tiers.
    pub triage: Option<&'a Triage>,
    /// What sits in its sockets.
    pub sockets: Option<&'a Sockets>,
    pub waystone: Option<&'a Check>,
    /// What its mods do to the character, by PoB.
    pub map: Option<&'a MapCheck>,
    pub yours: &'a [Yours],
    /// Which build that gear is from and when PoB saved it.
    pub pob_saved: Option<&'a str>,
    pub pob: Option<&'a PobCalc>,
    pub import: PobImport,
}

pub fn draw(
    ui: &mut Ui,
    item: Option<&ParsedItem>,
    art: Option<&str>,
    content: &mut Content,
    icons: &mut Icons,
    force_tooltip: Option<usize>,
    beside: Beside<'_>,
) -> Option<Action> {
    let Beside {
        triage,
        sockets,
        waystone,
        map,
        yours,
        pob_saved,
        pob,
        import,
    } = beside;
    let mut action = match item.zip(super::look::current(ui.ctx())) {
        Some((item, dress)) => game_title(ui, item, art, icons, dress),
        None => plain_title(ui, item, art, icons),
    };
    super::look::separator(ui);
    if let Some(t) = triage.filter(|_| {
        matches!(
            content,
            Content::Pricing | Content::Planned { .. } | Content::Trade { .. }
        )
    }) {
        // Before the search, the headline; once listings are in, a note
        // beside the price they set.
        let priced = matches!(content, Content::Trade { .. });
        first_look(ui, t, priced);
        super::look::separator(ui);
    }
    if let Some(s) = sockets.filter(|_| {
        matches!(
            content,
            Content::Pricing | Content::Planned { .. } | Content::Trade { .. }
        )
    }) {
        socketed(ui, s, item, icons);
        super::look::separator(ui);
    }
    if let Some(check) = waystone {
        action = action.or(waystone_check(ui, check, map));
        super::look::separator(ui);
    }
    if !yours.is_empty() || pob.is_some() {
        for y in yours {
            versus_worn(ui, y);
        }
        // So gear changed in game since the last import shows as old.
        if let Some(note) = pob_saved.filter(|_| !yours.is_empty()) {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(note).small().color(MUTED))
                    .on_hover_text(
                        "The gear compared is what this build holds. Import from game updates it \
                         with what your character wears now.",
                    );
                if import_button(ui, &import) {
                    action = action.take().or(Some(Action::ImportPob));
                }
            });
            if let Some(why) = &import.failed {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("Import failed: {why}"))
                            .small()
                            .color(egui::Color32::from_rgb(232, 196, 104)),
                    )
                    .wrap(),
                );
            }
            if let Some(a) = plan_line(ui, &import) {
                action = action.take().or(Some(a));
            }
        }
        if let Some(pob) = pob
            && let Some(skill) = pob_says(ui, pob)
        {
            action = action.take().or(Some(Action::PobSkill(skill)));
        }
        super::look::separator(ui);
    }
    // One per item: each item checked starts with its filters closed, and
    // they stay as left while that item is searched again.
    let filters_id = egui::IdSalt::new(("search filters", item.map(|i| i.copied.as_str())));
    let inner = match content {
        Content::Pricing => {
            super::look::line(ui, |ui| {
                ui.spinner();
                ui.label("Pricing...");
            });
            None
        }
        // Drawn by the app itself (`market::contents`, `settings::contents`).
        Content::Market
        | Content::Settings
        | Content::Craft
        | Content::Campaign
        | Content::LootFilter
        | Content::Advisor
        | Content::Trader
        | Content::Menu
        | Content::Ask
        | Content::Checkup
        | Content::Road
        | Content::DeathNote
        | Content::UpgradeNote
        | Content::FlipNote
        | Content::Sheet
        | Content::Calcs
        | Content::Rotation
        | Content::PobConfig
        | Content::Skills
        | Content::Items
        | Content::Tree
        | Content::Build
        | Content::Optimizer => None,
        Content::Notice {
            text, url, notes, ..
        } => {
            ui.label(RichText::new(text.as_str()).strong());
            release_notes(ui, notes);
            let link = if notes.is_empty() {
                "What's new"
            } else {
                "Release notes on GitHub"
            };
            url.as_ref()
                .filter(|_| ui.link(link).clicked())
                .map(|u| Action::Open(u.clone()))
        }
        Content::Error(f) => {
            failure(ui, Some(f));
            None
        }
        Content::Ninja {
            quote,
            bulk,
            min_stock,
            searching,
            failed,
        } => ninja(
            ui,
            quote,
            bulk,
            min_stock,
            (*searching, failed.as_ref()),
            item,
            icons,
        ),
        Content::Planned {
            plan,
            searching,
            failed,
        } => {
            let magic = item.is_some_and(|i| i.rarity == Rarity::Magic);
            planned(
                ui,
                plan,
                *searching,
                failed.as_ref(),
                icons,
                magic,
                filters_id,
            )
        }
        Content::Trade {
            quote,
            plan,
            searching,
            failed,
        } => {
            let magic = item.is_some_and(|i| i.rarity == Rarity::Magic);
            let shown = Shown {
                searching: *searching,
                failed: failed.as_ref(),
                force_tooltip,
                magic,
                filters_id,
            };
            trade(ui, quote, plan, shown, icons)
        }
    };
    action.or(inner)
}

/// The title row, as egui draws it; it moves the panel: its picture, its
/// name and the room between the name and the links.
fn plain_title(
    ui: &mut Ui,
    item: Option<&ParsedItem>,
    art: Option<&str>,
    icons: &mut Icons,
) -> Option<Action> {
    ui.horizontal(|ui| {
        if let Some(texture) = art.and_then(|a| icons.item(ui.ctx(), a)) {
            let picture = item_picture(ui, &texture, PICTURE);
            drag_handle(ui, picture);
        }
        let title = item.map_or_else(|| "poe2-pricer".to_owned(), title);
        drag_title(ui, RichText::new(title).strong().size(15.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let action = links_and_close(ui, item);
            // The room left between the links and the name.
            let room = ui.available_rect_before_wrap();
            if room.width() > 0.0 {
                let response = ui.allocate_rect(room, egui::Sense::drag());
                drag_handle(ui, response);
            }
            action
        })
        .inner
    })
    .inner
}

/// The title row in the game's header bar for the item's rarity: its name
/// (over its base type, for a rare or unique) centred in Fontin SmallCaps
/// and the rarity's colour, the picture at the left, the links and the x
/// at the right. All of the bar but the links moves the panel.
fn game_title(
    ui: &mut Ui,
    item: &ParsedItem,
    art: Option<&str>,
    icons: &mut Icons,
    dress: super::look::Dress,
) -> Option<Action> {
    let base = item
        .base_type
        .as_deref()
        .filter(|b| *b != item.name && matches!(item.rarity, Rarity::Rare | Rarity::Unique));
    let (bar, height) = match base {
        Some(_) => (dress.two_line_bar, 64.0),
        None => (dress.bar, 46.0),
    };
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::drag(),
    );
    // One line for screen readers (and the harness), as the plain title.
    let one_line = title(item);
    let response = response.on_hover_cursor(egui::CursorIcon::Grab);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &one_line));
    drag_handle(ui, response);
    let Some(room) = super::look::paint_bar(ui, bar, rect) else {
        return plain_title(ui, Some(item), art, icons);
    };
    // Inside the bar's top and bottom edges.
    let room = room.shrink2(egui::vec2(0.0, height * 0.12));
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(room)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    if let Some(texture) = art.and_then(|a| icons.item(row.ctx(), a)) {
        let side = room.height().min(PICTURE);
        let picture = item_picture(&mut row, &texture, side);
        drag_handle(&row, picture);
    }
    let left = row.min_rect().right().max(room.left());
    let links = row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let action = links_and_close(ui, Some(item));
        (action, ui.min_rect().left())
    });
    let (action, right) = links.inner;
    // The name, centred in what is left between the picture and the links.
    let right = right.min(room.right());
    let name_room =
        egui::Rect::from_x_y_ranges(left + 6.0..=(right - 6.0).max(left + 6.0), rect.y_range());
    let lines: Vec<&str> = std::iter::once(item.name.as_str()).chain(base).collect();
    // As large as fits inside the bar: a long name wraps, then shrinks.
    let fits = room.height() + 4.0;
    let mut sizes = [18.0, 16.0, 14.0, 12.0].into_iter().peekable();
    let (galleys, total) = loop {
        let size = sizes.next().unwrap_or(12.0);
        let font = egui::FontId::new(size, super::look::small_caps());
        let galleys: Vec<_> = lines
            .iter()
            .map(|l| {
                ui.painter()
                    .layout(l.to_string(), font.clone(), dress.colour, name_room.width())
            })
            .collect();
        let total: f32 = galleys.iter().map(|g| g.size().y).sum();
        if total <= fits || sizes.peek().is_none() {
            break (galleys, total);
        }
    };
    let mut y = name_room.center().y - total / 2.0;
    let painter = ui.painter_at(name_room);
    for galley in galleys {
        let x = name_room.center().x - galley.size().x / 2.0;
        let h = galley.size().y;
        painter.galley(egui::pos2(x, y), galley, dress.colour);
        y += h;
    }
    action
}

/// The item's links (poe2db, wiki...) and the x that closes the panel,
/// right to left: the last link sits next to the x. Each shows the hand
/// cursor: the title bar under them is a drag handle, and egui counts both
/// as hovered (one hit for clicks, one for drags), so without this the
/// bar's grab cursor would show over them.
fn links_and_close(ui: &mut Ui, item: Option<&ParsedItem>) -> Option<Action> {
    let mut action = None;
    // The game's own close button when its art is there, else a plain x.
    let close = super::look::close_button(ui, CLOSE_SIDE)
        .unwrap_or_else(|| ui.small_button("x"))
        .on_hover_text("Close");
    if close
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        action = Some(Action::Close);
    }
    if let Some(item) = item
        && pricer_core::craft::item::refuses(item).is_none()
        && title_link(ui, "Craft", "Open the item in the crafting simulator").clicked()
    {
        action = Some(Action::Craft);
    }
    for link in item
        .map(pricer_core::links::for_item)
        .unwrap_or_default()
        .into_iter()
        .rev()
    {
        if title_link(ui, link.label, &link.hint).clicked() {
            action = Some(Action::Open(link.url));
        }
    }
    action
}

/// How wide the game's close button is drawn in the title row.
const CLOSE_SIDE: f32 = 22.0;

/// The text of a title-row link when the pointer is over it.
const LINK_HOVER: Color32 = Color32::from_gray(230);
/// The faint backdrop behind a hovered title-row link.
const LINK_HOVER_FILL: Color32 = Color32::from_rgba_premultiplied(20, 20, 20, 20);

/// A title-row link: muted small text that, hovered, brightens, gets an
/// underline and a faint backdrop (so it reads as a button) and shows the
/// hand cursor and `hint`. Read by the harness as a button named `text`.
fn title_link(ui: &mut Ui, text: &str, hint: &str) -> egui::Response {
    let font = egui::TextStyle::Small.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
    let pad = egui::vec2(4.0, 1.0);
    let (rect, response) = ui.allocate_exact_size(galley.size() + 2.0 * pad, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    let colour = if response.hovered() {
        ui.painter().rect_filled(rect, 3.0, LINK_HOVER_FILL);
        LINK_HOVER
    } else {
        MUTED
    };
    let at = rect.min + pad;
    if response.hovered() {
        let y = at.y + galley.size().y - 1.0;
        ui.painter().hline(
            at.x..=at.x + galley.size().x,
            y,
            egui::Stroke::new(1.0, colour),
        );
    }
    ui.painter().galley(at, galley, colour);
    response
        .on_hover_text(hint)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The square an item's picture sits in, in points, and the room around it:
/// a ring's square art fills it, a bow's tall art is as tall and half as wide.
const PICTURE: f32 = 56.0;
const PICTURE_PAD: f32 = 3.0;
/// A little lighter than the panel, as the game's inventory cells are.
const CELL: Color32 = Color32::from_rgb(30, 31, 38);

/// Remembered for the frame: a drag began on one of the panel's handles.
const DRAG_ASKED: &str = "panel drag asked";

/// Makes `response` a handle that moves the panel (a grab cursor; a drag
/// on it is noted for [`take_drag`]).
pub fn drag_handle(ui: &Ui, response: egui::Response) {
    let response = response.on_hover_cursor(egui::CursorIcon::Grab);
    if response.drag_started() {
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::unique(DRAG_ASKED), true));
    }
}

/// A heading that moves the panel when dragged (not selectable text).
pub fn drag_title(ui: &mut Ui, text: RichText) {
    let label = egui::Label::new(text)
        .selectable(false)
        .sense(egui::Sense::drag());
    let response = ui.add(label);
    drag_handle(ui, response);
}

/// Whether a drag began on a handle this frame (asked once).
pub fn take_drag(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique(DRAG_ASKED)))
        .unwrap_or(false)
}

fn item_picture(ui: &mut Ui, texture: &egui::TextureHandle, side: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::drag());
    ui.painter().rect_filled(rect, 4.0, CELL);
    let [w, h] = texture.resolution().map(|v| v as f32);
    let scale = (side - 2.0 * PICTURE_PAD) / w.max(h);
    let size = egui::vec2(w * scale, h * scale);
    egui::Image::new(texture).paint_at(ui, egui::Rect::from_center_size(rect.center(), size));
    response
}

fn title(item: &ParsedItem) -> String {
    match (&item.rarity, &item.base_type) {
        (Rarity::Rare | Rarity::Unique, Some(base)) if *base != item.name => {
            format!("{}, {base}", item.name)
        }
        _ => item.name.clone(),
    }
}

/// The size headline prices are drawn at.
const BIG: f32 = 16.0;

/// An amount followed by its currency's icon (from the game's files), or
/// the amount and the currency's short name when there is no icon.
pub(super) fn money(
    ui: &mut Ui,
    icons: &mut Icons,
    m: &Money,
    color: Color32,
    size: Option<f32>,
) -> egui::Response {
    let body = ui
        .style()
        .text_styles
        .get(&egui::TextStyle::Body)
        .map_or(14.0, |f| f.size);
    let size = size.unwrap_or(body);
    let text = |t: String| {
        let t = RichText::new(t).color(color).size(size);
        if size > body { t.strong() } else { t }
    };
    match icons.get(ui.ctx(), &m.currency) {
        Some(icon) => {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.label(text(amount_text(m.amount)));
                ui.add(
                    egui::Image::new(&icon).fit_to_exact_size(egui::vec2(size * 1.35, size * 1.35)),
                )
                .on_hover_text(&m.currency);
            })
            .response
        }
        None => ui.label(text(m.to_string())),
    }
}

fn price(ui: &mut Ui, label: &str, m: &Money, icons: &mut Icons) {
    super::look::line(ui, |ui| {
        ui.label(RichText::new(label).color(MUTED));
        money(ui, icons, m, PRICE, Some(BIG));
    });
}

fn ninja(
    ui: &mut Ui,
    q: &NinjaQuote,
    bulk: &mut Bulk,
    min_stock: &mut u32,
    (exact_searching, exact_failed): (bool, Option<&Failure>),
    item: Option<&ParsedItem>,
    icons: &mut Icons,
) -> Option<Action> {
    // "Label: value", as the game writes an item's properties.
    price(ui, "Each:", &q.each, icons);
    if let Some(stack) = &q.stack {
        price(ui, &format!("Stack of {}:", q.stack_size), stack, icons);
    }
    if let Some(trend) = &q.price.trend {
        week(ui, trend);
    }
    let mut facts = Vec::new();
    if let Some(variant) = &q.price.variant {
        facts.push(format!("variant {variant}"));
    }
    if let Some(n) = q.price.listing_count {
        facts.push(format!("{n} listed"));
    }
    if let Some(v) = &q.volume {
        facts.push(format!("volume {v}"));
    }
    facts.push(format!("poe.ninja, {}, {}", q.league, age(q.age)));
    super::look::line(ui, |ui| {
        ui.label(RichText::new(facts.join(" · ")).color(MUTED).small())
    });
    let unique = item.is_some_and(|i| i.rarity == Rarity::Unique);
    if let Some(thin) = q.price.thin() {
        let check = if unique {
            "Search exact rolls"
        } else {
            "Bulk offers"
        };
        super::look::line(ui, |ui| {
            ui.label(RichText::new(thin.text()).color(UNSURE))
                .on_hover_text(format!(
                    "poe.ninja's price is only as good as the trading behind it. \
                     \"{check}\" shows what sellers ask now."
                ))
        });
    }
    if unique {
        failure(ui, exact_failed);
        let clicked = super::look::line(ui, |ui| {
            let clicked = ui
                .add_enabled(!exact_searching, egui::Button::new("Search exact rolls"))
                .on_hover_text("A trade search with this item's rolls")
                .clicked();
            if exact_searching {
                ui.spinner();
            }
            clicked
        });
        if clicked {
            return Some(Action::SearchExact);
        }
    }
    let stackable = item.is_some_and(|i| matches!(route(i), Route::Exchange { .. }));
    if !stackable {
        return None;
    }
    let ask = |ui: &mut Ui, min_stock: &mut u32, again: bool| {
        ui.horizontal(|ui| {
            let label = if again { "Ask again" } else { "Bulk offers" };
            let asked = ui
                .button(label)
                .on_hover_text(
                    "The trade site's bulk exchange: what sellers ask in exalted, \
                     divine and chaos, and how many they have (one request)",
                )
                .clicked();
            ui.label(RichText::new("min stock").color(MUTED));
            ui.add(
                egui::DragValue::new(min_stock)
                    .range(0..=100_000)
                    .custom_formatter(|v, _| if v == 0.0 { "any".to_owned() } else { format!("{v}") }),
            )
            .on_hover_text("Only sellers with at least this many in stock: bigger sellers often ask a different ratio");
            asked.then_some(Action::Bulk)
        })
        .inner
    };
    match bulk {
        Bulk::NotAsked => ask(ui, min_stock, false),
        Bulk::Asking => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Asking the bulk exchange...");
            });
            None
        }
        Bulk::Failed(message) => {
            ui.label(RichText::new(format!("Bulk exchange: {message}")).color(BAD));
            ask(ui, min_stock, false)
        }
        Bulk::Got { quote, tab } => {
            let shown = bulk_offers(ui, quote, tab, icons);
            ask(ui, min_stock, true).or(shown)
        }
    }
}

/// The bulk exchange's offers: a tab for each currency paid in, then its
/// cheapest offers per item.
fn bulk_offers(ui: &mut Ui, q: &BulkQuote, tab: &mut usize, icons: &mut Icons) -> Option<Action> {
    let mut action = None;
    super::look::separator(ui);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("bulk, paid in").color(MUTED));
        for (i, g) in q.book.groups.iter().enumerate() {
            let text = format!("{} ({})", g.currency, g.found);
            if ui.selectable_label(*tab == i, text).clicked() {
                *tab = i;
            }
        }
        if ui.button("Open on trade site").clicked() {
            action = Some(Action::Open(q.url.clone()));
        }
    });
    let Some(group) = q.book.groups.get(*tab) else {
        ui.label(RichText::new("No offers in exalted, divine or chaos.").color(MUTED));
        return action;
    };
    egui::Grid::new("bulk")
        .num_columns(4)
        .spacing([12.0, 2.0])
        .striped(true)
        .show(ui, |ui| {
            for (i, o) in group.offers.iter().enumerate() {
                let each = Money {
                    amount: o.each(),
                    currency: group.currency.clone(),
                };
                let mut row = money(ui, icons, &each, PRICE, None);
                row |= ui
                    .label(
                        RichText::new(format!("{} for {}", amount_text(o.pay), amount_text(o.get)))
                            .color(MUTED),
                    )
                    .on_hover_text("What one trade costs, and what it gets");
                let short = o.stock < o.get;
                row |=
                    ui.label(
                        RichText::new(format!("{} in stock", amount_text(o.stock)))
                            .color(if short { BAD } else { MUTED }),
                    );
                row |= ui
                    .horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        dot(ui, seller_color(o.seller));
                        ui.label(o.age.map(age_text).unwrap_or_default());
                        ui.allocate_space(egui::vec2(ui.available_width(), 0.0));
                    })
                    .response;
                ui.end_row();
                ui.interact(
                    row.rect,
                    ui.scope_id().with(("offer", i)),
                    egui::Sense::hover(),
                )
                .on_hover_ui(|ui| offer_details(ui, o));
            }
        });
    action
}

fn offer_details(ui: &mut Ui, o: &BulkOffer) {
    ui.label(RichText::new(&o.account).strong());
    ui.label(match o.seller {
        Seller::Online => "Seller online",
        Seller::Afk => "Seller away (AFK)",
        Seller::Offline => "Seller offline",
    });
    let trades = o.trades();
    ui.label(match trades {
        0 => "Not enough in stock for one trade".to_owned(),
        1 => "Stock for one trade".to_owned(),
        n => format!("Stock for {n} trades"),
    });
}

pub(super) const RISING: Color32 = Color32::from_rgb(120, 200, 120);

/// The last week's change and a small chart of it.
fn week(ui: &mut Ui, trend: &pricer_core::ninja::Sparkline) {
    let Some(change) = trend.total_change else {
        return;
    };
    // "+0.0%" is no change: neither green nor red.
    let color = if change.abs() < 0.05 {
        MUTED
    } else if change > 0.0 {
        RISING
    } else {
        BAD
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new("7 days").color(MUTED));
        ui.label(RichText::new(format!("{change:+.1}%")).color(color));
        chart(ui, trend, egui::vec2(90.0, 18.0), color);
    });
}

/// A week's prices as a small line chart of `size`.
pub(super) fn chart(
    ui: &mut Ui,
    trend: &pricer_core::ninja::Sparkline,
    size: egui::Vec2,
    color: Color32,
) {
    let points: Vec<(usize, f64)> = trend
        .data
        .iter()
        .enumerate()
        .filter_map(|(i, v)| v.map(|v| (i, v)))
        .collect();
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    if points.len() < 2 {
        return;
    }
    // The week starts at 0%: the chart spans that and every point.
    let low = points.iter().map(|p| p.1).fold(0.0, f64::min);
    let high = points.iter().map(|p| p.1).fold(0.0, f64::max);
    let span = (high - low).max(1.0);
    let last = (trend.data.len() - 1).max(1) as f32;
    let at = |(i, v): (usize, f64)| {
        egui::pos2(
            rect.left() + rect.width() * i as f32 / last,
            rect.bottom() - rect.height() * ((v - low) / span) as f32,
        )
    };
    let line: Vec<egui::Pos2> = points.iter().copied().map(at).collect();
    ui.painter()
        .add(egui::Shape::line(line, egui::Stroke::new(1.5, color)));
}

fn age(age: Duration) -> String {
    match age_text(age).as_str() {
        "now" => "just fetched".to_owned(),
        a => format!("{a} old"),
    }
}

pub(super) const SURE: Color32 = Color32::from_rgb(120, 200, 120);
const UNSURE: Color32 = Color32::from_rgb(230, 190, 90);

/// The headline: what the item would likely sell for, how fast, and how sure
/// that is (hover for why).
fn estimate(ui: &mut Ui, icons: &mut Icons, e: &Estimate) {
    // "Label: value", grey then the value, as the game writes an item's
    // properties ("Item Level: 80"): the panel reads as a tooltip.
    super::look::line(ui, |ui| {
        let worth = if e.at_least {
            "Worth at least:"
        } else {
            "Worth:"
        };
        ui.label(RichText::new(worth).color(MUTED));
        money(ui, icons, &e.fair, PRICE, Some(BIG));
        if e.fast != e.fair {
            ui.label(RichText::new("· Sells fast at:").color(MUTED));
            money(ui, icons, &e.fast, PRICE, None);
        }
    });
    confidence(ui, e);
}

/// The headline of a worthless item: "worth Trash" in place of a price
/// (the line below the listings says why), and how sure that is.
fn worthless(ui: &mut Ui, e: Option<&Estimate>) {
    super::look::line(ui, |ui| {
        ui.label(RichText::new("Worth:").color(MUTED));
        ui.label(RichText::new("Trash").size(BIG).strong().color(UNSURE))
            .on_hover_text("It won't sell for anything worth the trouble: vendor it");
    });
    if let Some(e) = e {
        confidence(ui, e);
    }
}

/// How sure the estimate is, at a glance: a three-bar meter, the level, how
/// many sellers it rests on and what most of them ask, and the main reason
/// it isn't sure (the rest on hover).
fn confidence(ui: &mut Ui, e: &Estimate) {
    let color = match e.confidence {
        Confidence::High => SURE,
        Confidence::Medium => UNSURE,
        Confidence::Low => BAD,
    };
    let sellers = match e.sellers {
        1 => "1 seller".to_owned(),
        n => format!("{n} sellers"),
    };
    let mut why = format!(
        "From the {sellers} whose prices look real (the 10 cheapest at most); fresh listings from sellers who are there, with rolls like yours, count most."
    );
    if !e.why.is_empty() {
        why.push_str("\nLess sure: ");
        why.push_str(&e.why.join(", "));
        why.push('.');
    }
    // The seller count shows already: "few sellers" needn't be said again.
    let reason = e.why.iter().find(|&&w| w != "few sellers");
    super::look::line(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        meter(ui, e.confidence.bars(), color).on_hover_text(&why);
        ui.label(
            RichText::new(format!("{} confidence", e.confidence.text()))
                .small()
                .color(color),
        )
        .on_hover_text(&why);
        ui.label(
            RichText::new(format!("· {}", e.basis()))
                .small()
                .color(MUTED),
        )
        .on_hover_text(&why);
        if let Some(reason) = reason {
            ui.label(RichText::new(format!("· {reason}")).small().color(color))
                .on_hover_text(&why);
        }
    });
}

/// Three small bars, `filled` of them lit.
fn meter(ui: &mut Ui, filled: u8, color: Color32) -> egui::Response {
    const BAR: egui::Vec2 = egui::vec2(5.0, 14.0);
    const GAP: f32 = 2.0;
    let size = egui::vec2(BAR.x * 3.0 + GAP * 2.0, BAR.y);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    for i in 0..3u8 {
        let left = rect.left() + f32::from(i) * (BAR.x + GAP);
        // Rising bars, like a signal meter.
        let height = BAR.y * (0.6 + 0.2 * f32::from(i));
        let bar = egui::Rect::from_min_max(
            egui::pos2(left, rect.bottom() - height),
            egui::pos2(left + BAR.x, rect.bottom()),
        );
        let fill = if i < filled {
            color
        } else {
            MUTED.gamma_multiply(0.4)
        };
        ui.painter().rect_filled(bar, 1.0, fill);
    }
    response
}

/// A trade search before it is sent: the filters to check, and Search.
fn planned(
    ui: &mut Ui,
    plan: &mut QueryPlan,
    searching: bool,
    failed: Option<&Failure>,
    icons: &mut Icons,
    magic: bool,
    filters_id: egui::IdSalt,
) -> Option<Action> {
    let mut action = None;
    ui.label(
        RichText::new("Not searched yet: check the Search filters, then Search.").color(MUTED),
    )
    .on_hover_text(
        "Rare and magic items and most gems wait for Search, so a look at one costs no \
         trade requests (wait_for_search in Settings)",
    );
    failure(ui, failed);
    ui.add_space(4.0);
    search_filters(ui, plan, icons, filters_id);
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !searching,
                egui::Button::new(RichText::new("Search").strong()),
            )
            .on_hover_text("Search the trade site with these filters")
            .clicked()
        {
            action = Some(Action::Search(Box::new(plan.clone())));
        }
        if let Some(other) = selection_button(ui, plan, searching) {
            action = Some(other);
        }
        if magic && let Some(base) = base_button(ui, plan, searching) {
            action = Some(base);
        }
        if searching {
            ui.spinner();
        }
    });
    action
}

/// "Search all mods" on a search of the top mods, "Search top mods" on one
/// of all (`pricer_core::quick`): swaps which mods are ticked and searches
/// at once, a press saving the user ticking them one by one. Only for a
/// plan that has both (a magic or rare item that can still be changed),
/// and not once "Price as a base" has made it a base search, whose mods
/// are off on purpose.
fn selection_button(ui: &mut Ui, plan: &mut QueryPlan, searching: bool) -> Option<Action> {
    use pricer_core::quick::Selection;
    let now = plan.selection?;
    if pricer_core::base::is_base_search(plan) {
        return None;
    }
    let (other, label, hover) = match now {
        Selection::Top => (
            Selection::All,
            "Search all mods",
            "Search again with every mod that isn't filler ticked: listings closer to \
             yours, but fewer (and a second or third search if too few)",
        ),
        Selection::All => (
            Selection::Top,
            "Search top mods",
            "Search again with only the mods the price hangs on (at most 4, by what \
             buyers pay for them and their tiers; a weapon's DPS and armour's best \
             defence count as one)",
        ),
    };
    let clicked = ui
        .add_enabled(!searching, egui::Button::new(label))
        .on_hover_text(hover)
        .clicked();
    (clicked && plan.select(other)).then(|| Action::Search(Box::new(plan.clone())))
}

/// "Price as a base", for a magic item: searches its base by item level,
/// mods off (good-base detection), when the plan isn't that already.
fn base_button(ui: &mut Ui, plan: &mut QueryPlan, searching: bool) -> Option<Action> {
    // An unidentified item is priced by its base already: nothing to take
    // off.
    if pricer_core::base::is_base_search(plan)
        || plan.item_base.is_none()
        || plan.identified == Some(false)
    {
        return None;
    }
    let clicked = ui
        .add_enabled(!searching, egui::Button::new("Price as a base"))
        .on_hover_text("Search for this base at your item level or more, without its mods: what crafters pay for it")
        .clicked();
    (clicked && pricer_core::base::as_base(plan)).then(|| Action::Search(Box::new(plan.clone())))
}

/// An unidentified unique's possibilities, with poe.ninja's prices; the
/// listings below are of unidentified ones.
fn could_be(ui: &mut Ui, all: &[pricer_net::pricer::CouldBe], icons: &mut Icons) {
    ui.label(
        RichText::new("Unidentified: it could be")
            .strong()
            .color(PRICE),
    )
    .on_hover_text(
        "The uniques on this base, with poe.ninja's prices once identified. The listings \
             below are unidentified ones, what such an item sells for as it is.",
    );
    egui::Grid::new("could_be")
        .num_columns(3)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            for c in all {
                ui.label(&c.name);
                match &c.price {
                    Some(p) => money(ui, icons, p, PRICE, None),
                    None => ui.label(RichText::new("not on poe.ninja").small().color(MUTED)),
                };
                let listed = c
                    .listing_count
                    .map(|n| format!("{n} listed"))
                    .unwrap_or_default();
                ui.label(RichText::new(listed).small().color(MUTED));
                ui.end_row();
            }
        });
    ui.add_space(4.0);
}

/// A rare's first look, from its mod tiers alone: "Worth a search" or
/// "Probably trash", and why. Small once the search has priced it.
fn first_look(ui: &mut Ui, t: &Triage, priced: bool) {
    let color = match t.call {
        Call::Search => RISING,
        Call::Trash => BAD,
    };
    super::look::line(ui, |ui| {
        let head = RichText::new(t.text()).color(color);
        let head = if priced { head.small() } else { head.strong() };
        ui.label(head).on_hover_text(
            "A first look from the item's mod tiers alone, before any trade request: \
             one sought-after mod in its top tier, or two in their top three, is \
             worth a search. The search's listings decide the price.",
        );
        ui.add(egui::Label::new(RichText::new(t.why.as_str()).small().color(MUTED)).wrap());
    });
}

/// What sits in the item's sockets, each with poe.ninja's price.
fn socketed(ui: &mut Ui, s: &Sockets, item: Option<&ParsedItem>, icons: &mut Icons) {
    let found = &s.found;
    super::look::line(ui, |ui| {
        let head = match found.sockets {
            1 => "1 socket".to_owned(),
            n => format!("{n} sockets"),
        };
        ui.label(RichText::new(head).strong().color(PRICE))
            .on_hover_text(
                "Worked out from the item's rune lines. Their filters start off: the same \
             socketables can be bought and socketed into any listing (over what's there).",
            );
        if found.empty > 0 {
            ui.label(RichText::new(format!("{} empty", found.empty)).color(RISING))
                .on_hover_text("A socket with nothing in it: room for a rune, soul core or idol");
        }
        if found.ambiguous {
            ui.label(RichText::new("likely").small().color(MUTED))
                .on_hover_text(
                    "Other socketables add up to the same lines: this is the likeliest set",
                );
        }
    });
    let category = item.and_then(pricer_core::socketables::category_of);
    egui::Grid::new("socketed")
        .num_columns(2)
        .spacing([12.0, 2.0])
        .show(ui, |ui| {
            for (i, (name, n)) in found.filled.iter().enumerate() {
                let label = ui.label(format!("{n}× {name}"));
                let effects: Vec<String> = pricer_core::socketables::find(name)
                    .zip(category.as_deref())
                    .map(|(s, c)| s.effects_in(c).map(effect_text).collect())
                    .unwrap_or_default();
                if !effects.is_empty() {
                    label.on_hover_text(effects.join("\n"));
                }
                match s.prices.as_ref().map(|p| p.get(i).cloned().flatten()) {
                    Some(Some(p)) => {
                        ui.horizontal(|ui| {
                            money(ui, icons, &p, PRICE, None);
                            ui.label(RichText::new("each").small().color(MUTED));
                        });
                    }
                    Some(None) => {
                        ui.label(RichText::new("not on poe.ninja").small().color(MUTED));
                    }
                    None => {
                        ui.spinner();
                    }
                }
                ui.end_row();
            }
        });
    for line in &found.unexplained {
        ui.label(
            RichText::new(format!("{line}: no socketable adds this"))
                .small()
                .color(MUTED),
        )
        .on_hover_text("Its filter stays a search term");
    }
}

/// A socketable's effect as a line, bonded ones marked.
fn effect_text(e: &pricer_core::socketables::Effect) -> String {
    if e.bonded {
        format!("Bonded: {}", e.text())
    } else {
        e.text()
    }
}

/// The good-base verdict of a base search.
fn base_verdict(ui: &mut Ui, verdict: &pricer_core::base::Verdict) {
    use pricer_core::base::Verdict;
    let color = match verdict {
        Verdict::Good { .. } => RISING,
        Verdict::Ordinary { .. } | Verdict::Unlisted => MUTED,
    };
    ui.label(RichText::new(verdict.text()).strong().color(color))
        .on_hover_text("This base, at your item level or more, with no mods; good_base_min in Settings' config sets the line");
}

/// "What moves the price": mods the dearer listings have. One the item has
/// but the search left out gets a button to search with it.
fn drivers(
    ui: &mut Ui,
    drivers: &[pricer_core::drivers::Driver],
    plan: &mut QueryPlan,
    searching: bool,
) -> Option<Action> {
    let mut action = None;
    ui.add_space(2.0);
    super::look::line(ui, |ui| {
        ui.label(RichText::new("What moves the price").strong().color(PRICE))
            .on_hover_text(
                "Mods the dearer listings have and the cheaper ones don't, by their median \
                 asking price. A lead, not a proof: a mod can ride along with what really sets \
                 the price.",
            )
    });
    for d in drivers {
        super::look::line(ui, |ui| {
            let (mark, color) = match d.on_item {
                Some(_) => ("yours", RISING),
                None => ("not on yours", MUTED),
            };
            ui.label(RichText::new(mark).small().color(color));
            ui.label(&d.text);
            ui.label(RichText::new(d.text()).small().color(MUTED));
            if let Some(i) = d.on_item
                && ui
                    .add_enabled(!searching, egui::Button::new("Search with it").small())
                    .on_hover_text("Turn this mod's filter on and search again")
                    .clicked()
            {
                plan.stats[i].enabled = true;
                action = Some(Action::Search(Box::new(plan.clone())));
            }
        });
    }
    action
}

/// How a trade search's listings are shown.
struct Shown<'a> {
    searching: bool,
    /// Why the last Search failed: said above the filters.
    failed: Option<&'a Failure>,
    force_tooltip: Option<usize>,
    magic: bool,
    /// The search filters' section (see `search_filters`).
    filters_id: egui::IdSalt,
}

fn trade(
    ui: &mut Ui,
    quote: &TradeQuote,
    plan: &mut QueryPlan,
    shown: Shown<'_>,
    icons: &mut Icons,
) -> Option<Action> {
    let Shown {
        searching,
        failed,
        force_tooltip,
        magic,
        filters_id,
    } = shown;
    let mut action = None;
    let s = &quote.summary;
    if let Some(v) = &quote.base {
        base_verdict(ui, v);
    }
    if !quote.could_be.is_empty() {
        could_be(ui, &quote.could_be, icons);
    }
    if s.worthless {
        worthless(ui, s.estimate.as_ref());
    } else if let Some(e) = &s.estimate {
        estimate(ui, icons, e);
    }
    // The headline is the estimate, or "Trash", when there is one.
    let headline = s.estimate.is_some() || s.worthless;
    super::look::line(ui, |ui| {
        match &s.lowest {
            Some(lowest) => {
                ui.label(RichText::new("Lowest:").color(MUTED));
                let size = (!headline).then_some(BIG);
                let color = if headline { MUTED } else { PRICE };
                money(ui, icons, lowest, color, size);
            }
            None => {
                ui.label(RichText::new("no listings").color(BAD));
            }
        }
        let total = if s.inexact {
            format!("{}+", s.total)
        } else {
            s.total.to_string()
        };
        ui.label(RichText::new(format!("· {total} matching")).color(MUTED));
        let skipped = s.listings.iter().filter(|l| l.left_out.is_some()).count();
        if skipped > 0 {
            ui.label(RichText::new(format!("· {skipped} not counted")).color(MUTED))
                .on_hover_text("Listings left out of the estimate: hover one to see why");
        }
    });
    if let Some(note) = &quote.note {
        super::look::line(ui, |ui| ui.label(RichText::new(note).color(MUTED).small()));
    }
    if quote.widened {
        super::look::line(ui, |ui| {
            ui.label(
                RichText::new("Few instant-buyout listings; searched instant buyout and in person")
                    .small()
                    .color(MUTED),
            )
        });
    }
    if s.worthless {
        super::look::line(ui, |ui| {
            ui.label(
                RichText::new(pricer_core::price::worthless_text(
                    s.worthless_why,
                    Some(plan),
                ))
                .small()
                .color(UNSURE),
            )
        });
    }
    if s.price_fixed && plan.price_in == PriceIn::Any {
        super::look::line(ui, |ui| {
            ui.label(
                RichText::new(
                    "Most in-person listings ask a token price in a lesser currency: likely price fixing.",
                )
                .small()
                .color(BAD),
            );
            if ui
                .add_enabled(
                    !searching,
                    egui::Button::new("Exalted or divine only").small(),
                )
                .on_hover_text("Search again for listings priced in exalted or divine orbs")
                .clicked()
            {
                plan.price_in = PriceIn::ExaltedDivine;
                action = Some(Action::Search(Box::new(plan.clone())));
            }
        });
    }
    if !quote.dropped.is_empty() {
        super::look::line(ui, |ui| {
            ui.label(
                RichText::new(format!(
                    "Nothing matched every stat; searched without: {}",
                    quote.dropped.join(" / ")
                ))
                .small()
                .color(MUTED),
            )
        });
    }
    if !s.drivers.is_empty() {
        action = action.or(drivers(ui, &s.drivers, plan, searching));
    }

    ui.add_space(4.0);
    failure(ui, failed);
    search_filters(ui, plan, icons, filters_id);
    super::look::line(ui, |ui| {
        if ui
            .add_enabled(!searching, egui::Button::new("Search"))
            .on_hover_text("Search again with these filters")
            .clicked()
        {
            action = Some(Action::Search(Box::new(plan.clone())));
        }
        if let Some(other) = selection_button(ui, plan, searching) {
            action = Some(other);
        }
        if searching {
            ui.spinner();
        }
        if ui.button("Open on trade site").clicked() {
            action = Some(Action::Open(quote.url.clone()));
        }
        if super::live_shown()
            && ui
                .button("Live alert")
                .on_hover_text(
                    "Watch this search for new listings (Market at a glance, Live tab); \
                 needs your POESESSID in Settings",
                )
                .clicked()
        {
            action = Some(Action::LiveAlert);
        }
        if magic && let Some(base) = base_button(ui, plan, searching) {
            action = Some(base);
        }
    });

    super::look::separator(ui);
    if s.listings.is_empty() {
        super::look::line(ui, |ui| {
            ui.label(RichText::new("No priced listings.").color(MUTED))
        });
    }
    egui::ScrollArea::vertical()
        .id_salt("listings")
        .max_height(240.0)
        .show(ui, |ui| {
            egui::Grid::new("listings")
                .num_columns(5)
                .spacing([12.0, 2.0])
                .striped(true)
                .show(ui, |ui| {
                    for (i, l) in s.listings.iter().enumerate() {
                        let shown = l.shown.as_ref().unwrap_or(&l.price);
                        let color = if l.left_out.is_some() { MUTED } else { PRICE };
                        let mut row = money(ui, icons, shown, color, None);
                        // The listed price only when it was in another currency.
                        row |= match l.converted_from() {
                            Some(listed) => money(ui, icons, listed, MUTED, None),
                            None => ui.label(""),
                        };
                        row |= ui
                            .horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                status_dot(ui, l);
                                ui.label(l.age.map(age_text).unwrap_or_default());
                            })
                            .response;
                        row |= ui.label(
                            l.item_level
                                .map(|i| format!("ilvl {i}"))
                                .unwrap_or_default(),
                        );
                        // The last column takes the width left, so the
                        // stripes span the panel.
                        row |= ui
                            .horizontal(|ui| {
                                if let Some(verdict) = l.versus.as_ref().and_then(|v| v.verdict) {
                                    let (word, color) = verdict_look(verdict);
                                    ui.label(RichText::new(word).small().color(color));
                                }
                                if l.listed_times > 1 {
                                    ui.label(
                                        RichText::new(format!("×{}", l.listed_times)).color(MUTED),
                                    );
                                }
                                if l.corrupted {
                                    ui.label(RichText::new("corrupted").color(BAD));
                                }
                                if l.left_out.is_some() {
                                    ui.label(RichText::new("not counted").small().color(MUTED));
                                }
                                // Last in the row, so the words before it
                                // stay where they were for listings without.
                                if let Some(result) = &l.result {
                                    super::travel::button(ui, result, "Travel");
                                }
                                ui.allocate_space(egui::vec2(ui.available_width(), 0.0));
                            })
                            .response;
                        ui.end_row();
                        // Hovering anywhere on the row shows the item
                        // (`preview --hover` shows it without a mouse).
                        let row = ui.interact(
                            row.rect,
                            ui.scope_id().with(("listing", i)),
                            egui::Sense::hover(),
                        );
                        let rect = row.rect;
                        if force_tooltip == Some(i) {
                            row.show_tooltip_ui(|ui| listing_details(ui, l));
                        } else {
                            row.on_hover_ui(|ui| listing_details(ui, l));
                        }
                        note_tooltip(ui.ctx(), rect);
                    }
                });
        });
    super::travel::note(
        ui,
        s.listings
            .iter()
            .filter_map(|l| l.result.as_ref().map(|r| r.id.as_str())),
    );
    action
}

const IMPLICIT: Color32 = Color32::from_rgb(184, 218, 242);
const EXPLICIT: Color32 = Color32::from_rgb(136, 136, 255);
const FRACTURED: Color32 = Color32::from_rgb(162, 145, 98);
const CRAFTED: Color32 = Color32::from_rgb(180, 180, 255);
const DESECRATED: Color32 = Color32::from_rgb(214, 136, 136);
const ONLINE: Color32 = Color32::from_rgb(120, 200, 120);
const INSTANT: Color32 = Color32::from_rgb(110, 170, 255);
const AFK: Color32 = Color32::from_rgb(230, 160, 70);
const OFFLINE: Color32 = Color32::from_rgb(200, 90, 80);

const WORSE: Color32 = Color32::from_rgb(220, 110, 100);
const MIXED: Color32 = Color32::from_rgb(220, 180, 90);

/// A listing's rolls against the item's, as a word and a colour.
fn verdict_look(verdict: Verdict) -> (&'static str, Color32) {
    match verdict {
        Verdict::Better => ("better", ONLINE),
        Verdict::Worse => ("worse", WORSE),
        Verdict::Mixed => ("mixed", MIXED),
        Verdict::Same => ("same", MUTED),
    }
}

/// In a listing's tooltip: each searched stat, theirs against yours.
fn versus_details(ui: &mut Ui, v: &Versus) {
    super::look::separator(ui);
    if let Some(verdict) = v.verdict {
        let (_, color) = verdict_look(verdict);
        ui.label(
            RichText::new(capitalized(verdict.text()))
                .color(color)
                .small(),
        );
    }
    // A grid lays itself out from the left: centred as one block with the
    // game's look, as the lines above it are (Ches, 2026-12-19: the text at
    // the bottom of a listing's tooltip wasn't centred).
    super::look::line(ui, |ui| {
        versus_grid(ui, v);
    });
}

/// Each compared stat: its name, the listing's roll, yours.
fn versus_grid(ui: &mut Ui, v: &Versus) {
    egui::Grid::new("versus")
        .num_columns(3)
        .spacing([10.0, 1.0])
        .show(ui, |ui| {
            for s in &v.stats {
                let color = match s.sign() {
                    Some(1) => ONLINE,
                    Some(-1) => WORSE,
                    Some(_) => MUTED,
                    None => MUTED,
                };
                ui.label(RichText::new(&s.text).small().color(MUTED));
                let theirs = s.theirs.map_or("none".to_owned(), amount_text);
                ui.label(RichText::new(theirs).small().color(color));
                ui.label(
                    RichText::new(format!("yours {}", amount_text(s.ours)))
                        .small()
                        .color(MUTED),
                );
                ui.end_row();
            }
        });
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// How a listing can be bought, as a colour and words: instant buyout, or
/// the seller's state.
fn seller_state(l: &Listing) -> (Color32, &'static str) {
    match (l.instant, l.seller) {
        (true, _) => (INSTANT, "Instant buyout"),
        (false, Seller::Online) => (ONLINE, "Seller online"),
        (false, Seller::Afk) => (AFK, "Seller away (AFK)"),
        (false, Seller::Offline) => (OFFLINE, "Seller offline"),
    }
}

/// A small dot in [`seller_state`]'s colour (EE2 shows one by each age).
fn status_dot(ui: &mut Ui, l: &Listing) {
    dot(ui, seller_state(l).0);
}

fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

fn seller_color(seller: Seller) -> Color32 {
    match seller {
        Seller::Online => ONLINE,
        Seller::Afk => AFK,
        Seller::Offline => OFFLINE,
    }
}

/// A listed item as its tooltip shows it: name, properties, mods with their
/// tiers, corruption, the seller's note and whether they are online.
fn listing_details(ui: &mut Ui, l: &Listing) {
    let d = &l.details;
    ui.set_max_width(TOOLTIP_WIDTH);
    match super::look::current(ui.ctx()) {
        // With the game's look, the listing is shown as the game shows the
        // item (Ches's ask, 2026-12-19: the price check should look like
        // the game's tooltips): its name in the rarity's header bar, every
        // line centred. The listing's own rarity isn't kept, but a search
        // finds items of the checked item's rarity, whose dress is set.
        Some(_) => {
            let lines: Vec<&str> = if d.name.is_empty() {
                vec![if d.base_type.is_empty() {
                    d.title.as_str()
                } else {
                    d.base_type.as_str()
                }]
            } else {
                vec![d.name.as_str(), d.base_type.as_str()]
            };
            // As wide as the tooltip: the separators and the comparison
            // below take its whole width, so a narrower bar sat at the
            // left (Ches, 2026-12-19: "the title header ... not centered").
            let width = ui.available_width();
            super::look::title_bar(ui, &lines, width);
            ui.vertical_centered(|ui| {
                listing_picture(ui, d.art.as_deref());
                listing_lines(ui, l)
            });
        }
        None => {
            ui.label(RichText::new(&d.title).strong());
            listing_lines(ui, l);
        }
    }
    // The window is only as tall as the panel: say how tall this tooltip
    // is, so the window can grow to hold it.
    let height = ui.min_rect().height();
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::unique(TOOLTIP_HEIGHT), height));
}

/// The widest a listing's tooltip gets: longer lines wrap.
const TOOLTIP_WIDTH: f32 = 380.0;

/// The tallest a listing's picture is drawn, in points: a body armour's
/// art (2x3 cells) at about the size the game's inventory shows it,
/// without the tooltip growing past the screen.
const LISTING_PICTURE: f32 = 104.0;

/// The listing's item picture, centred under its header (Ches asked,
/// 2026-12-19, for the tooltips to show the item's image as the game's
/// do). The picture comes from the game's files through the same store the
/// gem pictures use (`gem_icons::art_texture`): asked of the worker the
/// first time it's wanted, so the first hover over a new base may show
/// none until it is extracted. Nothing (no room kept) without one.
fn listing_picture(ui: &mut Ui, art: Option<&str>) {
    let Some(texture) = art.and_then(|a| super::gem_icons::art_texture(ui.ctx(), a)) else {
        return;
    };
    let [w, h] = texture.resolution().map(|v| v as f32);
    // Item art is drawn at 78 pixels a cell: two thirds of that a cell,
    // capped, keeps a ring small and a chest piece from towering.
    let scale = (LISTING_PICTURE / h).min(52.0 / 78.0);
    let size = egui::vec2(w * scale, h * scale);
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(size + egui::vec2(12.0, 12.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, CELL);
    egui::Image::new(&texture).paint_at(ui, egui::Rect::from_center_size(rect.center(), size));
    ui.add_space(2.0);
}

/// A property as the game writes it: the label grey, the value after its
/// colon white ("Physical Damage: 9-18"); a line with no value (the item's
/// class, "Dagger") grey alone.
fn property_line(ui: &mut Ui, property: &str) {
    let style = ui.style().clone();
    let mut job = egui::text::LayoutJob::default();
    let mut add = |text: &str, color: Color32| {
        RichText::new(text).color(color).small().append_to(
            &mut job,
            &style,
            egui::FontSelection::Default,
            egui::Align::Center,
        );
    };
    match property.split_once(": ") {
        Some((label, value)) => {
            add(&format!("{label}: "), MUTED);
            add(value, PROPERTY_VALUE);
        }
        None => add(property, MUTED),
    }
    ui.label(job);
}

/// The white the game writes a property's value in.
const PROPERTY_VALUE: Color32 = Color32::from_gray(225);

/// A listing's lines below its name: properties, mods (with their tiers),
/// and what the panel knows of the seller and the listing.
fn listing_lines(ui: &mut Ui, l: &Listing) {
    use pricer_core::trade::ModGroup;

    let d = &l.details;
    for property in &d.properties {
        property_line(ui, property);
    }
    if !d.mods.is_empty() {
        super::look::separator(ui);
    }
    for m in &d.mods {
        let color = match m.kind {
            ModGroup::Enchant | ModGroup::Rune | ModGroup::Implicit => IMPLICIT,
            ModGroup::Fractured => FRACTURED,
            ModGroup::Explicit => EXPLICIT,
            ModGroup::Desecrated => DESECRATED,
            ModGroup::Crafted => CRAFTED,
        };
        // One label a line (a row of two would take a button's height).
        let mut line = egui::text::LayoutJob::default();
        let style = ui.style();
        RichText::new(&m.text).color(color).append_to(
            &mut line,
            style,
            egui::FontSelection::Default,
            egui::Align::Center,
        );
        if let Some(tier) = &m.tier {
            // `P1` and `S1` are the best tiers, `P2` and `S2` next (as the badges).
            let color = match tier.get(1..) {
                Some("1") | Some("2") => TIER_TOP,
                _ => MUTED,
            };
            RichText::new(format!("  {tier}"))
                .color(color)
                .small()
                .append_to(
                    &mut line,
                    style,
                    egui::FontSelection::Default,
                    egui::Align::Center,
                );
        }
        ui.label(line);
    }
    if d.corrupted {
        ui.label(RichText::new("Corrupted").color(BAD));
    }
    super::look::separator(ui);
    if let Some(note) = &d.note {
        ui.label(RichText::new(note).color(MUTED).small());
    }
    let (color, status) = seller_state(l);
    ui.label(RichText::new(status).color(color).small());
    if l.listed_times > 1 {
        ui.label(
            RichText::new(format!("Listed {} times at this price", l.listed_times))
                .color(MUTED)
                .small(),
        );
    }
    if let Some(v) = l.versus.as_ref().filter(|v| v.verdict.is_some()) {
        versus_details(ui, v);
    }
    if let Some(left) = l.left_out {
        ui.label(
            RichText::new(format!("Not counted in the estimate: {}", left.text()))
                .color(MUTED)
                .small(),
        );
    }
}

const TOOLTIP_HEIGHT: &str = "listing tooltip height";
const TOOLTIP_BOTTOM: &str = "listing tooltip bottom";
/// Between a row's bottom and its tooltip's content: the gap below the
/// pointer, the tooltip's frame, and room to spare.
const TOOLTIP_ROOM: f32 = 40.0;

/// After a row's tooltip was drawn: how far down it may reach, from the row
/// (which doesn't move as the window grows) and the tooltip's height.
fn note_tooltip(ctx: &egui::Context, row: egui::Rect) {
    let id = egui::Id::unique(TOOLTIP_HEIGHT);
    if let Some(height) = ctx.data_mut(|d| d.remove_temp::<f32>(id)) {
        let bottom = row.max.y + height + TOOLTIP_ROOM;
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(TOOLTIP_BOTTOM), bottom));
    }
}

/// How far down (in points) a listing tooltip drawn this frame may reach;
/// forgets it, so the next frame starts afresh.
pub fn take_tooltip_bottom(ctx: &egui::Context) -> Option<f32> {
    ctx.data_mut(|d| d.remove_temp::<f32>(egui::Id::unique(TOOLTIP_BOTTOM)))
}

/// The search's filters (the item's, the listings' and the mods'), in a
/// section closed at first: most checks are read without them.
fn search_filters(ui: &mut Ui, plan: &mut QueryPlan, icons: &mut Icons, id: egui::IdSalt) {
    top_mods_line(ui, plan);
    egui::CollapsingHeader::new("Search filters")
        .id_salt(id)
        .default_open(false)
        .show(ui, |ui| {
            item_filters(ui, plan);
            egui::ScrollArea::vertical()
                .id_salt("stats")
                .max_height(220.0)
                .show(ui, |ui| {
                    stats(ui, plan, icons);
                });
        });
}

/// The item's own filters (its base, item level, quality, sockets,
/// corruption) and the search's (listing status, age, currency).
fn item_filters(ui: &mut Ui, plan: &mut QueryPlan) {
    ui.horizontal_wrapped(|ui| {
        if let Some(base) = plan.item_base.clone() {
            let mut on = plan.base_type.is_some();
            if ui
                .checkbox(&mut on, base.as_str())
                .on_hover_text("Only this base; off searches the whole item class")
                .changed()
            {
                plan.base_type = on.then_some(base);
            }
        }
        min_filter(ui, "ilvl", &mut plan.item_level);
        min_filter(ui, "quality", &mut plan.quality);
        min_filter(ui, "gem level", &mut plan.gem_level);
        min_filter(ui, "area level", &mut plan.area_level);
        min_filter(ui, "rune sockets", &mut plan.rune_sockets);
        if let Some(c) = &mut plan.corrupted {
            let text = if c.value {
                "corrupted"
            } else {
                "not corrupted"
            };
            ui.checkbox(&mut c.enabled, text)
                .on_hover_text("Off: corrupted or not");
        }
    });
    ui.horizontal_wrapped(|ui| {
        let statuses = [
            (ListingStatus::Securable, "instant buyout"),
            (ListingStatus::Available, "instant or in person"),
            (ListingStatus::Online, "seller online"),
            (ListingStatus::Any, "any seller"),
        ];
        let label = |s| {
            statuses
                .iter()
                .find(|(x, _)| *x == s)
                .map_or("", |(_, l)| *l)
        };
        egui::ComboBox::from_id_salt("status")
            .selected_text(label(plan.status))
            .show_ui(ui, |ui| {
                for (s, l) in statuses {
                    ui.selectable_value(&mut plan.status, s, l);
                }
            });
        egui::ComboBox::from_id_salt("listed")
            .selected_text(format!("listed: {}", plan.listed.label()))
            .show_ui(ui, |ui| {
                for l in Listed::ALL {
                    ui.selectable_value(&mut plan.listed, l, l.label());
                }
            });
        egui::ComboBox::from_id_salt("price")
            .selected_text(format!("price: {}", plan.price_in.label()))
            .show_ui(ui, |ui| {
                for p in PriceIn::ALL {
                    ui.selectable_value(&mut plan.price_in, p, p.label());
                }
            });
        ui.checkbox(&mut plan.collapse, "one a seller")
            .on_hover_text("One listing from each seller; off counts a seller's repeats (×N)");
    });
}

/// A number filter: a checkbox and its minimum, when the item has one.
fn min_filter(ui: &mut Ui, label: &str, filter: &mut Option<MinFilter>) {
    if let Some(f) = filter {
        ui.checkbox(&mut f.enabled, label);
        ui.add_enabled(
            f.enabled,
            egui::DragValue::new(&mut f.min).speed(0.2).prefix("≥ "),
        )
        .on_hover_text(format!("This item's: {}", f.value));
    }
}

/// The filters, each with a checkbox and its bounds to edit.
fn stats(ui: &mut Ui, plan: &mut QueryPlan, icons: &mut Icons) {
    // Physical and elemental DPS each get a row: a hybrid weapon's top-mods
    // search turns both on (`pricer_core::quick`).
    for dps in &mut plan.dps {
        ui.horizontal(|ui| {
            let name = match dps.kind {
                pricer_core::query::DpsKind::Pdps => "Physical DPS",
                pricer_core::query::DpsKind::Edps => "Elemental DPS",
            };
            let at_q20 = dps.kind == pricer_core::query::DpsKind::Pdps;
            let checkbox = ui.checkbox(
                &mut dps.enabled,
                format!("{name} ({})", amount_text(dps.value)),
            );
            if at_q20 {
                checkbox.on_hover_text(
                    "At 20% quality, as the trade site compares it (the item's own when it has more, or can't be changed)",
                );
                ui.label(RichText::new("at q20").small().color(MUTED));
            }
            ui.label("min");
            ui.add(egui::DragValue::new(&mut dps.min).speed(1.0));
        });
    }
    for d in &mut plan.defences {
        ui.horizontal(|ui| {
            ui.checkbox(
                &mut d.enabled,
                format!("{} {}", d.kind.name(), amount_text(d.value)),
            )
            .on_hover_text(
                "At 20% quality, as the trade site compares it (the item's own when it has more, or can't be changed)",
            );
            ui.label(RichText::new("at q20").small().color(MUTED));
            ui.label("min");
            ui.add(egui::DragValue::new(&mut d.min).speed(1.0));
        });
    }
    // Waystone and tablet tiers say little about price (EE2 hides them too).
    let show_tiers = !plan
        .category
        .as_deref()
        .is_some_and(|c| c.starts_with("map."));
    for stat in &mut plan.stats {
        // A filler row's faint red band, painted under the row once its
        // size is known.
        let band = ui.painter().add(egui::Shape::Noop);
        // Wrapped: a long line's bounds go below it, not past the panel's edge.
        let row = ui.horizontal_wrapped(|ui| {
            let text = stat.text.replace('\n', " / ");
            if stat.searchable() {
                let check = ui.checkbox(&mut stat.enabled, text);
                if let Some(f) = &stat.filler {
                    if take_forced_filler_tooltip(ui.ctx()) {
                        check.show_tooltip_ui(|ui| filler_tooltip(ui, f, icons));
                    } else {
                        check.on_hover_ui(|ui| filler_tooltip(ui, f, icons));
                    }
                }
                if let Some(tier) = stat.tier.filter(|_| show_tiers) {
                    tier_badge(ui, tier, stat.affix, stat.filler.is_some());
                }
                if let Some(f) = &stat.filler {
                    filler_badge(ui, f, icons);
                }
                if let Some(worth) = stat.worth {
                    worth_badge(ui, worth);
                }
                if stat.option.is_none() {
                    bound(ui, "min", &mut stat.min, stat.value);
                    bound(ui, "max", &mut stat.max, stat.value);
                }
            } else {
                ui.label(RichText::new(text).color(MUTED))
                    .on_hover_text("The trade site has no filter for this line");
            }
        });
        if stat.filler.is_some() {
            let r = row.response.rect;
            let full = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), r.y_range());
            ui.painter().set(
                band,
                egui::Shape::rect_filled(full.expand2(egui::vec2(2.0, 1.0)), 3.0, FILLER_BAND),
            );
        }
    }
    for line in &plan.unmatched {
        ui.label(RichText::new(line).color(MUTED))
            .on_hover_text("No trade stat matches this line");
    }
}

/// "Searching by: +241 total maximum Life 6.5 · Armour": what a top-mods
/// search asks for, each mod with its worth, above the (closed) Search
/// filters. Ches asked (2026-12-19) to see the ratings while price
/// checking, and the filters, where every mod's badge is, start closed: this
/// line shows the ones that decide the price without opening them.
fn top_mods_line(ui: &mut Ui, plan: &QueryPlan) {
    if plan.selection != Some(pricer_core::quick::Selection::Top) {
        return;
    }
    super::look::line(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 1.0);
        ui.label(RichText::new("Searching by:").small().color(MUTED))
            .on_hover_text(
                "Top mods: the mods the price hangs on, at most 4, by what buyers pay \
                 for each (out of 10) at its tier. \"Search all mods\" searches every \
                 mod that isn't filler",
            );
        let mut first = true;
        let mut sep = |ui: &mut Ui| {
            if !std::mem::take(&mut first) {
                ui.label(RichText::new("·").small().color(MUTED));
            }
        };
        for d in plan.dps.iter().filter(|d| d.enabled) {
            sep(ui);
            let name = match d.kind {
                pricer_core::query::DpsKind::Pdps => "Physical DPS",
                pricer_core::query::DpsKind::Edps => "Elemental DPS",
            };
            ui.label(RichText::new(name).small());
        }
        for d in plan.defences.iter().filter(|d| d.enabled) {
            sep(ui);
            ui.label(RichText::new(d.kind.name()).small());
        }
        for s in plan.stats.iter().filter(|s| s.enabled) {
            sep(ui);
            ui.label(RichText::new(s.text.replace('\n', " / ")).small());
            if let Some(worth) = s.worth {
                worth_badge(ui, worth);
            }
        }
    });
}

/// A mod's worth out of 10 (`pricer_core::quick`): gold from 7 (what
/// builds chase), plain from 3.5 (enough for top mods to search it),
/// grey below.
fn worth_badge(ui: &mut Ui, worth: f64) {
    let color = if worth >= 7.0 {
        TIER_TOP
    } else if worth >= pricer_core::quick::FLOOR {
        ui.visuals().text_color()
    } else {
        MUTED
    };
    ui.label(RichText::new(format!("{worth:.1}")).small().color(color))
        .on_hover_text(format!(
            "Worth {worth:.1} of 10: what buyers pay for this mod at its tier. Top mods \
             searches the best 4 worth {:.1} or more",
            pricer_core::quick::FLOOR
        ));
}

/// A muted orange: a warning, softer than BAD.
const FILLER: Color32 = Color32::from_rgb(200, 140, 80);
/// The faint red behind a filler mod's row.
const FILLER_BAND: Color32 = Color32::from_rgba_premultiplied(48, 12, 12, 48);

/// "filler" beside a mod that rarely adds to the price (`filler::of`).
fn filler_badge(ui: &mut Ui, f: &Filler, icons: &mut Icons) {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, FILLER))
        .corner_radius(3.0)
        .inner_margin(egui::Margin::symmetric(4, 0))
        .show(ui, |ui| {
            ui.label(RichText::new("filler").small().color(FILLER));
        })
        .response
        .on_hover_ui(|ui| filler_tooltip(ui, f, icons));
}

/// Set (for one frame) by `preview --hover-filler`: the first filler mod
/// shows its tooltip as if hovered.
pub const FORCE_FILLER_TOOLTIP: &str = "force-filler-tooltip";

fn take_forced_filler_tooltip(ctx: &egui::Context) -> bool {
    let id = egui::Id::unique(FORCE_FILLER_TOOLTIP);
    ctx.data_mut(|d| d.remove_temp::<bool>(id)).unwrap_or(false)
}

/// "vs your Gloves (Grim Grasp): +40 armour · -30% fire res (uncaps you
/// by 10%)": the item against what the Path of Building build wears there.
/// The worn item's name shows its mods when hovered.
fn versus_worn(ui: &mut Ui, y: &Yours) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 1.0);
        ui.label(
            RichText::new(format!("vs your {}", y.slot))
                .small()
                .color(MUTED),
        );
        ui.label(RichText::new(y.item.title()).small())
            .on_hover_ui(|ui| {
                ui.label(RichText::new(y.item.title()).strong());
                ui.label(RichText::new("in your build").small().color(MUTED));
                super::look::separator(ui);
                for m in &y.item.mods {
                    let color = match m.kind {
                        pricer_core::item::ModKind::Implicit
                        | pricer_core::item::ModKind::Rune
                        | pricer_core::item::ModKind::Enchant => IMPLICIT,
                        pricer_core::item::ModKind::Desecrated => DESECRATED,
                        pricer_core::item::ModKind::Fractured => FRACTURED,
                        pricer_core::item::ModKind::Crafted => CRAFTED,
                        _ => EXPLICIT,
                    };
                    for line in &m.lines {
                        ui.label(RichText::new(&line.text).color(color));
                    }
                }
                if y.item.corrupted {
                    ui.label(RichText::new("Corrupted").color(BAD));
                }
            });
        if y.deltas.is_empty() {
            ui.label(
                RichText::new(format!("· {}", pricer_core::pob::NO_TOTALS_CHANGE))
                    .small()
                    .color(MUTED),
            );
        }
        for (i, d) in y.deltas.iter().enumerate() {
            let sep = if i == 0 { ":" } else { "·" };
            ui.label(RichText::new(sep).small().color(MUTED));
            // Each piece whole on a line: "-18% cold res" never splits.
            let whole =
                |text: RichText| egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend);
            let color = if d.change() >= 0.0 { RISING } else { BAD };
            ui.add(whole(RichText::new(d.text()).small().color(color)));
            if let Some(note) = &d.note {
                let warn = note.starts_with("uncaps") || note.starts_with("below");
                let color = if warn { BAD } else { MUTED };
                ui.add(whole(
                    RichText::new(format!("({note})")).small().color(color),
                ));
            }
        }
    });
}

/// "PoB, Ring 1: -6.8% DPS (253,606 -> 236,280) · +23 Total Life": Path of
/// Building's own calculation for each slot the item could go in; the
/// line's tooltip has all PoB's changes, as its item tooltip lists them.
/// With more than one skill in the build, a dropdown picks the skill the
/// numbers are for: the name picked comes back (empty: the build's own
/// main skill).
pub(super) fn pob_says(ui: &mut Ui, pob: &PobCalc) -> Option<String> {
    let small = |t: &str| RichText::new(t).small();
    let mut picked = None;
    match pob {
        PobCalc::Asking => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(small("Path of Building is working out your DPS...").color(MUTED));
            });
        }
        PobCalc::Failed(e) => {
            let short: String = e.lines().next().unwrap_or(e).chars().take(90).collect();
            ui.label(small(&format!("Path of Building: {short}")).color(MUTED))
                .on_hover_text(e);
        }
        PobCalc::Got(answer) => {
            picked = skill_picker(ui, &answer.build);
            if answer.slots.is_empty() {
                ui.label(small("Path of Building: no slot of your build takes it").color(MUTED));
            }
            for s in &answer.slots {
                pob_slot(ui, answer, s);
            }
        }
    }
    picked
}

/// The text the build's own main skill has in the skill dropdown.
pub const BUILDS_OWN_SKILL: &str = "the build's main skill";

/// "DPS for [skill v]": which of the build's skills PoB's numbers are
/// for. The name picked, when one is (empty: the build's own).
/// "PoB's numbers for [skill]": the build's skills to pick from, when it
/// has more than one; the name picked (empty: the build's own).
pub(super) fn skill_picker(ui: &mut Ui, build: &pricer_core::pob::CalcBuild) -> Option<String> {
    skill_picker_labelled(ui, build, "PoB's numbers for")
}

/// [`skill_picker`] after words of the caller's: the build optimizer's
/// goal reads as a sentence, "Get the most [Poison DPS] for [Viper
/// Strike]".
pub(super) fn skill_picker_labelled(
    ui: &mut Ui,
    build: &pricer_core::pob::CalcBuild,
    words: &str,
) -> Option<String> {
    if build.skills.len() < 2 {
        return None;
    }
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(RichText::new(words).small().color(MUTED));
        let current = build.main_name().unwrap_or(BUILDS_OWN_SKILL);
        let icon = super::gem_icons::size_for(ui, egui::TextStyle::Small);
        // Rows: the build's own pick, then each skill (a count only: it
        // decides whether the list gets a search box).
        super::dropdown::combo(
            ui,
            "pob skill",
            build.skills.len() + 1,
            |c| match build.main_name() {
                // The skill's icon beside its name, in the box as in the
                // list (Ches: every skill mentioned gets its icon).
                Some(name) => c.selected_text((
                    super::gem_icons::skill_atom(name, icon),
                    RichText::new(current).small(),
                )),
                None => c.selected_text(RichText::new(current).small()),
            },
            |ui, search| {
                // The one in use picked again changes nothing here.
                picked = skill_rows(ui, search, build, true)
                    .filter(|p| p.is_empty() || build.main_name() != Some(p.as_str()));
            },
        )
        .response
        .on_hover_text(
            "The skill Path of Building works your DPS out for. Kept for later \
                 checks (pob_skill); the build file isn't changed.",
        );
    });
    picked
}

/// The rows of [`skill_picker`]'s list: the build's own pick, then each of
/// its skills. The one picked now (empty: the build's own); the skill in
/// use too, for a list that also holds other things (the passive tree's
/// skill rotations), where picking it again means something. `mark`: the
/// skill in use is highlighted (not while a rotation is what's picked: two
/// rows would look chosen).
pub(super) fn skill_rows(
    ui: &mut Ui,
    search: &super::dropdown::Search,
    build: &pricer_core::pob::CalcBuild,
    mark: bool,
) -> Option<String> {
    let mut picked = None;
    if let Some(row) = search.row(ui, false, RichText::new(BUILDS_OWN_SKILL).small()) {
        row.response
            .on_hover_text("The main skill the build itself has picked");
        if row.picked {
            picked = Some(String::new());
        }
    }
    let mut seen: Vec<&str> = Vec::new();
    for skill in &build.skills {
        // Two groups with one skill: listed once (the first is used).
        if seen.contains(&skill.name.as_str()) {
            continue;
        }
        seen.push(&skill.name);
        let on = mark && build.main == Some(skill.at);
        if search
            .skill_row_small(ui, on, &skill.name, RichText::new(&skill.name).small())
            .is_some_and(|r| r.picked)
        {
            picked = Some(skill.name.clone());
        }
    }
    picked
}

fn pob_slot(ui: &mut Ui, answer: &CalcAnswer, s: &CalcSlot) {
    let whole = |text: RichText| egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend);
    let row = ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 1.0);
        ui.label(
            RichText::new(format!("{}:", answer.slot_label(s)))
                .small()
                .color(MUTED),
        );
        match (s.dps_text(), s.dps_change_pct()) {
            (Some(text), Some(pct)) => {
                let color = if pct.abs() < 0.05 {
                    MUTED
                } else if pct > 0.0 {
                    RISING
                } else {
                    BAD
                };
                ui.add(whole(RichText::new(text).small().strong().color(color)));
            }
            _ if s.lines.is_empty() => {
                ui.label(RichText::new("no change").small().color(MUTED));
            }
            _ => {}
        }
        for l in s.key_lines() {
            ui.label(RichText::new("·").small().color(MUTED));
            let color = if l.good { RISING } else { BAD };
            ui.add(whole(RichText::new(&l.text).small().color(color)));
        }
    });
    row.response.on_hover_ui(|ui| {
        let skill = answer.build.skill.as_deref().unwrap_or("the main skill");
        let replacing = s
            .replacing
            .as_deref()
            .map(|r| format!(" (replacing {r})"))
            .unwrap_or_default();
        ui.label(RichText::new(format!("Equipping this in {}{replacing}", s.slot)).strong());
        let whose = if answer.build.minion {
            ", its minion"
        } else {
            ""
        };
        ui.label(
            RichText::new(format!("Path of Building, for {skill}{whose}"))
                .small()
                .color(MUTED),
        );
        super::look::separator(ui);
        if s.lines.is_empty() {
            ui.label("No change.");
        }
        for l in &s.lines {
            let color = if l.good { RISING } else { BAD };
            ui.label(RichText::new(&l.text).color(color));
        }
    });
}

/// The waystone check: each mod with its mark, the mods to avoid in red and
/// the ones wanted in green. A mark is a button: a click moves the mod to
/// the next list (none, avoid, want), kept in the config.
///
/// Under each mod, what it does to the character ([`MapEffect`]), and above
/// them all what the whole map comes to. The panel never says whether to run
/// it: that is the player's call, and no one knows a monster's exact hits
/// (Ches, 2026-12-26, who runs very juiced maps anyway).
fn waystone_check(ui: &mut Ui, check: &Check, map: Option<&MapCheck>) -> Option<Action> {
    let effects: &[RowEffect] = match map.map(|m| &m.effect) {
        Some(Some(Ok(effect))) => {
            map_effect(ui, effect);
            &effect.rows
        }
        Some(Some(Err(e))) => {
            let short: String = e.lines().next().unwrap_or(e).chars().take(90).collect();
            ui.label(
                RichText::new(format!("What this map does to you: {short}"))
                    .small()
                    .color(MUTED),
            )
            .on_hover_text(e);
            &[]
        }
        Some(None) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new("Working out what this map does to you...")
                        .small()
                        .color(MUTED),
                );
            });
            &[]
        }
        None => &[],
    };
    let mut action = None;
    let avoid = check.count(Mark::Avoid);
    let want = check.count(Mark::Want);
    let summary = match (avoid, want) {
        (0, 0) => "Waystone check: nothing marked".to_owned(),
        (0, w) => format!("Waystone check: {w} wanted, nothing to avoid"),
        (1, w) => format!("Waystone check: 1 mod to avoid · {w} wanted"),
        (a, w) => format!("Waystone check: {a} mods to avoid · {w} wanted"),
    };
    let color = if avoid > 0 {
        BAD
    } else if want > 0 {
        RISING
    } else {
        MUTED
    };
    ui.label(RichText::new(summary).strong().color(color))
        .on_hover_text("Click a mod's mark to change it: none, avoid, want. Your marks are kept in the config (waystone_avoid, waystone_want).");
    for (i, line) in check.rows.iter().enumerate() {
        ui.horizontal(|ui| {
            let (word, color) = match line.mark {
                Some(Mark::Avoid) => ("avoid", BAD),
                Some(Mark::Want) => ("want", RISING),
                None => ("·", MUTED),
            };
            let button = egui::Button::new(RichText::new(word).small().color(color))
                .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.6)))
                .fill(Color32::TRANSPARENT)
                .min_size(egui::vec2(44.0, 0.0));
            let next = Mark::next(line.mark);
            let hint = match next {
                Some(Mark::Avoid) => "Click to mark this mod to avoid",
                Some(Mark::Want) => "Click to mark this mod as wanted",
                None => "Click to unmark this mod",
            };
            if ui.add(button).on_hover_text(hint).clicked() {
                action = Some(Action::MarkWaystone(line.templates.clone(), next));
            }
            let text = RichText::new(&line.text);
            let text = match line.mark {
                Some(_) => text.color(color),
                None => text,
            };
            // Wrapped: a hybrid's two lines mustn't widen the panel.
            ui.add(egui::Label::new(text).wrap());
        });
        if let Some(effect) = effects.get(i).filter(|e| !e.text.is_empty()) {
            ui.horizontal(|ui| {
                // Under the mod's words, past its mark.
                ui.add_space(44.0 + ui.spacing().item_spacing.x);
                let (text, color) = if effect.hurts {
                    (format!("Hurts you: {}", effect.text), BAD)
                } else {
                    (effect.text.clone(), MUTED)
                };
                ui.add(egui::Label::new(RichText::new(text).small().color(color)).wrap());
            });
        }
    }
    // Here, because the marks above are what it searches by.
    if ui
        .small_button("Find waystones in your stash...")
        .on_hover_text("Text for the stash's search box that lights up the maps you want")
        .clicked()
    {
        action = Some(Action::StashSearch);
    }
    action
}

/// The character in a map without mods beside this one: the biggest hits
/// survived, the hit pool, what else changes, and how much longer kills take.
fn map_effect(ui: &mut Ui, effect: &MapEffect) {
    ui.label(RichText::new("You in this map").strong())
        .on_hover_text(
            "Your character in a map without mods, then in this one, by Path of Building. A hit \
             is measured as the monster would deal it without the map's mods, so it falls when \
             the map makes monsters hit harder. What a particular monster hits for isn't known, \
             so this can't say what will kill you.",
        );
    egui::Grid::new("map-effect")
        .num_columns(4)
        .spacing(egui::vec2(12.0, 2.0))
        .show(ui, |ui| {
            // Which number is which: two bare columns don't say.
            ui.label("");
            ui.label(RichText::new("No mods").small().color(MUTED));
            ui.label(RichText::new("This map").small().color(MUTED));
            ui.end_row();
            for l in &effect.lines {
                let color = match (l.change.as_str(), l.worse) {
                    ("same", _) => MUTED,
                    (_, true) => BAD,
                    (_, false) => RISING,
                };
                ui.label(&l.label);
                ui.label(RichText::new(&l.before).color(MUTED));
                ui.label(&l.after);
                ui.label(RichText::new(&l.change).color(color));
                ui.end_row();
            }
        });
    if let Some(kill) = &effect.kill {
        let text = RichText::new(match &effect.skill {
            Some(skill) => format!("Kills with {skill} take {kill}"),
            None => format!("Kills take {kill}"),
        });
        match &effect.skill {
            Some(skill) => super::gem_icons::skill_label(ui, skill, text),
            None => ui.label(text),
        }
        .on_hover_text("Tougher monsters and less damage from you, against a map without mods.");
    }
    super::look::separator(ui);
}

/// Room for the omen and currency icons at the start of a removal line,
/// so the lines' text starts in one column.
const REMOVAL_ICON: f32 = 26.0;
const REMOVAL_ICONS: usize = 2;

/// One way to remove a filler mod: its omen and currency icons (the names
/// stay in the text, for when there are no icons), then the text.
fn removal_row(ui: &mut Ui, r: &Removal, icons: &mut Icons) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let gutter = REMOVAL_ICONS as f32 * (REMOVAL_ICON + 2.0);
        ui.allocate_ui_with_layout(
            egui::vec2(gutter, REMOVAL_ICON),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(gutter);
                for id in &r.uses {
                    match icons.get(ui.ctx(), id) {
                        Some(texture) => {
                            ui.add(
                                egui::Image::new(&texture)
                                    .fit_to_exact_size(egui::vec2(REMOVAL_ICON, REMOVAL_ICON)),
                            );
                        }
                        None => {
                            ui.allocate_exact_size(
                                egui::vec2(REMOVAL_ICON, REMOVAL_ICON),
                                egui::Sense::hover(),
                            );
                        }
                    }
                }
            },
        );
        ui.add_space(4.0);
        // A note (the hybrid's other line goes too; nothing can remove
        // it) is a warning.
        let text = if r.uses.is_empty() {
            RichText::new(&r.text).color(FILLER)
        } else {
            RichText::new(&r.text)
        };
        ui.add(egui::Label::new(text).wrap());
    });
}

/// Why a mod is filler, and which omen and currency could take it off.
fn filler_tooltip(ui: &mut Ui, f: &Filler, icons: &mut Icons) {
    ui.set_max_width(380.0);
    ui.label(
        RichText::new(format!("Filler: {}.", f.why))
            .color(FILLER)
            .strong(),
    );
    ui.label(
        "Rarely adds to the price, and takes an affix slot. Off in the search: \
         searching for it only narrows the listings.",
    );
    if !f.remove.is_empty() {
        ui.add_space(4.0);
        ui.label(RichText::new("To remove it").strong());
        for r in &f.remove {
            removal_row(ui, r, icons);
        }
    }
}

const TIER_TOP: Color32 = Color32::from_rgb(232, 196, 104);

/// A mod's tier as EE2 marks it: tier 1 (the best) filled yellow, tier 2
/// outlined yellow, the rest grey. Hovering says which affix and tier.
/// A tier badge; `filler` draws it grey whatever the tier, since a top
/// roll of a filler mod is worth no more than a low one.
fn tier_badge(ui: &mut Ui, tier: u32, affix: Option<pricer_core::item::Affix>, filler: bool) {
    use pricer_core::item::Affix;
    let (text, fill, stroke) = match tier {
        _ if filler => (MUTED, Color32::TRANSPARENT, Color32::from_gray(70)),
        1 => (Color32::from_gray(20), TIER_TOP, TIER_TOP),
        2 => (TIER_TOP, Color32::TRANSPARENT, TIER_TOP),
        _ => (MUTED, Color32::TRANSPARENT, Color32::from_gray(70)),
    };
    let kind = match affix {
        Some(Affix::Prefix) => "Prefix",
        Some(Affix::Suffix) => "Suffix",
        _ => "Modifier",
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, stroke))
        .corner_radius(3.0)
        .inner_margin(egui::Margin::symmetric(4, 0))
        .show(ui, |ui| {
            ui.label(
                RichText::new(format!("T{tier}"))
                    .small()
                    .strong()
                    .color(text),
            );
        })
        .response
        .on_hover_text(format!("{kind}, tier {tier} (1 is the best)"));
}

/// A bound: blank (off) or a number; a click on "min"/"max" turns it on at the item's value.
fn bound(ui: &mut Ui, label: &str, bound: &mut Option<f64>, value: Option<f64>) {
    match bound {
        Some(v) => {
            if ui
                .small_button(label)
                .on_hover_text("Click to remove this bound")
                .clicked()
            {
                *bound = None;
            } else {
                ui.add(egui::DragValue::new(v).speed(0.5));
            }
        }
        None => {
            if ui
                .small_button(RichText::new(label).color(MUTED))
                .on_hover_text("Click to add this bound")
                .clicked()
            {
                *bound = Some(value.unwrap_or(0.0));
            }
        }
    }
}

/// The tallest the release notes in the "Updated to" notice get before
/// they scroll.
const NOTES_HEIGHT: f32 = 360.0;

/// What the releases an update brought changed: each release's bullets,
/// under its version when there are several.
fn release_notes(ui: &mut egui::Ui, notes: &[pricer_core::update::Notes]) {
    if notes.is_empty() {
        return;
    }
    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .id_salt("release_notes")
        .max_height(NOTES_HEIGHT)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for release in notes {
                if notes.len() > 1 {
                    ui.add_space(2.0);
                    ui.label(RichText::new(release.version.as_str()).weak());
                }
                for item in &release.items {
                    ui.horizontal_top(|ui| {
                        ui.label("•");
                        ui.add(egui::Label::new(item.as_str()).wrap());
                    });
                }
            }
        });
    ui.add_space(4.0);
}
