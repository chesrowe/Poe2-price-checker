//! Our own title bar for the app's windows (Settings, Market at a glance,
//! the crafting simulator): Windows' frame is turned off
//! (`with_decorations(false)`), and each window draws its name in a dark
//! bar that moves it when dragged, with the game's round close button at
//! the right (a plain x without the game's art). Its edges and corners
//! resize it ([`resize_edges`]). An arrow left of the close button folds
//! the window up to the bar, and opens it out again ([`Fold`]): first the
//! passive tree's alone, then every window's (Ches, 2026-12-23).

use eframe::egui::{self, Color32, CursorIcon, Rect, ResizeDirection, Sense, Ui, vec2};

/// How tall the bar is, in points.
/// (The game's own bar is 43 at the size its art is drawn: a little less
/// here, as these windows cover the game.)
pub const HEIGHT: f32 = 36.0;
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

/// A folded window's size, in points: its bar, wide enough for the longest
/// title with what it's working out ("Passive tree: working, 2 min 5 s").
const FOLDED_SIZE: [f32; 2] = [340.0, HEIGHT];

/// Whether a window is folded up to its bar. Kept by the app with where
/// the window is (`Placed`), not by each window: all of them fold alike,
/// and closing one, whichever way, starts it afresh in one place.
#[derive(Debug, Default)]
pub struct Fold {
    folded: bool,
    /// How the window was last drawn. A press of the arrow counts from the
    /// next frame, once Windows has the window's new least size.
    drawn: bool,
    /// Pixels a point on the monitor the window is on (0: not drawn yet).
    /// The main window's says nothing of it: on Ches's PC the monitors are
    /// at 150% and 125%, and a bar folded by the wrong one's scale had a
    /// black strip under it.
    ppp: f32,
}

impl Fold {
    pub fn folded(&self) -> bool {
        self.folded
    }

    /// The least size to build the window with: `min`, or its bar while
    /// folded, since Windows holds a window to its least size.
    pub fn least(&mut self, min: [f32; 2]) -> [f32; 2] {
        self.drawn = self.folded;
        self.size().unwrap_or(min)
    }

    /// The size the window drawn is to have, in points (none: its own).
    pub fn size(&self) -> Option<[f32; 2]> {
        self.drawn.then_some(FOLDED_SIZE)
    }

    pub fn ppp(&self) -> f32 {
        self.ppp
    }

    /// Opens the window out: something is to be shown in it.
    pub fn open_out(&mut self) {
        self.folded = false;
    }
}

/// What was done with a bar.
#[derive(Default)]
pub struct BarUse {
    /// The close button, or Windows' own ways to close a window.
    pub closed: bool,
    pub settings: bool,
    /// The window is only its bar: nothing more is to be drawn in it.
    pub folded: bool,
}

/// Draws the bar at the top of the window being drawn: `title`, a drag
/// handle that moves the window, the arrow that folds it (`fold`), and the
/// close button.
pub fn show(ui: &mut Ui, title: &str, fold: &mut Fold) -> BarUse {
    show_with(ui, title, false, fold)
}

/// [`show`], with the game's options gear by the close button when
/// `settings` (it opens the app's Settings).
pub fn show_with(ui: &mut Ui, title: &str, settings: bool, fold: &mut Fold) -> BarUse {
    fold.ppp = ui.ctx().pixels_per_point();
    // As it is drawn now: a press below counts from the next frame.
    let folded = fold.folded;
    let mut pressed = false;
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
            // The game's own title bar over the whole width, margins and all.
            let whole = Rect::from_min_max(full.min - vec2(10.0, 0.0), full.max + vec2(6.0, 0.0));
            let art = super::look::paint_piece(ui, "title", "normal", whole, Color32::WHITE);
            if !art {
                ui.painter()
                    .hline(whole.x_range(), full.bottom(), egui::Stroke::new(1.0, LINE));
            }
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
                if !maximized {
                    pressed |= fold_button(ui, folded).clicked();
                }
                // The rest of the bar: the name, and a handle that moves it.
                let room = ui.available_rect_before_wrap();
                let handle = ui.allocate_rect(room, Sense::click_and_drag());
                handle.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, title));
                let font = egui::FontId::new(16.0, super::look::small_caps());
                let colour = if art { super::look::TITLE } else { TEXT };
                let name = ui.painter().layout_no_wrap(title.to_owned(), font, colour);
                // In the game's bar the name is in the window's middle, as
                // the game writes it, unless that is under the buttons;
                // never left of the bar's own start.
                let left = if art {
                    (whole.center().x - name.size().x / 2.0)
                        .min(room.right() - name.size().x - 4.0)
                        .max(room.left())
                } else {
                    room.left()
                };
                let at = egui::pos2(left, room.center().y - name.size().y / 2.0);
                ui.painter_at(room).galley(at, name, colour);
                if handle.drag_started() {
                    begin(ui.ctx(), Hold::Move);
                }
                if handle.double_clicked() && folded {
                    // Folded, it opens out: there is nothing to maximize.
                    pressed = true;
                } else if handle.double_clicked() {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                }
            });
        });
    if pressed {
        fold.folded = !folded;
        ui.ctx().request_repaint();
    }
    used.closed |= ui.ctx().input(|i| i.viewport().close_requested());
    used.folded = folded;
    if folded {
        // Its outline alone: a bar has no edges to drag.
        outline(ui.ctx());
    }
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
fn outline(ctx: &egui::Context) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fold_counts_once_the_window_is_drawn_with_it() {
        let mut fold = Fold::default();
        assert_eq!(fold.least([420.0, 300.0]), [420.0, 300.0]);
        assert_eq!(fold.size(), None);
        // The arrow is pressed while that frame is drawn: the window keeps
        // its size until Windows has the bar's as its least.
        fold.folded = true;
        assert_eq!(fold.size(), None);
        assert_eq!(fold.least([420.0, 300.0]), FOLDED_SIZE);
        assert_eq!(fold.size(), Some(FOLDED_SIZE));
        fold.open_out();
        assert_eq!(fold.least([420.0, 300.0]), [420.0, 300.0]);
        assert_eq!(fold.size(), None);
    }

    /// The bar drawn as in a window of its own, the mouse at `at`.
    fn frame(ctx: &egui::Context, fold: &mut Fold, at: egui::Pos2, down: Option<bool>) -> BarUse {
        let mut events = vec![egui::Event::PointerMoved(at)];
        events.extend(down.map(|pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        }));
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(340.0, 300.0))),
            events,
            ..Default::default()
        };
        let mut used = BarUse::default();
        let mut output = ctx.run_ui(input, |ui| used = show(ui, "Skills", fold));
        // Nothing is painted here, and egui panics (in a debug build) when
        // pictures it was given to upload are dropped unseen.
        output.textures_delta.clear();
        used
    }

    #[test]
    fn the_arrow_folds_the_window_and_opens_it_out() {
        let ctx = egui::Context::default();
        let mut fold = Fold::default();
        // Left of the close button, wherever that ends: found by trying.
        let click = |fold: &mut Fold, x: f32| {
            let at = egui::pos2(x, HEIGHT / 2.0);
            frame(&ctx, fold, at, None);
            frame(&ctx, fold, at, Some(true));
            frame(&ctx, fold, at, Some(false))
        };
        let arrow = (0..34)
            .map(|i| 335.0 - 3.0 * i as f32)
            .find(|x| {
                click(&mut fold, *x);
                fold.folded()
            })
            .expect("an arrow in the bar");
        assert!(frame(&ctx, &mut fold, egui::Pos2::ZERO, None).folded);
        click(&mut fold, arrow);
        assert!(!fold.folded());
        assert!(!frame(&ctx, &mut fold, egui::Pos2::ZERO, None).folded);
    }
}
