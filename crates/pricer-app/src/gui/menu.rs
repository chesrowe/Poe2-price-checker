//! The floating menu button over the game (drag it anywhere), and the list
//! it opens: one row for each of the app's windows (Market at a glance, the
//! campaign tracker, the Path of Building windows, the Trader, the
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
/// The list's width, and each row's height, in points.
const LIST_WIDTH: f32 = 260.0;
const ROW_HEIGHT: f32 = 28.0;
const LIST_MARGIN: f32 = 6.0;

/// A window the menu opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Market,
    Campaign,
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
    Settings,
}

impl Entry {
    /// Every entry, in the list's order.
    pub const ALL: [Entry; 14] = [
        Entry::Market,
        Entry::Campaign,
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
        Entry::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Entry::Market => "Market at a glance",
            Entry::Campaign => "Campaign tracker",
            Entry::Sheet => "Character (PoB)",
            Entry::Calcs => "Calcs (PoB)",
            Entry::Rotation => "Skill rotation (PoB)",
            Entry::PobConfig => "Configuration (PoB)",
            Entry::Skills => "Skills (PoB)",
            Entry::Items => "Items (PoB)",
            Entry::Tree => "Passive tree and next passives (PoB)",
            Entry::Build => "Build (PoB)",
            Entry::Optimizer => "Build optimizer and support gems (PoB)",
            Entry::Trader => "Trade for items (PoB)",
            Entry::Craft => "Crafting simulator",
            Entry::Settings => "Settings",
        }
    }

    fn tip(self) -> &'static str {
        match self {
            Entry::Market => "poe.ninja's prices by category, your favourites and recent checks",
            Entry::Campaign => "The campaign's rewards you can miss, and its quest items",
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
                 most damage, defence or any of its stats (it runs in the background), or \
                 rank every support gem for one skill in its Support gems tab"
            }
            Entry::Build => {
                "The build's notes, Path of Building's build code, and a pobb.in or \
                 poe.ninja link to share it"
            }
            Entry::Tree => {
                "Path of Building's passive tree for the character you're playing: \
                 plan passives, see what each would change, and the best next ones \
                 (it also opens with the game's passive tree)"
            }
            Entry::Skills => {
                "Path of Building's Skills tab for the character you're playing: \
                 add, level and turn off gems, as a plan (Compare supports ranks a \
                 group's support gems in the build optimizer)"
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
}

/// What the button was used for this frame.
#[derive(Default)]
pub struct ButtonUse {
    pub clicked: bool,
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
    let zoom = ctx.zoom_factor();
    let builder = egui::ViewportBuilder::default()
        .with_title(which.title)
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        .with_active(false)
        .with_resizable(false)
        .with_inner_size(BUTTON_SIZE)
        // Its place is kept in unscaled points, so the UI scale doesn't
        // move it.
        .with_position([at.0 as f32 / zoom, at.1 as f32 / zoom]);
    let id = egui::ViewportId::from_hash_of(which.id);
    // egui sizes a window from its builder only when that changes: a new
    // UI scale resizes it here.
    let scaled_at = egui::Id::unique((which.id, "zoom"));
    if ctx.data(|d| d.get_temp::<f32>(scaled_at)) != Some(zoom) {
        ctx.send_viewport_cmd_to(id, egui::ViewportCommand::InnerSize(BUTTON_SIZE.into()));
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
                    .on_hover_text(if news > 0 { which.tip_news } else { which.tip });
                paint_button(ui, rect, &response, lit);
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
                used.drag_started = response.drag_started();
                used.clicked = response.clicked();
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

/// The list's rows: each window's, lit when open; returns the one clicked.
pub fn contents(ui: &mut Ui, rows: &[Row]) -> Option<Entry> {
    let mut picked = None;
    let font = if super::look::current(ui.ctx()).is_some() {
        egui::FontId::new(16.0, super::look::small_caps())
    } else {
        egui::FontId::proportional(14.0)
    };
    for row in rows {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), egui::Sense::click());
        let response = if row.enabled {
            response.on_hover_text(row.entry.tip())
        } else {
            response.on_hover_text("Open an item in it from a price check's Craft button")
        };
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
        painter.text(
            rect.left_center() + vec2(10.0, 0.0),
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
                egui::FontId::proportional(11.0),
                MUTED,
            );
        } else if row.news == 0 && !row.keys.is_empty() {
            painter.text(
                rect.right_center() - vec2(10.0, 0.0),
                egui::Align2::RIGHT_CENTER,
                &row.keys,
                egui::FontId::proportional(11.0),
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
    picked
}

/// The list, in its own always-on-top window just below the button at
/// `at` (unscaled points); returns the row clicked.
pub fn list(ctx: &egui::Context, at: (i32, i32), rows: &[Row]) -> Option<Entry> {
    let zoom = ctx.zoom_factor();
    let size = list_size(rows.len());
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

/// The list's window size for `rows` rows, in points.
fn list_size(rows: usize) -> [f32; 2] {
    [
        LIST_WIDTH,
        rows as f32 * ROW_HEIGHT + 2.0 * LIST_MARGIN + 2.0,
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

    #[test]
    fn the_list_fits_its_rows() {
        let [w, h] = list_size(Entry::ALL.len());
        assert_eq!(w, LIST_WIDTH);
        assert!(h >= Entry::ALL.len() as f32 * ROW_HEIGHT, "{h}");
    }
}
