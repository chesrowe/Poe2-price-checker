//! "Market at a glance": a small "Market" button that stays on screen (drag
//! it anywhere), and the window it opens: the rates between divine, exalted
//! and chaos, and a tab for each poe.ninja exchange category, dearest first.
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
use pricer_core::history::{History, ago};
use pricer_core::market::{KeyRates, TABS, Tab};
use pricer_core::price::{Money, age_text};
use pricer_net::pricer::MarketQuote;

use super::panel::{BAD, MUTED, PRICE, RISING, chart, money};
use super::textures::Icons;

/// The width of a recent check's name.
const TITLE_WIDTH: f32 = 190.0;

/// The Recent checks tab's index (after the poe.ninja tabs).
pub const RECENT: usize = TABS.len();

/// What the Recent tab was used for.
pub enum RecentUse {
    /// Price this item text again.
    CheckAgain(String),
    /// Forget every recent check.
    Clear,
}

/// The button window's title, to find it (its style is set by hand).
pub const BUTTON_TITLE: &str = "poe2-pricer market button";
const BUTTON_SIZE: [f32; 2] = [92.0, 30.0];
/// A tab's answer is asked for again once this old.
const STALE: Duration = Duration::from_secs(3600);
const ICON: f32 = 22.0;

/// A tab's board, as far as it got.
pub enum Loaded {
    Asking,
    Got {
        quote: Box<MarketQuote>,
        at: Instant,
    },
    Failed(String),
}

pub struct Market {
    /// The window is up.
    pub open: bool,
    /// The tab shown: an index into [`TABS`], or [`RECENT`].
    pub tab: usize,
    /// The recent checks, for the Recent tab.
    pub history: History,
    /// Only rows whose name holds this.
    pub filter: String,
    pub boards: HashMap<&'static str, Loaded>,
    /// The button being dragged.
    pub drag: Drag,
}

impl Market {
    pub fn new() -> Self {
        Self {
            open: false,
            tab: 0,
            history: History::default(),
            filter: String::new(),
            boards: HashMap::new(),
            drag: Drag::default(),
        }
    }

    /// The worker's answer for a tab.
    pub fn answered(&mut self, tab: &'static Tab, result: Result<Box<MarketQuote>, String>) {
        let loaded = match result {
            Ok(quote) => Loaded::Got {
                quote,
                at: Instant::now(),
            },
            Err(e) => Loaded::Failed(e),
        };
        self.boards.insert(tab.kind, loaded);
    }

    /// The tab to fetch now, if the one shown has no answer or a stale one
    /// (marked as asked for).
    pub fn wanted(&mut self) -> Option<&'static Tab> {
        if !self.open {
            return None;
        }
        let tab = TABS.get(self.tab)?;
        let due = match self.boards.get(tab.kind) {
            None => true,
            Some(Loaded::Got { at, .. }) => at.elapsed() > STALE,
            Some(Loaded::Asking | Loaded::Failed(_)) => false,
        };
        due.then(|| {
            self.boards.insert(tab.kind, Loaded::Asking);
            tab
        })
    }

    /// The rates between the main currencies, from any tab's answer.
    fn key_rates(&self) -> Option<KeyRates> {
        self.boards.values().find_map(|l| match l {
            Loaded::Got { quote, .. } => quote.key_rates,
            _ => None,
        })
    }

    /// Whether the shown tab has its answer (or failed): for `preview`.
    pub fn settled(&self) -> bool {
        let Some(tab) = TABS.get(self.tab) else {
            return true;
        };
        matches!(
            self.boards.get(tab.kind),
            Some(Loaded::Got { .. } | Loaded::Failed(_))
        )
    }
}

/// What the button was used for this frame.
#[derive(Default)]
pub struct ButtonUse {
    pub clicked: bool,
    /// A drag began (the window manager moves it from here).
    pub drag_started: bool,
    /// Where the button's window is now (points).
    pub at: Option<(i32, i32)>,
}

/// How long a dragged button must stay put before its place is saved.
const SETTLED: Duration = Duration::from_millis(700);
/// A drag that hasn't moved the button by then is let go.
const DRAG_GIVE_UP: Duration = Duration::from_secs(10);

/// Follows a drag of the button until it stops, then says where it ended:
/// one save a drag, and none for a window that merely sits a little off
/// its configured place.
#[derive(Default)]
pub struct Drag {
    /// Where the button was last seen and since when, while a drag is on.
    seen: Option<((i32, i32), Instant)>,
    started: Option<Instant>,
}

impl Drag {
    /// Feeds one frame; returns the place to save once a drag has settled
    /// somewhere new.
    pub fn step(
        &mut self,
        used: &ButtonUse,
        saved: (i32, i32),
        now: Instant,
    ) -> Option<(i32, i32)> {
        if used.drag_started {
            self.started = Some(now);
            self.seen = used.at.map(|at| (at, now));
            return None;
        }
        let started = self.started?;
        let at = used.at?;
        match self.seen {
            Some((seen, since)) if seen == at => {
                if at != saved && now.duration_since(since) >= SETTLED {
                    *self = Self::default();
                    return Some(at);
                }
                if now.duration_since(started) >= DRAG_GIVE_UP {
                    *self = Self::default();
                }
            }
            _ => self.seen = Some((at, now)),
        }
        None
    }

    /// A drag is being followed (keep drawing frames to see it settle).
    pub fn active(&self) -> bool {
        self.started.is_some()
    }
}

/// The "Market" button: its own small always-on-top window at `at`. A click
/// opens or closes the market; a drag moves it.
pub fn button(ctx: &egui::Context, at: (i32, i32), open: bool) -> ButtonUse {
    let builder = egui::ViewportBuilder::default()
        .with_title(BUTTON_TITLE)
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        .with_active(false)
        .with_resizable(false)
        .with_inner_size(BUTTON_SIZE)
        .with_position([at.0 as f32, at.1 as f32]);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("market-button"),
        builder,
        |ui, _class| {
            let mut used = ButtonUse::default();
            let ctx = ui.ctx().clone();
            egui::CentralPanel::default()
                .frame(egui::Frame::new())
                .show(ui, |ui| {
                    let rect = ui.max_rect().shrink(1.0);
                    let response = ui
                        .interact(
                            rect,
                            ui.scope_id().with("market"),
                            egui::Sense::click_and_drag(),
                        )
                        .on_hover_text("Market at a glance (drag to move)");
                    let fill = if open || response.hovered() {
                        Color32::from_rgb(44, 38, 26)
                    } else {
                        Color32::from_rgb(22, 22, 27)
                    };
                    ui.painter().rect(
                        rect,
                        6.0,
                        fill,
                        egui::Stroke::new(1.0, Color32::from_rgb(120, 96, 50)),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "Market",
                        egui::FontId::proportional(14.0),
                        PRICE,
                    );
                    if response.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        used.drag_started = true;
                    }
                    used.clicked = response.clicked();
                });
            used.at = ctx
                .input(|i| i.viewport().outer_rect)
                .map(|r| (r.min.x.round() as i32, r.min.y.round() as i32));
            used
        },
    )
}

/// The market window, when open. Closing it sets `m.open` false.
pub fn window(ctx: &egui::Context, m: &mut Market, icons: &mut Icons) -> Option<RecentUse> {
    let builder = egui::ViewportBuilder::default()
        .with_title("Market at a glance")
        .with_always_on_top()
        .with_inner_size([540.0, 620.0])
        .with_min_inner_size([360.0, 300.0]);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("market"),
        builder,
        |ui, _class| {
            if ui.ctx().input(|i| i.viewport().close_requested()) {
                m.open = false;
                return None;
            }
            egui::CentralPanel::default()
                .show(ui, |ui| contents(ui, m, icons, f32::INFINITY))
                .inner
        },
    )
}

/// The market's contents: in its window, or in the panel for `preview`.
/// The list is at most `height` tall (it fills its window otherwise).
pub fn contents(ui: &mut Ui, m: &mut Market, icons: &mut Icons, height: f32) -> Option<RecentUse> {
    if let Some(k) = m.key_rates() {
        key_rates(ui, icons, &k);
        ui.add_space(4.0);
    }
    ui.horizontal_wrapped(|ui| {
        for (i, tab) in TABS.iter().enumerate() {
            if ui.selectable_label(m.tab == i, tab.label).clicked() {
                m.tab = i;
            }
        }
        if ui
            .selectable_label(m.tab == RECENT, "Recent checks")
            .clicked()
        {
            m.tab = RECENT;
        }
    });
    ui.add(
        egui::TextEdit::singleline(&mut m.filter)
            .hint_text("Filter by name")
            .desired_width(f32::INFINITY),
    );
    ui.separator();
    let Some(tab) = TABS.get(m.tab) else {
        let filter = m.filter.to_lowercase();
        return recent(ui, &m.history, &filter, height);
    };
    match m.boards.get(tab.kind) {
        None | Some(Loaded::Asking) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("Asking poe.ninja for {}...", tab.label));
            });
        }
        Some(Loaded::Failed(e)) => {
            ui.label(RichText::new(e).color(BAD));
            if ui.button("Try again").clicked() {
                m.boards.remove(tab.kind);
            }
        }
        Some(Loaded::Got { quote, .. }) => {
            let filter = m.filter.to_lowercase();
            board(ui, quote, &filter, icons, height);
        }
    }
    None
}

/// The Recent checks tab: newest first, each with when, what and the price
/// found, and a button to check it again.
fn recent(ui: &mut Ui, history: &History, filter: &str, height: f32) -> Option<RecentUse> {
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
            egui::Grid::new("recent")
                .num_columns(4)
                .min_col_width(0.0)
                .spacing([10.0, 6.0])
                .striped(true)
                .show(ui, |ui| {
                    for e in &history.entries {
                        if !filter.is_empty() && !e.title.to_lowercase().contains(filter) {
                            continue;
                        }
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
                            used = Some(RecentUse::CheckAgain(e.text.clone()));
                        }
                        ui.end_row();
                    }
                });
        });
    ui.add_space(4.0);
    if ui
        .small_button("Clear")
        .on_hover_text("Forget the recent checks")
        .clicked()
    {
        used = Some(RecentUse::Clear);
    }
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

fn board(ui: &mut Ui, quote: &MarketQuote, filter: &str, icons: &mut Icons, height: f32) {
    ui.label(
        RichText::new(format!(
            "poe.ninja, {}, {} · price of one · 7 days",
            quote.league,
            match age_text(quote.age).as_str() {
                "now" => "just fetched".to_owned(),
                a => format!("{a} old"),
            }
        ))
        .small()
        .color(MUTED),
    );
    let rows: Vec<_> = quote
        .board
        .rows
        .iter()
        .filter(|r| filter.is_empty() || r.name.to_lowercase().contains(filter))
        .collect();
    if rows.is_empty() {
        ui.label(RichText::new("Nothing here.").color(MUTED));
        return;
    }
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, height.is_finite()])
        .show(ui, |ui| {
            egui::Grid::new("market")
                .min_col_width(0.0)
                .num_columns(5)
                .spacing([8.0, 4.0])
                .striped(true)
                .show(ui, |ui| {
                    for r in rows {
                        match icons.get(ui.ctx(), &r.id) {
                            Some(icon) => {
                                ui.add(
                                    egui::Image::new(&icon)
                                        .fit_to_exact_size(egui::vec2(ICON, ICON)),
                                );
                            }
                            None => {
                                ui.allocate_exact_size(
                                    egui::vec2(ICON, ICON),
                                    egui::Sense::hover(),
                                );
                            }
                        }
                        ui.label(&r.name);
                        if r.thin {
                            money(ui, icons, &r.price, MUTED, None).on_hover_text(
                                "Rarely traded lately on poe.ninja: the price may be off",
                            );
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
                        ui.label(RichText::new(text).small().color(color));
                        match &r.sparkline {
                            Some(trend) => chart(ui, trend, egui::vec2(48.0, 14.0), color),
                            None => {
                                ui.label("");
                            }
                        }
                        ui.end_row();
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(at: (i32, i32)) -> ButtonUse {
        ButtonUse {
            at: Some(at),
            ..Default::default()
        }
    }

    #[test]
    fn a_drag_is_saved_once_where_it_settles() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let saved = (16, 240);
        let mut drag = Drag::default();
        let start = ButtonUse {
            drag_started: true,
            at: Some(saved),
            ..Default::default()
        };
        assert_eq!(drag.step(&start, saved, ms(0)), None);
        assert_eq!(drag.step(&frame((100, 300)), saved, ms(100)), None);
        assert_eq!(drag.step(&frame((400, 500)), saved, ms(200)), None);
        assert_eq!(
            drag.step(&frame((400, 500)), saved, ms(500)),
            None,
            "not settled yet"
        );
        assert_eq!(
            drag.step(&frame((400, 500)), saved, ms(950)),
            Some((400, 500))
        );
        assert!(!drag.active());
        assert_eq!(
            drag.step(&frame((400, 500)), saved, ms(5000)),
            None,
            "once a drag"
        );
    }

    #[test]
    fn a_window_sitting_off_its_place_is_not_saved_without_a_drag() {
        let t0 = Instant::now();
        let mut drag = Drag::default();
        for n in 0..50 {
            let now = t0 + Duration::from_millis(n * 100);
            assert_eq!(drag.step(&frame((17, 241)), (16, 240), now), None);
        }
    }

    #[test]
    fn a_drag_that_ends_where_it_began_saves_nothing_and_is_let_go() {
        let t0 = Instant::now();
        let saved = (16, 240);
        let mut drag = Drag::default();
        let start = ButtonUse {
            drag_started: true,
            at: Some(saved),
            ..Default::default()
        };
        drag.step(&start, saved, t0);
        for n in 1..=110 {
            let now = t0 + Duration::from_millis(n * 100);
            assert_eq!(drag.step(&frame(saved), saved, now), None);
        }
        assert!(!drag.active());
    }
}
