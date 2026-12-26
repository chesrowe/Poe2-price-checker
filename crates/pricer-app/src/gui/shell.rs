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
    place: Place,
}

/// Where a window's place is kept.
enum Place {
    /// In the config.
    Config(fn(&mut Config) -> [&mut i32; 4]),
    /// Until the app closes, opened here at first: for tabs seldom lifted
    /// out, which aren't worth four settings each.
    Run([i32; 2]),
}

/// The window `entry` is drawn in when it is its own (a window with tabs,
/// or a tab lifted out).
fn frame(entry: menu::Entry) -> Frame {
    match entry {
        menu::Entry::Character => Frame {
            title: menu::Entry::Character.label(),
            // The passive tree (900 wide in a window of its own) with the
            // character's sheet beside it.
            size: [1240.0, 860.0],
            min: [560.0, 420.0],
            place: Place::Config(|c| {
                [
                    &mut c.character_window_x,
                    &mut c.character_window_y,
                    &mut c.character_window_width,
                    &mut c.character_window_height,
                ]
            }),
        },
        menu::Entry::Upgrades => Frame {
            title: menu::Entry::Upgrades.label(),
            // Wide enough for the Trader's rows, tall enough for the
            // optimizer's set-up (720 and 820 in windows of their own).
            size: [740.0, 840.0],
            min: [480.0, 380.0],
            place: Place::Config(|c| {
                [
                    &mut c.upgrades_window_x,
                    &mut c.upgrades_window_y,
                    &mut c.upgrades_window_width,
                    &mut c.upgrades_window_height,
                ]
            }),
        },
        menu::Entry::Checkup => Frame {
            title: checkup::WINDOW_TITLE,
            size: [440.0, 640.0],
            min: checkup::MIN_SIZE,
            place: Place::Config(|c| {
                [
                    &mut c.checkup_window_x,
                    &mut c.checkup_window_y,
                    &mut c.checkup_window_width,
                    &mut c.checkup_window_height,
                ]
            }),
        },
        menu::Entry::Sheet => Frame {
            title: sheet::WINDOW_TITLE,
            size: [360.0, 800.0],
            min: sheet::MIN_SIZE,
            place: Place::Config(|c| {
                [
                    &mut c.sheet_window_x,
                    &mut c.sheet_window_y,
                    &mut c.sheet_window_width,
                    &mut c.sheet_window_height,
                ]
            }),
        },
        menu::Entry::Items => Frame {
            title: items::WINDOW_TITLE,
            size: [560.0, 720.0],
            min: items::MIN_SIZE,
            place: Place::Config(|c| {
                [
                    &mut c.items_window_x,
                    &mut c.items_window_y,
                    &mut c.items_window_width,
                    &mut c.items_window_height,
                ]
            }),
        },
        menu::Entry::Skills => Frame {
            title: skills::WINDOW_TITLE,
            size: [640.0, 760.0],
            min: skills::MIN_SIZE,
            place: Place::Config(|c| {
                [
                    &mut c.skills_window_x,
                    &mut c.skills_window_y,
                    &mut c.skills_window_width,
                    &mut c.skills_window_height,
                ]
            }),
        },
        menu::Entry::Tree => Frame {
            title: tree::WINDOW_TITLE,
            size: [900.0, 800.0],
            min: tree::MIN_SIZE,
            place: Place::Config(|c| {
                [
                    &mut c.pob_tree_window_x,
                    &mut c.pob_tree_window_y,
                    &mut c.pob_tree_window_width,
                    &mut c.pob_tree_window_height,
                ]
            }),
        },
        menu::Entry::Rotation => Frame {
            title: rotation::WINDOW_TITLE,
            size: [640.0, 620.0],
            min: rotation::MIN_SIZE,
            place: Place::Config(|c| {
                [
                    &mut c.rotation_window_x,
                    &mut c.rotation_window_y,
                    &mut c.rotation_window_width,
                    &mut c.rotation_window_height,
                ]
            }),
        },
        menu::Entry::PobConfig => Frame {
            title: pob_config::WINDOW_TITLE,
            size: [460.0, 820.0],
            min: pob_config::MIN_SIZE,
            place: Place::Config(|c| {
                [
                    &mut c.pob_config_window_x,
                    &mut c.pob_config_window_y,
                    &mut c.pob_config_window_width,
                    &mut c.pob_config_window_height,
                ]
            }),
        },
        menu::Entry::Calcs => Frame {
            title: calcs::WINDOW_TITLE,
            size: [560.0, 820.0],
            min: calcs::MIN_SIZE,
            place: Place::Config(|c| {
                [
                    &mut c.calcs_window_x,
                    &mut c.calcs_window_y,
                    &mut c.calcs_window_width,
                    &mut c.calcs_window_height,
                ]
            }),
        },
        menu::Entry::Build => Frame {
            title: build::WINDOW_TITLE,
            size: [520.0, 560.0],
            min: build::MIN_SIZE,
            place: Place::Config(|c| {
                [
                    &mut c.build_window_x,
                    &mut c.build_window_y,
                    &mut c.build_window_width,
                    &mut c.build_window_height,
                ]
            }),
        },
        menu::Entry::Optimizer => Frame {
            title: optimizer::WINDOW_TITLE,
            // Wide enough for two change toggles side by side and the
            // results' columns (the mockup Ches approved is 600 wide).
            size: [600.0, 820.0],
            min: optimizer::MIN_SIZE,
            place: Place::Config(|c| {
                [
                    &mut c.optimizer_window_x,
                    &mut c.optimizer_window_y,
                    &mut c.optimizer_window_width,
                    &mut c.optimizer_window_height,
                ]
            }),
        },
        menu::Entry::Trader => Frame {
            title: trader::WINDOW_TITLE,
            size: [720.0, 760.0],
            min: [480.0, 320.0],
            place: Place::Config(|c| {
                [
                    &mut c.trader_window_x,
                    &mut c.trader_window_y,
                    &mut c.trader_window_width,
                    &mut c.trader_window_height,
                ]
            }),
        },
        menu::Entry::Progress => Frame {
            title: menu::Entry::Progress.label(),
            size: [560.0, 700.0],
            min: [400.0, 300.0],
            place: Place::Config(|c| {
                [
                    &mut c.road_window_x,
                    &mut c.road_window_y,
                    &mut c.road_window_width,
                    &mut c.road_window_height,
                ]
            }),
        },
        menu::Entry::Setup => Frame {
            title: menu::Entry::Setup.label(),
            size: [600.0, 760.0],
            min: [420.0, 360.0],
            place: Place::Config(|c| {
                [
                    &mut c.settings_window_x,
                    &mut c.settings_window_y,
                    &mut c.settings_window_width,
                    &mut c.settings_window_height,
                ]
            }),
        },
        menu::Entry::History => Frame {
            title: menu::Entry::History.label(),
            size: [640.0, 720.0],
            min: build::MIN_SIZE,
            place: Place::Run([700, 180]),
        },
        menu::Entry::Campaign => Frame {
            title: campaign::WINDOW_TITLE,
            size: [520.0, 700.0],
            min: [360.0, 300.0],
            place: Place::Run([560, 180]),
        },
        menu::Entry::Road => Frame {
            title: road::WINDOW_TITLE,
            size: [440.0, 540.0],
            min: road::MIN_SIZE,
            place: Place::Run([580, 200]),
        },
        menu::Entry::Maps => Frame {
            title: menu::Entry::Maps.label(),
            size: [440.0, 540.0],
            min: road::MIN_SIZE,
            place: Place::Run([600, 220]),
        },
        menu::Entry::Deaths => Frame {
            title: menu::Entry::Deaths.label(),
            size: [440.0, 540.0],
            min: road::MIN_SIZE,
            place: Place::Run([620, 240]),
        },
        menu::Entry::BossTimes => Frame {
            title: menu::Entry::BossTimes.label(),
            size: [440.0, 540.0],
            min: road::MIN_SIZE,
            place: Place::Run([640, 260]),
        },
        menu::Entry::Settings => Frame {
            title: settings::WINDOW_TITLE,
            size: [560.0, 680.0],
            min: settings::MIN_SIZE,
            place: Place::Run([660, 160]),
        },
        menu::Entry::LootFilter => Frame {
            title: loot_filter::WINDOW_TITLE,
            size: [560.0, 760.0],
            min: [420.0, 320.0],
            place: Place::Run([680, 140]),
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

/// Whether what `entry`'s row or key does is worked out here.
pub(super) fn is_asked(entry: menu::Entry) -> bool {
    let window = menu::Entry::TABBED.iter().any(|(w, _)| *w == entry);
    window || entry == menu::Entry::Sheet || group_of(entry).is_some()
}

/// Whether a tab of My character has the plan's Save and Drop on it (the
/// character's sheet beside it has them for the others).
fn has_plan(tab: menu::Entry) -> bool {
    use menu::Entry::{Calcs, Checkup, Items, Skills, Tree};
    matches!(tab, Checkup | Items | Skills | Tree | Calcs)
}

impl App {
    /// Whether `entry`, one of the screens drawn here, is on screen.
    fn open_flag(&mut self, entry: menu::Entry) -> Option<&mut bool> {
        match entry {
            menu::Entry::Optimizer => Some(&mut self.optimizer.open),
            menu::Entry::Trader => Some(&mut self.trader.open),
            menu::Entry::Checkup => Some(&mut self.checkup.open),
            menu::Entry::Items => Some(&mut self.items.open),
            menu::Entry::Skills => Some(&mut self.skills.open),
            menu::Entry::Tree => Some(&mut self.pob_tree.open),
            menu::Entry::Rotation => Some(&mut self.rotation.open),
            menu::Entry::PobConfig => Some(&mut self.pob_config.open),
            menu::Entry::Calcs => Some(&mut self.calcs.open),
            menu::Entry::Build => Some(&mut self.build_win.open),
            menu::Entry::Campaign => Some(&mut self.campaign.open),
            menu::Entry::Road => Some(&mut self.road.open),
            menu::Entry::LootFilter => Some(&mut self.loot_filter.open),
            _ => None,
        }
    }

    /// Shows a screen, opening its window if needed; never closes it.
    pub(super) fn show_entry(&mut self, entry: menu::Entry) {
        if self.harness.is_some() && self.in_panel() {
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
        if self.in_panel() {
            self.window_asks.clear();
            return;
        }
        let mut settings_closed = false;
        for (entry, mut act) in std::mem::take(&mut self.window_asks) {
            // The Settings' key and row never close them: what was typed
            // would go with them. They only bring them up.
            let up = match entry {
                menu::Entry::Settings => self.on_screen(entry),
                menu::Entry::Setup => self.shown_tab(entry).is_some(),
                _ => false,
            };
            if act == Act::Press && up {
                act = Act::Show;
            }
            settings_closed |= entry == menu::Entry::Settings && act == Act::Close;
            if entry == menu::Entry::Sheet {
                self.do_sheet_ask(act);
                continue;
            }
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
        // The history is kept in the Build screen's state.
        self.build_win.open |= self.on_screen(menu::Entry::History);
        self.keep_settings(settings_closed);
        // (Worked out while the window is folded or on any tab: it is a
        // glance away, and PoB answers it with the tab's own numbers.)
        self.sheet.open = self.sheet_out || self.sheet_beside();
    }

    /// The character's sheet isn't one of My character's tabs but beside
    /// whichever is shown, so its key and buttons have rules of their own:
    /// as a tab's, they show it where it is or put it away.
    fn do_sheet_ask(&mut self, act: Act) {
        let window = menu::Entry::Character;
        match act {
            Act::Press if self.sheet_out => self.sheet_out = false,
            Act::Press if self.sheet_beside() => self.press_window(window),
            Act::Close => self.sheet_out = false,
            Act::Lift => self.sheet_out = true,
            Act::Show if self.sheet_out => {}
            Act::Press | Act::Show | Act::PutBack => {
                self.sheet_out = false;
                self.show_sidebar(true);
                if self.shown_tab(window).is_none() {
                    self.press_window(window);
                }
            }
        }
        if matches!(act, Act::Press | Act::Show | Act::PutBack) {
            let at = if self.sheet_out {
                menu::Entry::Sheet
            } else {
                window
            };
            if let Some(kept) = self.kept_windows.get_mut(&at) {
                kept.placed.fold.open_out();
            }
        }
    }

    fn press_window(&mut self, window: menu::Entry) {
        for (w, tabs) in &mut self.tabbed {
            if *w == window {
                tabs.press_window();
            }
        }
    }

    /// Whether `entry`, a tab, is drawn somewhere.
    pub(super) fn on_screen(&self, entry: menu::Entry) -> bool {
        self.tabbed.iter().any(|(_, tabs)| tabs.on_screen(entry))
    }

    /// The Settings are made when they are first shown and dropped with
    /// what was typed in them when they are closed, but not when only the
    /// tab beside them is shown, or the window is closed on that tab: then
    /// changes not saved yet would be lost without having been in sight.
    fn keep_settings(&mut self, closed: bool) {
        let settings = menu::Entry::Settings;
        if self.on_screen(settings) {
            if self.settings.is_none() {
                self.new_settings();
            }
            return;
        }
        let window = self.shown_tab(menu::Entry::Setup).is_some();
        let same = |s: &settings::Settings| s.config == self.config();
        if !window && (closed || self.settings.as_ref().is_some_and(same)) {
            self.settings = None;
        }
    }

    /// The tab a window with tabs is open on.
    fn shown_tab(&self, window: menu::Entry) -> Option<menu::Entry> {
        let (_, tabs) = self.tabbed.iter().find(|(w, _)| *w == window)?;
        tabs.shown()
    }

    /// The character's sheet is on screen beside My character's tabs.
    fn sheet_beside(&self) -> bool {
        let open = self.shown_tab(menu::Entry::Character).is_some();
        open && !self.sheet_out && self.config().sheet_sidebar
    }

    /// My character, or anything that is part of it, is open.
    pub(super) fn character_open(&self) -> bool {
        self.sheet.open
            || self.checkup.open
            || self.items.open
            || self.skills.open
            || self.pob_tree.open
            || self.rotation.open
            || self.pob_config.open
            || self.calcs.open
            || self.build_win.open
    }

    fn show_sidebar(&mut self, on: bool) {
        if self.config().sheet_sidebar != on {
            self.change_config("the character's sheet beside the tabs", |c| {
                c.sheet_sidebar = on;
            });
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
        let window = match entry {
            // Drawn here only when lifted out of it.
            menu::Entry::Sheet => Some(menu::Entry::Character),
            _ => group_of(entry),
        };
        let tabs = self.tabs_of(entry);
        let out = tabs.is_empty() || tabs.iter().any(|t| t.current && t.out);
        let at = window.filter(|_| !out).unwrap_or(entry);
        let look = frame(at);
        let mut kept = self.kept_windows.remove(&at).unwrap_or_default();
        let fold = &mut kept.placed.fold;
        let builder = title_bar::undecorated(egui::ViewportBuilder::default())
            .with_title(look.title)
            .with_always_on_top()
            // The game keeps the keyboard (but while a box is typed in).
            .with_active(false)
            .with_inner_size(look.size)
            .with_min_inner_size(fold.least(look.min));
        let mut draw = Some(draw);
        let mut typing = false;
        let ((), hold) = title_bar::app_moved(ctx, || {
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of(look.title),
                builder,
                |ui, _class| {
                    let title = folded
                        .as_deref()
                        // Its bare name would hide which window it is.
                        .filter(|f| fold.folded() && *f != frame(entry).title)
                        .unwrap_or(look.title);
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
                    // Across the whole window, over the character's sheet
                    // too: My character's nine tabs don't fit beside it.
                    if window.is_some() && !out {
                        let ground =
                            egui::Frame::new()
                                .fill(look::TAB_GROUND)
                                .inner_margin(egui::Margin {
                                    left: 8,
                                    right: 8,
                                    top: 6,
                                    bottom: 0,
                                });
                        let pressed = egui::Panel::top("tabs")
                            .resizable(false)
                            .show_separator_line(false)
                            .frame(ground)
                            .show(ui, |ui| strip(ui, &tabs, true));
                        self.window_asks.extend(pressed.inner);
                    }
                    if at == menu::Entry::Character {
                        self.sheet_side(ui, entry);
                    }
                    framed(egui::CentralPanel::default(), ui, |ui| {
                        if let Some(window) = window.filter(|_| out) {
                            self.window_asks.extend(put_back(ui, entry, window));
                        }
                        // The screens share the window: without a name of
                        // its own each would scroll to where the last was.
                        ui.push_id(entry.label(), |ui| {
                            if let Some(draw) = draw.take() {
                                look::across(ui, |ui| draw(self, ui));
                            }
                        });
                    });
                    title_bar::resize_edges(ui);
                    if let Some((_, shot)) = self.window_shot.as_ref().filter(|(w, _)| *w == at) {
                        take_picture(ui, shot);
                    }
                    typing = ui.ctx().text_edit_focused();
                },
            );
        });
        if !self.window_asks.is_empty() {
            // Done before the next frame's windows: there must be one.
            ctx.request_repaint();
        }
        kept.placed.follow_fold(look.title);
        let mut saved = match look.place {
            Place::Config(of) => of(&mut self.config()).map(|v| *v),
            Place::Run([x, y]) => *self.run_places.entry(at).or_insert([x, y, 0, 0]),
        };
        if self.harness.is_some() {
            // On the run's own screen, not in the user's way.
            [saved[0], saved[1]] = [self.stage.0 + 40, self.stage.1 + 40];
        }
        let min = points_to_pixels(ctx, look.min);
        if let Some(place) = kept.placed.keep(true, look.title, saved, hold, min) {
            match look.place {
                Place::Config(of) => self.change_config("where a window is", |c| {
                    for (now, to) in of(c).into_iter().zip(place) {
                        *now = to;
                    }
                }),
                Place::Run(_) => {
                    self.run_places.insert(at, place);
                }
            }
        }
        if kept.placed.busy() {
            ctx.request_repaint();
        }
        if let Some(found) = win::find(look.title) {
            self.keyboard_while_typing(found, typing, &mut kept.keyboard);
            if !kept.iconed {
                kept.iconed = win::use_exe_icon(found);
            }
        }
        kept.drawn = true;
        self.kept_windows.insert(at, kept);
    }

    /// The character's sheet down the side of My character, on its tab
    /// `tab`; put away, a button to bring it back.
    fn sheet_side(&mut self, ui: &mut egui::Ui, tab: menu::Entry) {
        if self.sheet_out {
            return;
        }
        if !self.config().sheet_sidebar {
            let shown = egui::Panel::left("sheet put away")
                .resizable(false)
                .default_size(38.0)
                .show(ui, |ui| {
                    side_arrow(ui, false, "Show your character's stats here")
                });
            if shown.inner {
                self.window_asks.push((menu::Entry::Sheet, Act::Show));
            }
            return;
        }
        // Never so wide that the tab beside it is squeezed out.
        let most = (ui.available_width() * 0.45).max(200.0);
        egui::Panel::left("sheet beside")
            .resizable(true)
            .default_size(300.0)
            .size_range(200.0..=most)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if side_arrow(ui, true, "Put your character's stats away") {
                        self.show_sidebar(false);
                    }
                    let tip = "Open the stats in a window of their own (closing it puts them back)";
                    let (at, lift) =
                        ui.allocate_exact_size(egui::Vec2::splat(20.0), egui::Sense::click());
                    lift.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, "Stats in own window")
                    });
                    let colour = if lift.hovered() {
                        Color32::WHITE
                    } else {
                        panel::MUTED
                    };
                    let at = egui::Rect::from_center_size(at.center(), egui::Vec2::splat(ARROW));
                    out_arrow(ui, at, colour);
                    if lift.on_hover_text(tip).clicked() {
                        self.window_asks.push((menu::Entry::Sheet, Act::Lift));
                    }
                });
                look::separator(ui);
                look::across(ui, |ui| {
                    let beside = sheet::Beside::Tab {
                        plan: has_plan(tab),
                    };
                    sheet::contents(ui, &mut self.sheet, f32::INFINITY, beside);
                });
            });
    }

    /// Whether the screens are drawn in the panel: a preview's and a harness
    /// run's are, unless the script asked for the real window (`window`).
    pub(super) fn in_panel(&self) -> bool {
        self.preview.is_some() || (self.harness.is_some() && !self.real_windows)
    }

    /// A harness run's `window` step: from now on the app's real windows,
    /// `name`'s (a window or a tab of one) up. Whether there is such a one.
    pub(super) fn show_real_window(&mut self, name: &str) -> bool {
        let tabs = menu::Entry::TABBED.iter().flat_map(|(_, tabs)| *tabs);
        let Some(entry) = tabs.copied().find(|e| e.tab_label() == name) else {
            return false;
        };
        self.real_windows = true;
        self.show_entry(entry);
        true
    }

    /// The window with the tab `name` as it is drawn: asked for at the first
    /// call, there a frame or so later, then forgotten. Taken from what the
    /// app paints, not from the screen, which is white while the monitors
    /// are asleep (so were the first pictures, on Ches's PC).
    pub(super) fn window_picture(&mut self, name: &str) -> Option<egui::ColorImage> {
        let (window, _) = menu::Entry::TABBED
            .iter()
            .find(|(_, tabs)| tabs.iter().any(|e| e.tab_label() == name))?;
        let (_, shot) = self
            .window_shot
            .get_or_insert_with(|| (*window, WindowShot::default()));
        let picture = shot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()?;
        self.window_shot = None;
        Some(picture)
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

/// Where a window's picture is put once it is painted.
pub(super) type WindowShot = std::sync::Arc<std::sync::Mutex<Option<egui::ColorImage>>>;

/// Reads this window's picture into `shot` when all of it is painted: eframe
/// takes `ViewportCommand::Screenshot` for the panel's window alone, not for
/// the ones shown from within it. So a paint of its own, over everything else.
fn take_picture(ui: &egui::Ui, shot: &WindowShot) {
    let shot = shot.clone();
    let read = eframe::egui_glow::CallbackFn::new(move |info, painter| {
        let picture = painter.read_screen_rgba(info.screen_size_px);
        *shot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(picture);
    });
    let top = egui::LayerId::new(egui::Order::Debug, egui::Id::unique("window shot"));
    ui.ctx().layer_painter(top).add(egui::PaintCallback {
        rect: ui.ctx().content_rect(),
        callback: std::sync::Arc::new(read),
    });
}

/// The tab shown, its line, and one the mouse is over.
const CURRENT: Color32 = Color32::from_rgb(40, 34, 24);
const LINE: Color32 = Color32::from_rgb(200, 180, 130);
const HOVERED: Color32 = Color32::from_rgb(58, 48, 30);
const TAB_HEIGHT: f32 = 28.0;
/// With the game's art: its tab, and the picture on it.
const ART_TAB_HEIGHT: f32 = 34.0;
const ICON: f32 = 22.0;
/// Room at each side of a tab's words, and between them and its marks.
const PAD: f32 = 12.0;
const GAP: f32 = 6.0;
/// The arrow that lifts a tab out, and its count's circle.
const ARROW: f32 = 12.0;

/// What a window shows, in the game's heavy frame with its corners when its
/// art is there.
fn framed(panel: egui::CentralPanel, ui: &mut egui::Ui, draw: impl FnOnce(&mut egui::Ui)) {
    /// From the frame's outer edge to what it holds: its side is 8 points
    /// thick, and its corners' ornaments reach over a little more.
    const IN: f32 = 14.0;
    if look::current(ui.ctx()).is_none() {
        panel.show(ui, draw);
        return;
    }
    let margin = egui::Frame::new().fill(look::GROUND).inner_margin(IN + 4.0);
    panel.frame(margin).show(ui, |ui| {
        let edge = ui.max_rect().expand(IN);
        look::paint_piece(ui, "frame-ornate", "normal", edge, Color32::WHITE);
        draw(ui);
    });
}

/// The row of tabs across the top of a window. `lift`: the current one has
/// the arrow that lifts it out (not in the panel, for a harness run).
pub(super) fn strip(ui: &mut egui::Ui, tabs: &[Tab], lift: bool) -> Option<(menu::Entry, Act)> {
    let mut asked = None;
    let art = look::current(ui.ctx()).is_some();
    let row = ui.horizontal_wrapped(|ui| {
        // The game's tab is clear at both its ends: closer, so that they
        // stand as they do in the stash.
        let between = if art { -8.0 } else { 2.0 };
        ui.spacing_mut().item_spacing = egui::vec2(between, 2.0);
        let size = TabSize::to_fit(ui, tabs, lift, art, between);
        for tab in tabs {
            asked = one_tab(ui, tab, lift, size).or(asked);
        }
    });
    if art {
        // The game's tabs stand on what they open, with no line between.
        return asked;
    }
    let line = row.response.rect;
    ui.painter().hline(
        ui.max_rect().x_range(),
        line.bottom() + 1.0,
        egui::Stroke::new(1.0, Color32::from_rgb(70, 58, 36)),
    );
    ui.add_space(6.0);
    asked
}

/// How big the tabs of a row are drawn.
#[derive(Clone, Copy)]
struct TabSize {
    font: f32,
    icon: f32,
    pad: f32,
}

impl TabSize {
    const PLAIN: Self = Self {
        font: 14.0,
        icon: 0.0,
        pad: PAD,
    };

    /// With the game's art, its words `font` points high.
    fn art(font: f32) -> Self {
        let scale = font / 16.0;
        Self {
            font,
            icon: ICON * scale,
            // The art's own rounded ends take some of the room.
            pad: (PAD + 3.0) * scale,
        }
    }

    /// As big as lets all of `tabs` stand in one row, down to words that
    /// still read well: My character's nine don't fit the window's usual
    /// width full size. In less room yet they take a second row.
    fn to_fit(ui: &egui::Ui, tabs: &[Tab], lift: bool, art: bool, between: f32) -> Self {
        if !art {
            return Self::PLAIN;
        }
        let room = ui.available_width();
        // Half a point at a time: the font is drawn anew for each size.
        (25..=32)
            .rev()
            .map(|half| Self::art(half as f32 / 2.0))
            .find(|size| {
                let wide = tabs.iter().map(|t| size.width(ui, t, lift) + between);
                wide.sum::<f32>() <= room
            })
            .unwrap_or(Self::art(12.5))
    }

    fn font(self) -> egui::FontId {
        if self.icon > 0.0 {
            egui::FontId::new(self.font, look::small_caps())
        } else {
            egui::FontId::proportional(self.font)
        }
    }

    fn width(self, ui: &egui::Ui, tab: &Tab, lift: bool) -> f32 {
        let wide = |text: &str, font| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font, Color32::WHITE)
                .size()
                .x
        };
        let mut width = 2.0 * self.pad + wide(tab.entry.tab_label(), self.font());
        width += if self.icon > 0.0 {
            self.icon + GAP
        } else {
            0.0
        };
        if let Some(note) = tab.note.filter(|_| !tab.current) {
            width += GAP + wide(note, egui::FontId::proportional(NOTE_FONT));
        }
        width += if tab.news > 0 { GAP + ARROW } else { 0.0 };
        width += if has_arrow(tab, lift) {
            GAP + ARROW
        } else {
            0.0
        };
        width
    }
}

/// What a tab is doing ("working"), in small words.
const NOTE_FONT: f32 = 11.0;

/// Moves it out, or (muted, on one already out) says it is.
fn has_arrow(tab: &Tab, lift: bool) -> bool {
    tab.out || (lift && tab.current)
}

fn one_tab(ui: &mut egui::Ui, tab: &Tab, lift: bool, size: TabSize) -> Option<(menu::Entry, Act)> {
    let name = tab.entry.tab_label();
    let art = look::current(ui.ctx()).is_some();
    // On the game's art, the colours it writes on its stash tabs: dark on
    // the open one, which is light.
    let colour = if art && tab.current {
        Color32::from_rgb(59, 44, 27)
    } else if art && !tab.out {
        Color32::from_rgb(227, 205, 151)
    } else if tab.current {
        Color32::from_rgb(255, 226, 150)
    } else if tab.out {
        panel::MUTED
    } else {
        panel::PRICE
    };
    let words = ui
        .painter()
        .layout_no_wrap(name.to_owned(), size.font(), colour);
    // What it is doing is only news while it isn't the one looked at.
    let note = tab.note.filter(|_| !tab.current).map(|note| {
        ui.painter().layout_no_wrap(
            note.to_owned(),
            egui::FontId::proportional(NOTE_FONT),
            panel::PRICE,
        )
    });
    let arrow = has_arrow(tab, lift);
    let width = size.width(ui, tab, lift);
    let height = if art { ART_TAB_HEIGHT } else { TAB_HEIGHT };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, tab.current, name));
    let painter = ui.painter();
    if art {
        // The game's tab is white, made to be coloured: its own two colours,
        // and one between them under the pointer.
        let tint = if tab.current {
            Color32::from_rgb(227, 205, 151)
        } else if response.hovered() {
            Color32::from_rgb(135, 114, 77)
        } else {
            Color32::from_rgb(98, 82, 54)
        };
        look::paint_piece(ui, "tab", "normal", rect, tint);
    } else if response.hovered() || tab.current {
        let fill = if tab.current { CURRENT } else { HOVERED };
        painter.rect_filled(rect, 3.0, fill);
    }
    if tab.current && !art {
        painter.hline(rect.x_range(), rect.bottom(), egui::Stroke::new(2.0, LINE));
    }
    let mut x = rect.left() + size.pad;
    let y = rect.center().y;
    if art {
        // Dark on the light tab, as its words are.
        let tint = if tab.current {
            Color32::from_rgb(70, 54, 34)
        } else {
            Color32::WHITE
        };
        let at = egui::Rect::from_min_size(
            egui::pos2(x, y - size.icon / 2.0),
            egui::Vec2::splat(size.icon),
        );
        look::paint_piece(ui, tab.entry.icon(), "normal", at, tint);
        x += size.icon + GAP;
    }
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
            let colour = if button.hovered() && !art {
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

/// The button that puts the side panel away (`shown`) or brings it back: a
/// painted chevron pointing where it goes (the game's fonts have none).
fn side_arrow(ui: &mut egui::Ui, shown: bool, tip: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(20.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    let colour = if response.hovered() {
        Color32::WHITE
    } else {
        panel::PRICE
    };
    let way = if shown { -3.0 } else { 3.0 };
    let at = rect.center();
    ui.painter().add(egui::Shape::line(
        vec![
            at + egui::vec2(-way, -6.0),
            at + egui::vec2(way, 0.0),
            at + egui::vec2(-way, 6.0),
        ],
        egui::Stroke::new(1.6, colour),
    ));
    response.on_hover_text(tip).clicked()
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
