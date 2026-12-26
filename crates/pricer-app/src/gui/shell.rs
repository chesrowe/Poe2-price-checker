//! A window of the app's own around one of its screens: its title bar, the
//! row of tabs where it holds several (`menu::Entry::TABBED`), where it was
//! left, its folding, and when it takes the keyboard.
//!
//! Every screen used to have a window of its own and its own copy of all
//! this. Ches (2026-12-26) asked for as few windows as possible, so related
//! screens are tabs of one ([`crate::window_tabs`] has the rules), moved
//! here a window at a time.
//!
//! **Presses wait for the next frame.** A press (a tab, a menu row, a
//! hotkey) is only noted ([`Act`]) and done before the next frame's windows
//! are drawn. The screens are drawn one after another, so a press done at
//! once could have two of them drawn in the same window in one frame, or
//! none, and a window not drawn for one frame is closed and made again by
//! egui: a flicker, and its place lost.

use super::*;

/// What is asked of a screen or a window with tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Act {
    /// Its menu row or hotkey: opens it, or closes it when open.
    Press,
    /// Shown, whether it was or not.
    Show,
    /// A tab lifted out into a window of its own.
    Lift,
    /// ... and back into the window's tabs.
    PutBack,
    /// The close button of the window it is in.
    Close,
}

/// A tab in the row.
pub(super) struct Tab {
    pub entry: menu::Entry,
    /// It is what the window shows.
    pub current: bool,
    /// It is in a window of its own.
    pub out: bool,
    pub news: usize,
    pub note: Option<&'static str>,
    pub keys: String,
}

/// An open window, from one frame to the next.
#[derive(Default)]
pub(super) struct Kept {
    placed: Placed,
    /// It has the exe's icon.
    iconed: bool,
    /// It has the keyboard, for a box typed in.
    keyboard: bool,
    /// Drawn this frame; one that isn't was closed.
    drawn: bool,
}

/// How a window looks and where it is kept.
struct Frame {
    title: &'static str,
    /// In points: its size when it has never been given one, and its least.
    size: [f32; 2],
    min: [f32; 2],
    place: fn(&mut Config) -> [&mut i32; 4],
}

/// The window `entry` is drawn in when it is its own (a window with tabs,
/// or a tab lifted out).
fn frame(entry: menu::Entry) -> Frame {
    match entry {
        menu::Entry::Upgrades => Frame {
            title: "Upgrades",
            // Wide enough for the Trader's rows, tall enough for the
            // optimizer's set-up (720 and 820 in windows of their own).
            size: [740.0, 840.0],
            min: [480.0, 380.0],
            place: |c| {
                [
                    &mut c.upgrades_window_x,
                    &mut c.upgrades_window_y,
                    &mut c.upgrades_window_width,
                    &mut c.upgrades_window_height,
                ]
            },
        },
        menu::Entry::Trader => Frame {
            title: trader::WINDOW_TITLE,
            size: [720.0, 760.0],
            min: [480.0, 320.0],
            place: |c| {
                [
                    &mut c.trader_window_x,
                    &mut c.trader_window_y,
                    &mut c.trader_window_width,
                    &mut c.trader_window_height,
                ]
            },
        },
        menu::Entry::Optimizer => Frame {
            title: optimizer::WINDOW_TITLE,
            // Wide enough for two change toggles side by side and the
            // results' columns (the mockup Ches approved is 600 wide).
            size: [600.0, 820.0],
            min: optimizer::MIN_SIZE,
            place: |c| {
                [
                    &mut c.optimizer_window_x,
                    &mut c.optimizer_window_y,
                    &mut c.optimizer_window_width,
                    &mut c.optimizer_window_height,
                ]
            },
        },
        // The others have their own code in `app_windows.rs` still.
        other => unreachable!("{} isn't drawn here", other.label()),
    }
}

/// The window with tabs that `entry` is one of.
pub(super) fn group_of(entry: menu::Entry) -> Option<menu::Entry> {
    menu::Entry::TABBED
        .iter()
        .find_map(|(window, tabs)| tabs.contains(&entry).then_some(*window))
}

impl App {
    /// Whether `entry`, one of the screens drawn here, is on screen.
    fn open_flag(&mut self, entry: menu::Entry) -> Option<&mut bool> {
        match entry {
            menu::Entry::Optimizer => Some(&mut self.optimizer.open),
            menu::Entry::Trader => Some(&mut self.trader.open),
            _ => None,
        }
    }

    /// Shows a screen, opening its window if needed; never closes it.
    pub(super) fn show_entry(&mut self, entry: menu::Entry) {
        if self.harness.is_some() {
            // In the panel, where a pick always opens.
            self.menu_pick(entry);
        } else {
            self.window_asks.push((entry, Act::Show));
        }
    }

    /// The tab the window `window` shows, or would open on.
    pub(super) fn last_tab(&self, window: menu::Entry) -> menu::Entry {
        self.tabbed
            .iter()
            .find(|(w, _)| *w == window)
            .map_or(window, |(_, tabs)| tabs.last())
    }

    /// Does what was pressed since the last frame, and tells each screen
    /// whether it is on screen for this one. A preview or harness run has
    /// its screens in the panel, opened there.
    pub(super) fn do_window_asks(&mut self) {
        if self.preview.is_some() || self.harness.is_some() {
            return;
        }
        for (entry, act) in std::mem::take(&mut self.window_asks) {
            let Some((window, tabs)) = self
                .tabbed
                .iter_mut()
                .find(|(w, tabs)| *w == entry || tabs.has(entry))
            else {
                continue;
            };
            match act {
                Act::Press if *window == entry => tabs.press_window(),
                Act::Press => tabs.press(entry),
                Act::Show => tabs.show(entry),
                Act::Lift => tabs.lift(entry),
                Act::PutBack => tabs.put_back(entry),
                Act::Close => tabs.close(entry),
            }
            // Something is to be seen in it: a folded window opens out. (A
            // lifted tab leaves its window folded or not, as it was.)
            if matches!(act, Act::Press | Act::Show | Act::PutBack) {
                let at = if tabs.is_out(entry) { entry } else { *window };
                if let Some(kept) = self.kept_windows.get_mut(&at) {
                    kept.placed.fold.open_out();
                }
            }
        }
        let shown: Vec<(menu::Entry, bool)> = menu::Entry::TABBED
            .iter()
            .zip(&self.tabbed)
            .flat_map(|((_, all), (_, tabs))| all.iter().map(|e| (*e, tabs.on_screen(*e))))
            .collect();
        for (entry, on) in shown {
            if let Some(open) = self.open_flag(entry) {
                *open = on;
            }
        }
    }

    /// The row of tabs of the window `entry` is in, `entry` its current one.
    pub(super) fn tabs_of(&self, entry: menu::Entry) -> Vec<Tab> {
        let config = self.config();
        let window = group_of(entry);
        self.tabbed
            .iter()
            .zip(menu::Entry::TABBED)
            .filter(|((w, _), _)| Some(*w) == window)
            .flat_map(|((_, tabs), (_, all))| all.iter().map(move |e| (*e, tabs.is_out(*e))))
            .map(|(tab, out)| {
                let row = self.menu_row(tab, &config);
                Tab {
                    entry: tab,
                    current: tab == entry,
                    out,
                    news: row.news,
                    note: row.note,
                    keys: row.keys,
                }
            })
            .collect()
    }

    /// Draws `entry` (on screen this frame) with `draw`, in the window it is
    /// a tab of or in its own. `folded` is what the bar says while the
    /// window is folded up to it, where that is more than its title.
    pub(super) fn draw_window(
        &mut self,
        ctx: &egui::Context,
        entry: menu::Entry,
        folded: Option<String>,
        draw: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        let window = group_of(entry);
        let tabs = self.tabs_of(entry);
        let out = window.is_none() || tabs.iter().any(|t| t.current && t.out);
        let at = window.filter(|_| !out).unwrap_or(entry);
        let frame = frame(at);
        let mut kept = self.kept_windows.remove(&at).unwrap_or_default();
        let fold = &mut kept.placed.fold;
        let builder = title_bar::undecorated(egui::ViewportBuilder::default())
            .with_title(frame.title)
            .with_always_on_top()
            // The game keeps the keyboard (but while a box is typed in).
            .with_active(false)
            .with_inner_size(frame.size)
            .with_min_inner_size(fold.least(frame.min));
        let mut draw = Some(draw);
        let mut typing = false;
        let ((), hold) = title_bar::app_moved(ctx, || {
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of(frame.title),
                builder,
                |ui, _class| {
                    let title = folded
                        .as_deref()
                        .filter(|_| fold.folded())
                        .unwrap_or(frame.title);
                    let bar = title_bar::show(ui, title, fold);
                    if bar.closed {
                        self.window_asks.push((entry, Act::Close));
                    }
                    if bar.folded {
                        if folded.is_some() {
                            // The bar may count seconds.
                            ui.ctx().request_repaint_after(Duration::from_secs(1));
                        }
                        // No box to type in: the game gets the keyboard back.
                        return;
                    }
                    egui::CentralPanel::default().show(ui, |ui| {
                        let pressed = match window {
                            Some(window) if out => put_back(ui, entry, window),
                            Some(_) => strip(ui, &tabs, true),
                            None => None,
                        };
                        self.window_asks.extend(pressed);
                        // The screens share the window: without a name of
                        // its own each would scroll to where the last was.
                        ui.push_id(entry.label(), |ui| {
                            if let Some(draw) = draw.take() {
                                draw(self, ui);
                            }
                        });
                    });
                    title_bar::resize_edges(ui);
                    typing = ui.ctx().text_edit_focused();
                },
            );
        });
        if !self.window_asks.is_empty() {
            // Done before the next frame's windows: there must be one.
            ctx.request_repaint();
        }
        kept.placed.follow_fold(frame.title);
        let saved = (frame.place)(&mut self.config()).map(|v| *v);
        let min = points_to_pixels(ctx, frame.min);
        if let Some(place) = kept.placed.keep(true, frame.title, saved, hold, min) {
            self.change_config("where a window is", |c| {
                for (now, to) in (frame.place)(c).into_iter().zip(place) {
                    *now = to;
                }
            });
        }
        if kept.placed.busy() {
            ctx.request_repaint();
        }
        if let Some(found) = win::find(frame.title) {
            self.keyboard_while_typing(found, typing, &mut kept.keyboard);
            if !kept.iconed {
                kept.iconed = win::use_exe_icon(found);
            }
        }
        kept.drawn = true;
        self.kept_windows.insert(at, kept);
    }

    /// After every window of a frame: those closed since are forgotten, and
    /// one closed while a box in it was typed in gives the game the
    /// keyboard back.
    pub(super) fn drop_closed_windows(&mut self) {
        let mut had_keyboard = false;
        self.kept_windows.retain(|_, kept| {
            let drawn = std::mem::take(&mut kept.drawn);
            had_keyboard |= !drawn && kept.keyboard;
            drawn
        });
        if had_keyboard && let Some(game) = self.game {
            win::activate(game);
        }
    }
}

/// The tab shown, its line, and one the mouse is over.
const CURRENT: Color32 = Color32::from_rgb(40, 34, 24);
const LINE: Color32 = Color32::from_rgb(200, 180, 130);
const HOVERED: Color32 = Color32::from_rgb(58, 48, 30);
const TAB_HEIGHT: f32 = 28.0;
/// Room at each side of a tab's words, and between them and its marks.
const PAD: f32 = 12.0;
const GAP: f32 = 6.0;
/// The arrow that lifts a tab out, and its count's circle.
const ARROW: f32 = 12.0;

/// The row of tabs across the top of a window. `lift`: the current one has
/// the arrow that lifts it out (not in the panel, for a harness run).
pub(super) fn strip(ui: &mut egui::Ui, tabs: &[Tab], lift: bool) -> Option<(menu::Entry, Act)> {
    let mut asked = None;
    let row = ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
        for tab in tabs {
            asked = one_tab(ui, tab, lift).or(asked);
        }
    });
    let line = row.response.rect;
    ui.painter().hline(
        ui.max_rect().x_range(),
        line.bottom() + 1.0,
        egui::Stroke::new(1.0, Color32::from_rgb(70, 58, 36)),
    );
    ui.add_space(6.0);
    asked
}

fn one_tab(ui: &mut egui::Ui, tab: &Tab, lift: bool) -> Option<(menu::Entry, Act)> {
    let name = tab.entry.tab_label();
    let font = if look::current(ui.ctx()).is_some() {
        egui::FontId::new(16.0, look::small_caps())
    } else {
        egui::FontId::proportional(14.0)
    };
    let colour = if tab.current {
        Color32::from_rgb(255, 226, 150)
    } else if tab.out {
        panel::MUTED
    } else {
        panel::PRICE
    };
    let words = ui.painter().layout_no_wrap(name.to_owned(), font, colour);
    // What it is doing is only news while it isn't the one looked at.
    let note = tab.note.filter(|_| !tab.current).map(|note| {
        ui.painter().layout_no_wrap(
            note.to_owned(),
            egui::FontId::proportional(11.0),
            panel::PRICE,
        )
    });
    // Moves it out, or (muted, on one already out) says it is.
    let arrow = tab.out || (lift && tab.current);
    let mut width = 2.0 * PAD + words.size().x;
    width += note.as_ref().map_or(0.0, |n| GAP + n.size().x);
    width += if tab.news > 0 { GAP + ARROW } else { 0.0 };
    width += if arrow { GAP + ARROW } else { 0.0 };
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, TAB_HEIGHT), egui::Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, tab.current, name));
    let painter = ui.painter();
    if response.hovered() || tab.current {
        let fill = if tab.current { CURRENT } else { HOVERED };
        painter.rect_filled(rect, 3.0, fill);
    }
    if tab.current {
        painter.hline(rect.x_range(), rect.bottom(), egui::Stroke::new(2.0, LINE));
    }
    let mut x = rect.left() + PAD;
    let y = rect.center().y;
    let mut put = |galley: std::sync::Arc<egui::Galley>| {
        let size = galley.size();
        painter.galley(egui::pos2(x, y - size.y / 2.0), galley, colour);
        x += size.x + GAP;
    };
    put(words);
    if let Some(note) = note {
        put(note);
    }
    if tab.news > 0 {
        let at = egui::pos2(x + ARROW / 2.0, y);
        painter.circle_filled(at, 7.5, Color32::from_rgb(196, 64, 48));
        painter.text(
            at,
            egui::Align2::CENTER_CENTER,
            tab.news.min(99).to_string(),
            egui::FontId::proportional(10.0),
            Color32::WHITE,
        );
        x += ARROW + GAP;
    }
    let mut asked = None;
    if arrow {
        let at =
            egui::Rect::from_min_size(egui::pos2(x, y - ARROW / 2.0), egui::Vec2::splat(ARROW));
        if tab.out {
            out_arrow(ui, at, colour);
        } else {
            // Its own button over the tab's end, a little bigger than drawn.
            let button = ui
                .interact(
                    at.expand(5.0),
                    response.id.with("own window"),
                    egui::Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Open this tab in a window of its own (closing it puts it back)");
            button
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Own window"));
            let colour = if button.hovered() {
                Color32::WHITE
            } else {
                colour
            };
            out_arrow(ui, at, colour);
            if button.clicked() {
                asked = Some((tab.entry, Act::Lift));
            }
        }
    }
    let mut tip = if tab.out {
        "In a window of its own. Click to bring it back here".to_owned()
    } else {
        tab.entry.tip().to_owned()
    };
    if !tab.keys.is_empty() {
        tip = format!("{tip} ({})", tab.keys);
    }
    if response.on_hover_text(tip).clicked() && asked.is_none() && !tab.current {
        let act = if tab.out { Act::PutBack } else { Act::Show };
        asked = Some((tab.entry, act));
    }
    asked
}

/// An arrow leaving a box, as programs mark "opens in its own window"
/// (painted: the game's fonts have none).
fn out_arrow(ui: &egui::Ui, at: egui::Rect, colour: Color32) {
    let stroke = egui::Stroke::new(1.3, colour);
    let point = |x: f32, y: f32| at.min + egui::vec2(x, y) * (ARROW / 12.0);
    let painter = ui.painter();
    painter.add(egui::Shape::line(
        vec![
            point(5.0, 2.5),
            point(1.0, 2.5),
            point(1.0, 11.0),
            point(9.5, 11.0),
            point(9.5, 7.0),
        ],
        stroke,
    ));
    painter.line_segment([point(5.0, 7.0), point(11.0, 1.0)], stroke);
    painter.add(egui::Shape::line(
        vec![point(7.0, 1.0), point(11.0, 1.0), point(11.0, 5.0)],
        stroke,
    ));
}

/// In a tab's own window: the way back into the one it came from.
fn put_back(
    ui: &mut egui::Ui,
    entry: menu::Entry,
    window: menu::Entry,
) -> Option<(menu::Entry, Act)> {
    ui.small_button(format!("Put back in {}", window.label()))
        .clicked()
        .then_some((entry, Act::PutBack))
}
