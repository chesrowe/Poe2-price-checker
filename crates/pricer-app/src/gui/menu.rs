//! The floating menu button over the game (drag it anywhere), and the list
//! it opens: one row for each of the app's windows (Market at a glance, the
//! Loot filter, the campaign tracker, the Path of Building windows, the Trader, the
//! crafting simulator, the Settings). A
//! row opens its window, or closes it when open (it is lit then).
//!
//! The button and the list are small always-on-top windows of their own
//! that never take the keyboard from the game.

use eframe::egui::{self, Color32, Rect, Ui, pos2, vec2};

use super::panel::{MUTED, PRICE};

/// A floating button over the game: its own small always-on-top window.
pub struct Floating {
    /// The window's title, to find it (its style is set by hand).
    pub title: &'static str,
    /// egui's name for its window.
    pub id: &'static str,
    pub tip: &'static str,
    /// The tip while it shows a count (favourites moved).
    pub tip_news: &'static str,
}

/// The menu button.
pub const MENU_BUTTON: Floating = Floating {
    title: "poe2-pricer menu button",
    id: "menu-button",
    tip: "Market, Campaign, Trader, Settings... (drag to move)",
    tip_news: "Market at a glance: favourites moved (drag to move)",
};

/// The button's size, in points: the game's menu button's shape.
pub const BUTTON_SIZE: [f32; 2] = [61.0, 34.0];

/// The list's window title (found by it, to keep it from taking the
/// keyboard and to tell a click on it from one outside).
pub const LIST_TITLE: &str = "poe2-pricer menu";
/// The list's narrowest width, and each row's height, in points.
///
/// The width is only a floor: the list is as wide as its longest row in the
/// font it is drawn in (`measure`). It used to be a fixed 260 points, which
/// fit the labels in egui's own font but cut off the longest, such as
/// "Passive tree and next passives (PoB)", once the game's wider
/// small-caps font was used (Ches, 2026-12-18).
const LIST_MIN_WIDTH: f32 = 260.0;
/// The widest the list gets, whatever a label: a guard against a label
/// someone makes very long, not a width any row is meant to reach.
const LIST_MAX_WIDTH: f32 = 560.0;
const ROW_HEIGHT: f32 = 28.0;
const LIST_MARGIN: f32 = 6.0;
/// A row's text starts this far in from its left edge, and its right-hand
/// note ("open", its hotkey, a count) ends this far in from its right.
const ROW_PAD: f32 = 10.0;
/// The least room between a row's label and its right-hand note.
const NOTE_GAP: f32 = 16.0;
/// The size of the hovered row's description under the rows.
const TIP_SIZE: f32 = 12.5;
/// Room above and below the description, and the line over it.
const TIP_PAD: f32 = 6.0;
/// What the description area says while no row is hovered.
const TIP_IDLE: &str = "Hover a row to see what it opens";
/// The description of the crafting simulator's row while it can't open.
const TIP_DISABLED: &str = "Open an item in it from a price check's Craft button";

/// A window the menu opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Entry {
    Market,
    LootFilter,
    Campaign,
    Checkup,
    Road,
    Sheet,
    Calcs,
    Rotation,
    PobConfig,
    Skills,
    Items,
    Tree,
    Build,
    Optimizer,
    Trader,
    Craft,
    Ask,
    Settings,
    /// The build's history: a tab beside `Build`, with no hotkey.
    History,
    /// The rest of the log's screens: tabs beside `Road`, with no hotkeys.
    Maps,
    Deaths,
    BossTimes,
    /// The window with what the game's log tells: the campaign, then the
    /// endgame. (Ches's plan names it: the campaign made "Endgame tracker",
    /// what the last four tabs were called, a poor fit.)
    Progress,
    /// The window with the app's settings and the loot filter as its tabs.
    /// `Settings` is the first of them.
    Setup,
    /// The window about the character playing: its build's screens as tabs,
    /// its sheet (`Sheet`) beside them.
    Character,
    /// The window with the optimizer and the Trader as its tabs. It has no
    /// hotkey of its own: each tab's opens it there.
    Upgrades,
}

impl Entry {
    /// Every screen with a hotkey, in the order of `Config::window_hotkeys`.
    pub const ALL: [Entry; 18] = [
        Entry::Market,
        Entry::LootFilter,
        Entry::Campaign,
        Entry::Checkup,
        Entry::Road,
        Entry::Sheet,
        Entry::Calcs,
        Entry::Rotation,
        Entry::PobConfig,
        Entry::Skills,
        Entry::Items,
        Entry::Tree,
        Entry::Build,
        Entry::Optimizer,
        Entry::Trader,
        Entry::Craft,
        Entry::Ask,
        Entry::Settings,
    ];

    /// The list's rows (and the tray's), in order: the windows. What is a
    /// tab of one has no row of its own (Ches, 2026-12-26: as few windows
    /// as possible).
    pub const ROWS: [Entry; 7] = [
        Entry::Market,
        Entry::Character,
        Entry::Upgrades,
        Entry::Craft,
        Entry::Progress,
        // A chat fits in none of the others (Ches's pick, 2026-12-26).
        Entry::Ask,
        Entry::Setup,
    ];

    /// The game's picture beside its name, in the menu's list and on its
    /// tab: a name in `ui_art.txt`.
    pub fn icon(self) -> &'static str {
        match self {
            Entry::Market => "menu-market",
            Entry::Character | Entry::Sheet => "menu-character",
            Entry::Upgrades | Entry::Optimizer => "icon-level-up",
            Entry::Craft => "menu-gem",
            Entry::Ask => "menu-social",
            Entry::Progress | Entry::Road => "menu-trophy",
            Entry::Setup | Entry::Settings => "menu-options",
            Entry::Checkup => "icon-quest",
            Entry::Items => "menu-inventory",
            Entry::Skills => "menu-skills",
            Entry::Tree => "menu-passives",
            Entry::Rotation => "reload",
            Entry::PobConfig => "icon-edit",
            Entry::Calcs => "icon-statistics",
            Entry::History => "icon-journal",
            Entry::Build => "menu-book",
            Entry::Trader => "icon-search",
            Entry::Campaign => "menu-world",
            Entry::Maps => "menu-map",
            Entry::Deaths => "icon-lore",
            // The map's own boss pin is a dark blob on a dark tab.
            Entry::BossTimes => "menu-events",
            Entry::LootFilter => "icon-bag",
        }
    }

    /// The windows with tabs, and theirs in order.
    pub const TABBED: [(Entry, &'static [Entry]); 4] = [
        (
            Entry::Character,
            &[
                // What to fix first, then what the character has, then how
                // the numbers come about.
                Entry::Checkup,
                Entry::Items,
                Entry::Skills,
                Entry::Tree,
                Entry::Rotation,
                Entry::PobConfig,
                Entry::Calcs,
                Entry::History,
                Entry::Build,
            ],
        ),
        (Entry::Upgrades, &[Entry::Optimizer, Entry::Trader]),
        (
            Entry::Progress,
            &[
                Entry::Campaign,
                Entry::Road,
                Entry::Maps,
                Entry::Deaths,
                Entry::BossTimes,
            ],
        ),
        (Entry::Setup, &[Entry::Settings, Entry::LootFilter]),
    ];

    /// Its name on its tab, where the window's title says the rest.
    pub fn tab_label(self) -> &'static str {
        match self {
            Entry::Optimizer => "Optimizer",
            Entry::Trader => "Trade for items",
            Entry::Checkup => "Check-up",
            Entry::Items => "Items",
            Entry::Skills => "Skills",
            Entry::Tree => "Passive tree",
            Entry::Rotation => "Skill rotation",
            Entry::PobConfig => "Configuration",
            Entry::Calcs => "Calcs",
            Entry::Build => "Notes and share",
            Entry::History => "History",
            Entry::Campaign => "Campaign",
            Entry::Settings => "General",
            other => other.label(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Entry::Market => "Market at a glance",
            Entry::Ask => super::ask::WINDOW_TITLE,
            Entry::LootFilter => "Loot filter",
            Entry::Campaign => "Campaign tracker",
            Entry::Checkup => "Check-up: what to fix",
            Entry::Road => "Road to 100",
            Entry::Maps => "Maps",
            Entry::Deaths => "Death journal",
            Entry::BossTimes => "Boss times",
            Entry::Progress => "Progress",
            Entry::Setup => "Settings",
            Entry::Sheet => "Character (PoB)",
            Entry::Calcs => "Calcs (PoB)",
            Entry::Rotation => "Skill rotation (PoB)",
            Entry::PobConfig => "Configuration (PoB)",
            Entry::Skills => "Skills (PoB)",
            Entry::Items => "Items (PoB)",
            Entry::Tree => "Passive tree and next passives (PoB)",
            Entry::History => "Build history",
            Entry::Build => "Build (PoB)",
            Entry::Optimizer => "Build optimizer (PoB)",
            Entry::Trader => "Trade for items (PoB)",
            Entry::Craft => "Crafting simulator",
            Entry::Settings => "Settings",
            Entry::Character => "My character",
            Entry::Upgrades => "Upgrades",
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            Entry::Market => "poe.ninja's prices by category, your favourites and recent checks",
            Entry::Ask => {
                "Chat with Claude, an AI that can look at your character, try changes and check prices"
            }
            Entry::LootFilter => {
                "NeverSink's loot filter with poe.ninja's prices on top: valuable drops \
                 stand out, cheap ones are hidden or dimmed, kept up to date"
            }
            Entry::Campaign => "The campaign's rewards you can miss, and its quest items",
            Entry::Checkup => {
                "What's wrong with the character you're playing, worst first, and how to fix each"
            }
            Entry::Road => "Your XP an hour, the maps to your next level, what a death costs",
            Entry::Maps => "Which maps and waystone mods suit you: time, deaths and XP",
            Entry::Deaths => "Every death: when, where, and what killed you",
            Entry::BossTimes => "How long your bosses take to die, by the hourglass timer",
            Entry::Progress => {
                "What you've done and what's next: the campaign's rewards, the road to \
                 100, your maps, deaths and boss times"
            }
            Entry::Setup => "The app's settings and the loot filter",
            Entry::Calcs => {
                "Path of Building's Calcs tab for the character you're playing, every number broken down"
            }
            Entry::Rotation => {
                "Your skills in the order you use them, and the damage of the whole \
                 rotation: cooldowns, the poison limit, Necrotic Poison"
            }
            Entry::Items => {
                "Path of Building's Items tab for the character you're playing: \
                 try other items in each slot, as a plan"
            }
            Entry::Optimizer => {
                "Let Path of Building search support gems, uniques and passives for the \
                 most damage, defence or any of its stats (it runs in the background)"
            }
            Entry::History => "How your damage and toughness grew, and what changed when",
            Entry::Build => {
                "The build's notes, its build code, and a pobb.in or \
                 poe.ninja link to share it"
            }
            Entry::Tree => {
                "Path of Building's passive tree for the character you're playing: \
                 plan passives, see what each would change, and the best next ones"
            }
            Entry::Skills => {
                "Path of Building's Skills tab for the character you're playing: \
                 add, level and turn off gems, as a plan"
            }
            Entry::PobConfig => {
                "Path of Building's Configuration for the character you're playing: \
                 the enemy's conditions, charges, buffs (kept with the character's build)"
            }
            Entry::Sheet => {
                "Path of Building's stats for the character you're playing, as its sidebar lists them"
            }
            Entry::Trader => "Path of Building's \"Trade for these items\": upgrades for each slot",
            Entry::Craft => {
                "The crafting simulator: the item last opened in it, or one from any base"
            }
            Entry::Settings => "The app's settings",
            Entry::Character => {
                "Your character: what to fix, items, skills, passives, the skill \
                 rotation, and every number behind them"
            }
            Entry::Upgrades => {
                "What to change next: the build optimizer, and the best items on \
                 the trade site for each slot"
            }
        }
    }
}

/// A row of the list, as it is now.
pub struct Row {
    pub entry: Entry,
    /// Its window is open (the row is lit; a click closes it).
    pub open: bool,
    /// It can be opened (the crafting simulator only once an item was
    /// opened in it from a price check).
    pub enabled: bool,
    /// A count shown on it (favourites moved); 0: none.
    pub news: usize,
    /// Its hotkey (`market_hotkey`...), shown on it; empty: none.
    pub keys: String,
    /// What it is doing (or has done) while closed, shown in the hotkey's
    /// place: "working", "ready".
    pub note: Option<&'static str>,
}

/// What the button was used for this frame.
#[derive(Default)]
pub struct ButtonUse {
    pub clicked: bool,
    /// A right click: on the boss timer, a fight not to count.
    pub right_clicked: bool,
    /// A drag began: the app moves the window from here (`win::Grab`).
    pub drag_started: bool,
    /// The button window's pixels per point without the UI scale (the
    /// monitor's), to save where it is dropped in unscaled points.
    pub ppp: f32,
}

/// A floating button (`which`): its own small always-on-top window at
/// `at` (unscaled points). A click opens or closes the list; a drag moves
/// it. `news` is a count shown on it (0: none).
pub fn button(
    ctx: &egui::Context,
    which: &Floating,
    at: (i32, i32),
    lit: bool,
    news: usize,
) -> ButtonUse {
    let tip = if news > 0 { which.tip_news } else { which.tip };
    floating(ctx, which, at, BUTTON_SIZE, tip, |ui, rect, response| {
        paint_button(ui, rect, response, lit);
        // How many favourites moved: a dot with the count.
        if news > 0 {
            let at = pos2(rect.right() - 7.0, rect.top() + 7.0);
            ui.painter()
                .circle_filled(at, 6.5, Color32::from_rgb(196, 64, 48));
            ui.painter().text(
                at,
                egui::Align2::CENTER_CENTER,
                news.min(9).to_string(),
                egui::FontId::proportional(10.0),
                Color32::WHITE,
            );
        }
    })
}

/// A floating button's window, `size` points big, drawn by `paint`.
pub fn floating(
    ctx: &egui::Context,
    which: &Floating,
    at: (i32, i32),
    size: [f32; 2],
    tip: &str,
    paint: impl Fn(&Ui, Rect, &egui::Response),
) -> ButtonUse {
    let zoom = ctx.zoom_factor();
    let builder = egui::ViewportBuilder::default()
        .with_title(which.title)
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        .with_active(false)
        .with_resizable(false)
        .with_inner_size(size)
        // Its place is kept in unscaled points, so the UI scale doesn't
        // move it.
        .with_position([at.0 as f32 / zoom, at.1 as f32 / zoom]);
    let id = egui::ViewportId::from_hash_of(which.id);
    // egui sizes a window from its builder only when that changes: a new
    // UI scale resizes it here.
    let scaled_at = egui::Id::unique((which.id, "zoom"));
    if ctx.data(|d| d.get_temp::<f32>(scaled_at)) != Some(zoom) {
        ctx.send_viewport_cmd_to(id, egui::ViewportCommand::InnerSize(size.into()));
        ctx.data_mut(|d| d.insert_temp(scaled_at, zoom));
    }
    ctx.show_viewport_immediate(id, builder, |ui, _class| {
        let mut used = ButtonUse::default();
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default()
            .frame(egui::Frame::new())
            .show(ui, |ui| {
                let rect = ui.max_rect();
                let response = ui
                    .interact(
                        rect,
                        ui.scope_id().with(which.id),
                        egui::Sense::click_and_drag(),
                    )
                    .on_hover_text(tip);
                paint(ui, rect, &response);
                used.drag_started = response.drag_started();
                used.clicked = response.clicked();
                used.right_clicked = response.secondary_clicked();
            });
        used.ppp = ctx.pixels_per_point() / ctx.zoom_factor();
        used
    })
}

/// The button: the game's own menu button when its art is there, else a
/// gold-edged one with three bars.
pub fn paint_button(ui: &Ui, rect: Rect, response: &egui::Response, lit: bool) {
    let down = response.is_pointer_button_down_on();
    if super::look::paint_menu_button(ui, rect, down, lit || response.hovered()) {
        return;
    }
    let rect = rect.shrink(1.0);
    let fill = if lit || response.hovered() {
        Color32::from_rgb(44, 38, 26)
    } else {
        Color32::from_rgb(22, 22, 27)
    };
    let gold = Color32::from_rgb(120, 96, 50);
    let painter = ui.painter();
    painter.rect(
        rect,
        5.0,
        fill,
        egui::Stroke::new(1.5, gold),
        egui::StrokeKind::Inside,
    );
    let bar_w = rect.width() * 0.5;
    let gap = rect.height() * 0.2;
    for i in -1..=1 {
        let y = rect.center().y + i as f32 * gap;
        let bar = Rect::from_center_size(pos2(rect.center().x, y), vec2(bar_w, 3.0));
        painter.rect_filled(bar, 1.0, PRICE);
    }
}

/// The font the rows' labels are drawn in: the game's small caps when the
/// game's look is on, egui's own font otherwise.
fn row_font(ctx: &egui::Context) -> egui::FontId {
    if super::look::current(ctx).is_some() {
        egui::FontId::new(16.0, super::look::small_caps())
    } else {
        egui::FontId::proportional(14.0)
    }
}

/// A row's picture, and the room between it and the name. Room is kept for
/// it with or without the game's art: the list is measured before it is
/// known whether a picture is there.
const ICON: f32 = 20.0;
const ICON_GAP: f32 = 6.0;

/// The font of the right-hand notes ("open", a hotkey).
fn note_font() -> egui::FontId {
    egui::FontId::proportional(11.0)
}

/// What a row's description says (shown under the rows while it is hovered).
fn row_tip(row: &Row) -> &'static str {
    if row.enabled {
        row.entry.tip()
    } else {
        TIP_DISABLED
    }
}

/// How big the list's contents must be to show every row whole.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Measure {
    /// The rows' width, in points (the window adds its margins).
    width: f32,
    /// The description area's height, in points: the tallest description,
    /// wrapped at `width`, so the area never changes size as the hover
    /// moves (a window that grew and shrank under the mouse would jump).
    tip_height: f32,
}

/// Measures `rows` with the fonts `ctx` has, labels in `font`: the widest
/// label with its note, and the tallest description wrapped to that width.
fn measure(ctx: &egui::Context, rows: &[Row], font: &egui::FontId) -> Measure {
    ctx.fonts_mut(|fonts| {
        let mut width = LIST_MIN_WIDTH;
        for row in rows {
            let label = fonts
                .layout_no_wrap(
                    row.entry.label().to_owned(),
                    font.clone(),
                    Color32::PLACEHOLDER,
                )
                .size()
                .x;
            // The note: "open", the hotkey or the count's badge, whichever
            // is widest, so opening a window never makes its row overflow.
            let open = fonts
                .layout_no_wrap("open".to_owned(), note_font(), Color32::PLACEHOLDER)
                .size()
                .x;
            let keys = fonts
                .layout_no_wrap(row.keys.clone(), note_font(), Color32::PLACEHOLDER)
                .size()
                .x;
            let doing = fonts
                .layout_no_wrap(
                    row.note.unwrap_or_default().to_owned(),
                    note_font(),
                    Color32::PLACEHOLDER,
                )
                .size()
                .x;
            let note = open.max(keys).max(doing).max(BADGE_WIDTH);
            width = width.max(ROW_PAD + ICON + ICON_GAP + label + NOTE_GAP + note + ROW_PAD);
        }
        let width = width.min(LIST_MAX_WIDTH).ceil();
        let wrap = width - 2.0 * ROW_PAD;
        let tip_height = rows
            .iter()
            .map(row_tip)
            .chain([TIP_IDLE])
            .map(|tip| {
                fonts
                    .layout(
                        tip.to_owned(),
                        egui::FontId::proportional(TIP_SIZE),
                        Color32::PLACEHOLDER,
                        wrap,
                    )
                    .size()
                    .y
            })
            .fold(0.0, f32::max);
        Measure {
            width,
            tip_height: (tip_height + 2.0 * TIP_PAD).ceil(),
        }
    })
}

/// The count's badge: a circle of radius 8, its centre 16 in from the edge.
const BADGE_WIDTH: f32 = 14.0;

/// The list's rows: each window's, lit when open, and under them the
/// hovered row's description; returns the one clicked.
///
/// The description is drawn in the list itself rather than as egui's hover
/// tooltip: the list is its own small window, and egui can only draw a
/// tooltip inside that window, so a tooltip wider or taller than the room
/// left in it was cut off at the window's edge (Ches, 2026-12-18). A
/// tooltip window of its own would pop a new native window on each hover,
/// which flickers and can take focus from the game; a fixed area under the
/// rows does neither.
pub fn contents(ui: &mut Ui, rows: &[Row]) -> Option<Entry> {
    let mut picked = None;
    let mut hovered_tip = None;
    let font = row_font(ui.ctx());
    let measure = measure(ui.ctx(), rows, &font);
    for row in rows {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), egui::Sense::click());
        if response.hovered() {
            hovered_tip = Some(row_tip(row));
        }
        let painter = ui.painter();
        if row.enabled && (row.open || response.hovered()) {
            let fill = if response.hovered() {
                Color32::from_rgb(58, 48, 30)
            } else {
                Color32::from_rgb(40, 34, 24)
            };
            painter.rect_filled(rect, 3.0, fill);
        }
        let colour = if !row.enabled {
            MUTED
        } else if row.open {
            Color32::from_rgb(255, 226, 150)
        } else {
            PRICE
        };
        let icon = egui::Rect::from_center_size(
            rect.left_center() + vec2(ROW_PAD + ICON / 2.0, 0.0),
            vec2(ICON, ICON),
        );
        let tint = Color32::from_gray(if row.enabled { 255 } else { 110 });
        let drawn = super::look::paint_piece(ui, row.entry.icon(), "normal", icon, tint);
        let left = ROW_PAD + if drawn { ICON + ICON_GAP } else { 0.0 };
        painter.text(
            rect.left_center() + vec2(left, 0.0),
            egui::Align2::LEFT_CENTER,
            row.entry.label(),
            font.clone(),
            colour,
        );
        if row.open {
            painter.text(
                rect.right_center() - vec2(10.0, 0.0),
                egui::Align2::RIGHT_CENTER,
                "open",
                note_font(),
                MUTED,
            );
        } else if let Some(note) = row.note {
            painter.text(
                rect.right_center() - vec2(10.0, 0.0),
                egui::Align2::RIGHT_CENTER,
                note,
                note_font(),
                PRICE,
            );
        } else if row.news == 0 && !row.keys.is_empty() {
            painter.text(
                rect.right_center() - vec2(10.0, 0.0),
                egui::Align2::RIGHT_CENTER,
                &row.keys,
                note_font(),
                MUTED,
            );
        } else if row.news > 0 {
            let at = rect.right_center() - vec2(16.0, 0.0);
            painter.circle_filled(at, 8.0, Color32::from_rgb(196, 64, 48));
            painter.text(
                at,
                egui::Align2::CENTER_CENTER,
                row.news.min(99).to_string(),
                egui::FontId::proportional(10.0),
                Color32::WHITE,
            );
        }
        // The row as a button, for screen readers and the harness.
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, row.enabled, row.entry.label())
        });
        if row.enabled && response.clicked() {
            picked = Some(row.entry);
        }
    }
    // The description area: a line, then the hovered row's description
    // wrapped to the list's width (a label, so screen readers and the
    // harness's `expect_text` read it).
    let (area, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), measure.tip_height),
        egui::Sense::hover(),
    );
    ui.painter().hline(
        area.x_range().shrink(4.0),
        area.top() + 1.0,
        egui::Stroke::new(1.0, Color32::from_rgb(70, 58, 36)),
    );
    let text = area.shrink2(vec2(ROW_PAD, TIP_PAD));
    let (tip, colour) = match hovered_tip {
        Some(tip) => (tip, Color32::from_rgb(200, 190, 170)),
        None => (TIP_IDLE, MUTED),
    };
    ui.scope_builder(egui::UiBuilder::new().max_rect(text), |ui| {
        ui.add(
            egui::Label::new(egui::RichText::new(tip).size(TIP_SIZE).color(colour))
                .wrap()
                .selectable(false),
        );
    });
    picked
}

/// The list, in its own always-on-top window just below the button at
/// `at` (unscaled points); returns the row clicked.
pub fn list(ctx: &egui::Context, at: (i32, i32), rows: &[Row]) -> Option<Entry> {
    let zoom = ctx.zoom_factor();
    let size = list_size(rows.len(), measure(ctx, rows, &row_font(ctx)));
    let builder = egui::ViewportBuilder::default()
        .with_title(LIST_TITLE)
        .with_decorations(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_active(false)
        .with_resizable(false)
        .with_inner_size(size)
        .with_position([
            at.0 as f32 / zoom,
            at.1 as f32 / zoom + BUTTON_SIZE[1] + 2.0,
        ]);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of(LIST_TITLE),
        builder,
        |ui, _class| {
            let frame = egui::Frame::new()
                .fill(Color32::from_rgb(18, 18, 22))
                .stroke(egui::Stroke::new(1.0, Color32::from_rgb(120, 96, 50)))
                .inner_margin(LIST_MARGIN);
            egui::CentralPanel::default()
                .frame(frame)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    contents(ui, rows)
                })
                .inner
        },
    )
}

/// The list's window size for `rows` rows measured as `m`, in points: the
/// rows and the description area, the frame's margins and its 1-point
/// border on each side.
fn list_size(rows: usize, m: Measure) -> [f32; 2] {
    let edge = 2.0 * LIST_MARGIN + 2.0;
    [
        m.width + edge,
        rows as f32 * ROW_HEIGHT + m.tip_height + edge,
    ]
}

/// Whether a press at `cursor` (screen pixels) is outside every one of
/// `rects` (left, top, width, height in screen pixels): such a press closes
/// the list.
pub fn outside(cursor: (i32, i32), rects: &[(i32, i32, i32, i32)]) -> bool {
    !rects
        .iter()
        .any(|&(x, y, w, h)| cursor.0 >= x && cursor.0 < x + w && cursor.1 >= y && cursor.1 < y + h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_window_and_tab_has_a_picture_in_the_list() {
        let tabs = Entry::TABBED.iter().flat_map(|(_, tabs)| tabs.iter());
        for entry in Entry::ROWS.iter().chain(tabs) {
            assert!(crate::ui_art::piece(entry.icon()).is_some(), "{entry:?}");
        }
    }

    #[test]
    fn a_press_outside_the_button_and_the_list_closes_it() {
        let button = (100, 100, 46, 34);
        let list = (100, 136, 210, 160);
        assert!(!outside((120, 110), &[button, list]), "on the button");
        assert!(!outside((300, 200), &[button, list]), "on the list");
        assert!(outside((99, 110), &[button, list]), "just left of it");
        assert!(outside((146, 110), &[button, list]), "just right of it");
        assert!(outside((500, 500), &[button, list]));
        assert!(outside((5, 5), &[]), "nothing found: anywhere is outside");
    }

    /// Folding windows into tabs loses none: each screen with a hotkey is a
    /// row of its own or a tab of one, never both (the character's sheet is
    /// beside the tabs).
    #[test]
    fn every_screen_is_a_row_or_a_tab_of_one() {
        for entry in Entry::ALL {
            let windows = Entry::TABBED
                .iter()
                .filter(|(window, tabs)| Entry::ROWS.contains(window) && tabs.contains(&entry))
                .count();
            let rows = Entry::ROWS.iter().filter(|e| **e == entry).count();
            // Beside My character's tabs, whichever is shown.
            let sheet = usize::from(entry == Entry::Sheet);
            assert_eq!(windows + rows + sheet, 1, "{entry:?}");
        }
    }

    /// Every row, as the list shows them, with a hotkey on each.
    fn every_row() -> Vec<Row> {
        Entry::ROWS
            .iter()
            .map(|&entry| Row {
                entry,
                open: false,
                enabled: true,
                news: 0,
                keys: "Ctrl+Shift+F12".to_owned(),
                note: Some("working"),
            })
            .collect()
    }

    #[test]
    fn the_list_fits_its_rows() {
        let ctx = egui::Context::default();
        let rows = every_row();
        let m = measure(&ctx, &rows, &egui::FontId::proportional(14.0));
        let [w, h] = list_size(rows.len(), m);
        assert!(w >= LIST_MIN_WIDTH, "{w}");
        assert!(h >= rows.len() as f32 * ROW_HEIGHT + m.tip_height, "{h}");
    }

    /// The labels in a font as wide as the game's small caps (16 points):
    /// each, with its hotkey beside it, fits the list. The old fixed
    /// 260-point list failed this (Ches's picture, 2026-12-18: the longest
    /// labels cut off).
    #[test]
    fn every_label_fits_in_a_wide_font() {
        let ctx = egui::Context::default();
        let rows = every_row();
        let font = egui::FontId::proportional(16.0);
        let m = measure(&ctx, &rows, &font);
        ctx.fonts_mut(|fonts| {
            for row in &rows {
                let label = fonts
                    .layout_no_wrap(row.entry.label().to_owned(), font.clone(), Color32::WHITE)
                    .size()
                    .x;
                let keys = fonts
                    .layout_no_wrap(row.keys.clone(), note_font(), Color32::WHITE)
                    .size()
                    .x;
                assert!(
                    ROW_PAD + ICON + ICON_GAP + label + NOTE_GAP + keys + ROW_PAD <= m.width,
                    "{} ({label} + {keys}) is cut off at {}",
                    row.entry.label(),
                    m.width
                );
            }
        });
    }

    /// Every description fits the area under the rows, wrapped at its
    /// width: none is cut off at the window's edge, as egui's tooltips were.
    #[test]
    fn every_description_fits_under_the_rows() {
        let ctx = egui::Context::default();
        let mut rows = every_row();
        rows[3].enabled = false;
        let m = measure(&ctx, &rows, &egui::FontId::proportional(16.0));
        ctx.fonts_mut(|fonts| {
            for tip in Entry::ROWS
                .iter()
                .map(|e| e.tip())
                .chain([TIP_DISABLED, TIP_IDLE])
            {
                let height = fonts
                    .layout(
                        tip.to_owned(),
                        egui::FontId::proportional(TIP_SIZE),
                        Color32::WHITE,
                        m.width - 2.0 * ROW_PAD,
                    )
                    .size()
                    .y;
                assert!(height + 2.0 * TIP_PAD <= m.tip_height, "{tip}");
            }
        });
    }
}
