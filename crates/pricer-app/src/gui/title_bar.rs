//! Our own title bar for the app's windows (Settings, Market at a glance,
//! the crafting simulator): Windows' frame is turned off
//! (`with_decorations(false)`), and each window draws its name in a dark
//! bar that moves it when dragged, with the game's round close button at
//! the right (a plain x without the game's art). Its edges and corners
//! resize it ([`resize_edges`]).

use eframe::egui::{self, Color32, CursorIcon, Rect, ResizeDirection, Sense, Ui, vec2};

/// How tall the bar is, in points.
pub const HEIGHT: f32 = 32.0;
/// How wide the game's close button is drawn in it.
const CLOSE_SIDE: f32 = 24.0;
/// How far in from each edge a drag resizes the window.
const GRIP: f32 = 5.0;
/// The bar, a little darker than the window.
const FILL: Color32 = Color32::from_rgb(16, 16, 20);
/// Its name, and the line under it and round the window: the game's gold.
const TEXT: Color32 = Color32::from_rgb(200, 180, 130);
const LINE: Color32 = Color32::from_rgb(120, 96, 50);

/// Set (for the frame being drawn) on a window the app moves and resizes
/// itself ([`app_moved`]): one that never takes the keyboard, which
/// Windows' own move and resize never start for.
const APP_MOVES: &str = "title bar: the app moves it";
/// The drag the bar or an edge began, for the app to follow ([`app_moved`]).
const HELD: &str = "title bar: held";

/// What the bar or an edge was grabbed for, in a window the app moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Move,
    Resize(crate::screen::Edges),
}

/// Draws a window (`draw`) as one the app moves and resizes itself: a
/// drag on its bar or an edge is handed back instead of to Windows.
pub fn app_moved<R>(ctx: &egui::Context, draw: impl FnOnce() -> R) -> (R, Option<Hold>) {
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::unique(APP_MOVES), true);
        d.remove_temp::<Option<Hold>>(egui::Id::unique(HELD));
    });
    let drawn = draw();
    let hold = ctx.data_mut(|d| {
        d.remove_temp::<bool>(egui::Id::unique(APP_MOVES));
        d.remove_temp::<Option<Hold>>(egui::Id::unique(HELD))
            .flatten()
    });
    (drawn, hold)
}

/// Starts a move or resize: the app's own for a window marked with
/// [`app_moved`], else Windows'.
fn begin(ctx: &egui::Context, hold: Hold) {
    if ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::unique(APP_MOVES))
            .unwrap_or(false)
    }) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(HELD), Some(hold)));
        return;
    }
    ctx.send_viewport_cmd(match hold {
        Hold::Move => egui::ViewportCommand::StartDrag,
        Hold::Resize(edges) => egui::ViewportCommand::BeginResize(direction(edges)),
    });
}

/// The resize direction of `edges`.
fn direction(e: crate::screen::Edges) -> ResizeDirection {
    match (e.left, e.right, e.top, e.bottom) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (_, true, true, _) => ResizeDirection::NorthEast,
        (true, _, _, true) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        (true, ..) => ResizeDirection::West,
        (_, true, ..) => ResizeDirection::East,
        (_, _, true, _) => ResizeDirection::North,
        _ => ResizeDirection::South,
    }
}

/// The edges a resize direction drags.
fn edges(d: ResizeDirection) -> crate::screen::Edges {
    use ResizeDirection as R;
    crate::screen::Edges {
        left: matches!(d, R::West | R::NorthWest | R::SouthWest),
        right: matches!(d, R::East | R::NorthEast | R::SouthEast),
        top: matches!(d, R::North | R::NorthWest | R::NorthEast),
        bottom: matches!(d, R::South | R::SouthWest | R::SouthEast),
    }
}

/// The window's builder without Windows' frame (our bar replaces it).
pub fn undecorated(builder: egui::ViewportBuilder) -> egui::ViewportBuilder {
    builder.with_decorations(false)
}

/// Draws the bar at the top of the window being drawn: `title`, a drag
/// handle that moves the window, and the close button. True when the close
/// button was clicked (the window closes itself, as on Windows' own x).
pub fn show(ui: &mut Ui, title: &str) -> bool {
    show_with(ui, title, false).closed
}

/// What was clicked in a bar drawn by [`show_with`].
#[derive(Default)]
pub struct BarUse {
    pub closed: bool,
    pub settings: bool,
    /// Fold the window up to its bar, or open it out again.
    pub fold: bool,
}

/// [`show`], with the game's options gear left of the close button when
/// `settings` (it opens the app's Settings).
pub fn show_with(ui: &mut Ui, title: &str, settings: bool) -> BarUse {
    bar(ui, title, settings, None)
}

/// [`show`], for a window that folds up to its bar (`folded`: it is now),
/// with a button for it left of the close button.
pub fn show_folding(ui: &mut Ui, title: &str, folded: bool) -> BarUse {
    bar(ui, title, false, Some(folded))
}

fn bar(ui: &mut Ui, title: &str, settings: bool, folded: Option<bool>) -> BarUse {
    let mut used = BarUse::default();
    egui::Panel::top("title bar")
        .exact_size(HEIGHT)
        .resizable(false)
        .frame(egui::Frame::new().fill(FILL).inner_margin(egui::Margin {
            left: 10,
            right: 6,
            top: 0,
            bottom: 0,
        }))
        .show(ui, |ui| {
            let full = ui.max_rect();
            ui.painter().hline(
                full.x_range().expand(10.0),
                full.bottom(),
                egui::Stroke::new(1.0, LINE),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let close = super::look::close_button(ui, CLOSE_SIDE)
                    .unwrap_or_else(|| ui.small_button("x"))
                    .on_hover_text("Close")
                    .on_hover_cursor(CursorIcon::PointingHand);
                used.closed = close.clicked();
                if settings {
                    used.settings = settings_gear(ui).clicked();
                }
                let maximized = ui.ctx().input(|i| i.viewport().maximized).unwrap_or(false);
                // Not while it fills the screen: Windows keeps a maximized
                // window's size its own.
                if let Some(folded) = folded.filter(|_| !maximized) {
                    used.fold = fold_button(ui, folded).clicked();
                }
                // The rest of the bar: the name, and a handle that moves it.
                let room = ui.available_rect_before_wrap();
                let handle = ui.allocate_rect(room, Sense::click_and_drag());
                handle.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, title));
                let font = egui::FontId::new(16.0, super::look::small_caps());
                ui.painter_at(room).text(
                    egui::pos2(room.left(), room.center().y),
                    egui::Align2::LEFT_CENTER,
                    title,
                    font,
                    TEXT,
                );
                if handle.drag_started() {
                    begin(ui.ctx(), Hold::Move);
                }
                if handle.double_clicked() && folded == Some(true) {
                    // Folded, it opens out: there is nothing to maximize.
                    used.fold = true;
                } else if handle.double_clicked() {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                }
            });
        });
    used
}

/// The button that folds a window up to its bar: an arrow pointing the way
/// it will go (painted: the game's fonts have none), the close button's
/// size.
fn fold_button(ui: &mut Ui, folded: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(CLOSE_SIDE, CLOSE_SIDE), Sense::click());
    let (name, tip) = if folded {
        ("Unfold", "Open the window out again")
    } else {
        (
            "Fold",
            "Fold the window up to this bar (what it is working out goes on)",
        )
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let colour = if response.hovered() {
        Color32::WHITE
    } else {
        TEXT
    };
    // The tip's height against the ends': up to fold, down to open out.
    let (c, rise) = (rect.center(), if folded { 3.0 } else { -3.0 });
    let tip_at = c + vec2(0.0, rise);
    for side in [-6.0, 6.0] {
        ui.painter().line_segment(
            [c + vec2(side, -rise), tip_at],
            egui::Stroke::new(2.0, colour),
        );
    }
    response
        .on_hover_text(tip)
        .on_hover_cursor(CursorIcon::PointingHand)
}

/// The game's options gear, as wide as the close button (a plain one
/// without its art): read as a button named "\u{2699}".
pub fn settings_gear(ui: &mut Ui) -> egui::Response {
    super::look::options_button(ui, CLOSE_SIDE)
        .unwrap_or_else(|| ui.small_button("\u{2699}"))
        .on_hover_text("Settings")
        .on_hover_cursor(CursorIcon::PointingHand)
}

/// The window's thin gold outline, and its edges and corners as handles
/// that resize it. Called last, so the handles sit over what is drawn
/// near the edges.
pub fn resize_edges(ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let window = ctx.content_rect();
    outline(&ctx);
    if ctx.input(|i| i.viewport().maximized).unwrap_or(false) {
        return;
    }
    for (direction, rect, cursor) in handles(window) {
        let id = egui::Id::unique("resize").with(format!("{direction:?}"));
        let response = ui.interact(rect, id, Sense::drag()).on_hover_cursor(cursor);
        if response.drag_started() {
            begin(&ctx, Hold::Resize(edges(direction)));
        }
    }
}

/// The window's thin gold outline alone: a folded window's, which has no
/// edges to drag.
pub fn outline(ctx: &egui::Context) {
    ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("window outline"),
    ))
    .rect_stroke(
        ctx.content_rect(),
        0.0,
        egui::Stroke::new(1.0, LINE),
        egui::StrokeKind::Inside,
    );
}

/// Each edge and corner of `window`, `GRIP` deep, the way it resizes and
/// the cursor over it. Corners last: the last handle wins where they overlap.
fn handles(window: Rect) -> [(ResizeDirection, Rect, CursorIcon); 8] {
    let (l, r, t, b) = (window.left(), window.right(), window.top(), window.bottom());
    let corner =
        |x: f32, y: f32| Rect::from_center_size(egui::pos2(x, y), vec2(GRIP * 2.0, GRIP * 2.0));
    [
        (
            ResizeDirection::North,
            Rect::from_x_y_ranges(l..=r, t..=t + GRIP),
            CursorIcon::ResizeVertical,
        ),
        (
            ResizeDirection::South,
            Rect::from_x_y_ranges(l..=r, b - GRIP..=b),
            CursorIcon::ResizeVertical,
        ),
        (
            ResizeDirection::West,
            Rect::from_x_y_ranges(l..=l + GRIP, t..=b),
            CursorIcon::ResizeHorizontal,
        ),
        (
            ResizeDirection::East,
            Rect::from_x_y_ranges(r - GRIP..=r, t..=b),
            CursorIcon::ResizeHorizontal,
        ),
        (
            ResizeDirection::NorthWest,
            corner(l, t),
            CursorIcon::ResizeNwSe,
        ),
        (
            ResizeDirection::NorthEast,
            corner(r, t),
            CursorIcon::ResizeNeSw,
        ),
        (
            ResizeDirection::SouthWest,
            corner(l, b),
            CursorIcon::ResizeNeSw,
        ),
        (
            ResizeDirection::SouthEast,
            corner(r, b),
            CursorIcon::ResizeNwSe,
        ),
    ]
}
