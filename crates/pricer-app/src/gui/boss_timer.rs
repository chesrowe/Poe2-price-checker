//! The boss timer: a small hourglass over the game (drag it anywhere) and a
//! key. A press when the boss can first be hurt, another at the kill, and the time is
//! kept. The "Boss times" tab of the Progress window (`shell.rs` draws the
//! window) lists them with the average, which a boss rotation can go by
//! (`rotation.rs`, "Use my boss timer").
//!
//! The game's log can't start or stop the clock; why is in
//! [`pricer_core::boss_times`]. Read once for this whole window, it says
//! where the fight is and when it's over without a kill ([`Teller`]).
//! With "Start and stop by itself" on (off by default), [`watch`] looks for
//! the boss's own health bar on the screen. A press always goes first.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Color32, Rect, RichText, Ui, pos2, vec2};
use pricer_core::boss_times::{
    AVERAGE_OVER, Average, Averages, BossTimes, Dropped, ENOUGH, Kill, Kind, Showing, Timer, shown,
};
use pricer_core::boss_watch::{self, Seen, Watch};

use super::menu::{ButtonUse, Floating};
use super::panel::{BAD, MUTED, PRICE};

/// The hourglass over the game.
pub const BUTTON: Floating = Floating {
    title: "poe2-pricer boss timer",
    id: "boss-timer",
    tip: "Boss timer: click when the boss can first be hurt, and again at the kill (drag to move)",
    tip_news: "",
};

/// The hourglass's own square, in points: as tall as the menu button, so
/// the two sit together.
const SIDE: f32 = 34.0;
/// The time's size beside it.
const TIME_SIZE: f32 = 18.0;
/// Room on each side of the time.
const TIME_PAD: f32 = 8.0;

/// How often a running time is drawn again: its tenths.
const TICK: Duration = Duration::from_millis(100);

/// What the sand takes to run through when there's no average yet.
const SAND_SECONDS: f64 = 10.0;

/// Kills listed until "Show older" is pressed.
const LISTED: usize = 50;

const GOLD: Color32 = Color32::from_rgb(214, 176, 98);
const SAND: Color32 = Color32::from_rgb(240, 212, 140);

/// What the log's reader and the window share.
#[derive(Default)]
struct Known {
    timer: Timer,
    times: BossTimes,
    /// Who is playing, as far as the log has named them.
    playing: Option<String>,
    /// The area's id, and its name once the log gave it.
    place: Option<(String, Option<String>)>,
    /// [`pricer_core::road::Road::moves`] at the last look.
    moves: u64,
    /// The game's window title while the screen may be looked at; none:
    /// "Start and stop by itself" is off, and no picture is taken.
    watching: Option<String>,
    watch: Watch,
    /// The clock that runs was started by [`watch`], not by a press.
    by_itself: bool,
}

impl Known {
    /// A kill `seconds` long, here and now.
    fn kill(&mut self, seconds: f64) {
        let (id, name) = self.place.clone().unwrap_or_default();
        let kill = Kill {
            at: now_unix(),
            seconds,
            kind: Kind::of(&id),
            area: name,
            character: self.playing.clone(),
        };
        tracing::info!(seconds, kind = ?kill.kind, by_itself = self.by_itself, "a boss kill timed");
        self.times.add(kill);
    }
}

/// The log reader's end.
#[derive(Clone)]
pub struct Teller {
    known: Arc<Mutex<Known>>,
    ctx: egui::Context,
    /// Where the times are kept; none on a run that must leave the user's
    /// files alone.
    cache_dir: Option<PathBuf>,
}

impl Teller {
    /// Where the player is now, and whether they `died` since the last
    /// look. A clock running through a death or a change of area was a
    /// fight without a kill, or one whose end went unpressed: either way
    /// its time says nothing.
    pub fn tell(
        &self,
        playing: Option<&str>,
        place: Option<(&str, Option<&str>)>,
        moves: u64,
        died: bool,
    ) {
        let mut k = self.known.lock().unwrap();
        k.playing = playing.map(str::to_owned);
        k.place = place.map(|(id, name)| (id.to_owned(), name.map(str::to_owned)));
        let moved = std::mem::replace(&mut k.moves, moves) != moves;
        if moved || died {
            // The bar seen there is of no fight here.
            k.watch.reset();
        }
        let why = match (died, moved) {
            (true, _) => Dropped::Died,
            (false, true) => Dropped::Left,
            (false, false) => return,
        };
        if k.timer.drop_it(why, Instant::now()) {
            k.by_itself = false;
            self.ctx.request_repaint();
        }
    }

    fn write(&self, times: &BossTimes) {
        let Some(cache_dir) = &self.cache_dir else {
            return;
        };
        if let Err(e) = crate::boss_times::save(cache_dir, times) {
            tracing::warn!(error = format!("{e:#}"), "the boss times couldn't be kept");
        }
    }

    /// The game's window title, when the screen is worth looking at: asked
    /// to, in a map or a pinnacle boss's arena (only they are ever
    /// "completed"), and no clock of the player's own running.
    fn may_look(&self) -> Option<String> {
        let k = self.known.lock().unwrap();
        let (id, _) = k.place.as_ref()?;
        let fights = id.starts_with("Map") || Kind::of(id) == Kind::Pinnacle;
        let by_hand = k.timer.running() && !k.by_itself;
        k.watching.clone().filter(|_| fights && !by_hand)
    }

    /// The boss's bar as looked at `at` ([`boss_watch::life_left`]);
    /// whether the notice is to be looked for now.
    fn saw(&self, at: Instant, life: Option<f64>) -> bool {
        let mut k = self.known.lock().unwrap();
        // Pressed, or turned off, since the picture was taken.
        if k.watching.is_none() || (k.timer.running() && !k.by_itself) {
            return false;
        }
        match k.watch.look(at, life) {
            Some(Seen::Start(start)) => {
                k.timer.forget();
                k.timer.press(start);
                k.by_itself = true;
                self.ctx.request_repaint();
            }
            Some(Seen::Over) if k.by_itself => {
                k.timer.forget();
                k.by_itself = false;
                self.ctx.request_repaint();
            }
            Some(Seen::Over) | None => {}
        }
        k.by_itself && k.watch.wants_notice(at)
    }

    /// "Map Completed" showed at `at`: the fight that just ended was the
    /// map's boss, and counts.
    fn completed(&self, at: Instant) {
        let mut k = self.known.lock().unwrap();
        let died = k.watch.completed(at);
        // The player may have pressed while the words were being read.
        if !k.by_itself {
            return;
        }
        let Some(seconds) = died.and_then(|died| k.timer.finish(died)) else {
            return;
        };
        k.kill(seconds);
        k.by_itself = false;
        self.write(&k.times);
        self.ctx.request_repaint();
    }
}

/// How often the bar is looked at. Each end of a fight is then known to an
/// eighth of a second, and a look is a copy of a strip 60 pixels high.
const LOOK_EVERY: Duration = Duration::from_millis(250);

/// How often it's asked whether to look at all, while not.
const ASK_EVERY: Duration = Duration::from_secs(1);

/// A press this soon after the clock started by itself means its start, not
/// the kill.
const JUST_STARTED: Duration = Duration::from_secs(2);

/// Starts the thread that looks at the screen for the boss's bar and the
/// notice, for as long as the program runs. It takes ordinary pictures of
/// two small parts of the screen ([`crate::recap::screen`]), only with the
/// game in front, and keeps none of them; nothing is read from the game or
/// sent to it.
pub fn watch(tell: Teller) {
    let looks = move || {
        // A slow picture would show in the game; said once, to be found.
        let mut slow = false;
        loop {
            let Some(title) = tell.may_look() else {
                std::thread::sleep(ASK_EVERY);
                continue;
            };
            std::thread::sleep(LOOK_EVERY);
            let game = super::win::foreground().filter(|(_, t)| *t == title);
            let Some(inside) = game.and_then(|(window, _)| super::win::inside_of(window)) else {
                continue;
            };
            let (width, height) = (inside.right - inside.left, inside.bottom - inside.top);
            let picture = |s: boss_watch::Spot| {
                crate::recap::screen(inside.left + s.x, inside.top + s.y, s.width, s.height)
            };
            let at = Instant::now();
            let Some(bar) = picture(boss_watch::bar_spot(width, height)) else {
                continue;
            };
            let took = at.elapsed();
            if took > LOOK_EVERY / 4 && !slow {
                slow = true;
                tracing::warn!(?took, "a look at the boss's bar is slow");
            }
            let life = boss_watch::life_left(bar.width as usize, &bar.rgba);
            tracing::trace!(?life, ?took, "the boss's bar");
            if !tell.saw(at, life) {
                continue;
            }
            let at = Instant::now();
            let notice = picture(boss_watch::notice_spot(width, height));
            if notice.is_some_and(|p| crate::recap::map_completed(&p)) {
                tell.completed(at);
            }
        }
    };
    if let Err(e) = std::thread::Builder::new()
        .name("boss-watch".into())
        .spawn(looks)
    {
        tracing::error!(error = %e, "the boss timer can't start by itself");
    }
}

pub struct BossTimer {
    tell: Teller,
    older: bool,
    /// Its key, as the config has it (empty: none).
    pub key: String,
    /// Why the key isn't in place.
    pub key_problem: Option<String>,
}

impl BossTimer {
    /// `save`: whether to keep the times (not on a run on the user's own
    /// cache that must not write it).
    pub fn new(ctx: &egui::Context, cache_dir: &Path, save: bool) -> BossTimer {
        BossTimer {
            tell: Teller {
                known: Arc::new(Mutex::new(Known {
                    times: crate::boss_times::load(cache_dir),
                    ..Known::default()
                })),
                ctx: ctx.clone(),
                cache_dir: save.then(|| cache_dir.to_owned()),
            },
            older: false,
            key: String::new(),
            key_problem: None,
        }
    }

    pub fn teller(&self) -> Teller {
        self.tell.clone()
    }

    /// The key or the hourglass, pressed at `at`: starts the clock, or
    /// stops it and keeps the kill.
    pub fn press(&mut self, at: Instant) {
        let mut k = self.tell.known.lock().unwrap();
        // The player pressed for the start, as always, and the screen was
        // quicker: that press must not end the fight it meant to begin.
        if k.by_itself
            && matches!(k.timer.showing(at), Showing::Running(s) if s < JUST_STARTED.as_secs_f64())
        {
            return;
        }
        let ended = k.timer.press(at);
        // The player's from here on, whoever started it: this boss isn't
        // to be timed a second time by itself.
        k.by_itself = false;
        k.watch.skip(at);
        let Some(seconds) = ended else {
            return;
        };
        k.kill(seconds);
        self.tell.write(&k.times);
    }

    /// Whether to start and stop by itself, by the screen: the game's
    /// window title if so.
    pub fn watch_for(&mut self, game: Option<&str>) {
        let mut k = self.tell.known.lock().unwrap();
        if k.watching.as_deref() == game {
            return;
        }
        k.watching = game.map(str::to_owned);
        k.watch.reset();
        if game.is_none() && k.by_itself {
            k.timer.forget();
            k.by_itself = false;
        }
    }

    /// A right click: this fight doesn't count.
    pub fn cancel(&mut self) {
        let mut k = self.tell.known.lock().unwrap();
        let now = Instant::now();
        if k.timer.drop_it(Dropped::Cancelled, now) {
            k.by_itself = false;
            k.watch.skip(now);
        }
    }

    /// The averages of the character playing.
    pub fn averages(&self) -> Averages {
        let k = self.tell.known.lock().unwrap();
        k.times.averages(k.playing.as_deref())
    }

    fn showing(&self) -> Showing {
        self.tell
            .known
            .lock()
            .unwrap()
            .timer
            .showing(Instant::now())
    }

    /// The clock runs, or has just stopped.
    pub fn showing_something(&self) -> bool {
        self.showing() != Showing::Idle
    }

    /// Called every frame: a clock that runs is drawn again for its tenths,
    /// and one just stopped goes from the screen in its time.
    pub fn tick(&self, ctx: &egui::Context) {
        match self.showing() {
            Showing::Idle => {}
            Showing::Running(_) => ctx.request_repaint_after(TICK),
            Showing::Done(_) | Showing::Dropped(_) => ctx.request_repaint_after(TICK * 5),
        }
    }

    pub fn state(&self) -> serde_json::Value {
        let showing = self.showing();
        let k = self.tell.known.lock().unwrap();
        serde_json::json!({
            "showing": showing,
            "place": k.place,
            "playing": k.playing,
            "kills": k.times.kills,
            "averages": k.times.averages(k.playing.as_deref()),
            "by_itself": k.watching.is_some(),
            "key_problem": self.key_problem,
        })
    }

    /// The hourglass in its own window over the game, at `at` (unscaled
    /// points).
    pub fn floating(&self, ctx: &egui::Context, at: (i32, i32)) -> ButtonUse {
        let showing = self.showing();
        let sand = sand(&showing, &self.averages());
        let size = [SIDE + time_width(ctx, &showing), SIDE];
        let tip = match showing {
            Showing::Running(_) => "Click at the kill. Right-click: don't count this fight.",
            _ => BUTTON.tip,
        };
        super::menu::floating(ctx, &BUTTON, at, size, tip, |ui, rect, response| {
            paint(ui, rect, response.hovered(), &showing, sand);
        })
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// How far the sand has run, 0 to 1: through when the fight has lasted the
/// player's average.
fn sand(showing: &Showing, averages: &Averages) -> f32 {
    match showing {
        Showing::Running(s) => {
            let whole = averages.map.map_or(SAND_SECONDS, |a| a.seconds.max(1.0));
            (s / whole).clamp(0.0, 1.0) as f32
        }
        Showing::Done(_) => 1.0,
        Showing::Idle | Showing::Dropped(_) => 0.0,
    }
}

/// The words beside the hourglass, and their colour.
fn words(showing: &Showing) -> Option<(String, Color32)> {
    match showing {
        Showing::Idle => None,
        Showing::Running(s) => Some((shown(*s), Color32::WHITE)),
        Showing::Done(s) => Some((shown(*s), PRICE)),
        Showing::Dropped(why) => Some((why.words().to_owned(), MUTED)),
    }
}

fn time_font(ctx: &egui::Context) -> egui::FontId {
    if super::look::current(ctx).is_some() {
        egui::FontId::new(TIME_SIZE, super::look::small_caps())
    } else {
        egui::FontId::proportional(TIME_SIZE)
    }
}

/// How wide the time beside the hourglass is, its padding included. A
/// running time is measured as its widest, not as it is: the window would
/// change its size with every digit.
fn time_width(ctx: &egui::Context, showing: &Showing) -> f32 {
    let Some((mut text, _)) = words(showing) else {
        return 0.0;
    };
    if let Showing::Running(s) | Showing::Done(s) = showing {
        text = if *s < 59.95 { "00.0 s" } else { "00:00.0" }.to_owned();
    }
    let font = time_font(ctx);
    let width = ctx.fonts_mut(|f| f.layout_no_wrap(text, font, Color32::PLACEHOLDER).size().x);
    (width + 2.0 * TIME_PAD).ceil()
}

/// The button: the hourglass in the game's gold-cornered slot (a plain
/// gold-edged one without the game's art), and the time on a dark plate.
fn paint(ui: &Ui, rect: Rect, lit: bool, showing: &Showing, sand: f32) {
    let painter = ui.painter();
    let square = Rect::from_min_size(rect.min, vec2(SIDE, SIDE));
    if let Some((text, colour)) = words(showing) {
        let plate = Rect::from_min_max(pos2(square.right() - 2.0, rect.top() + 3.0), {
            pos2(rect.right(), rect.bottom() - 3.0)
        });
        painter.rect(
            plate,
            2.0,
            Color32::from_rgb(16, 15, 18),
            egui::Stroke::new(1.0, Color32::from_rgb(120, 96, 50)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            plate.center(),
            egui::Align2::CENTER_CENTER,
            text,
            time_font(ui.ctx()),
            colour,
        );
    }
    if !super::look::paint_slot(ui, square) {
        painter.rect(
            square.shrink(1.0),
            4.0,
            Color32::from_rgb(22, 22, 27),
            egui::Stroke::new(1.5, Color32::from_rgb(120, 96, 50)),
            egui::StrokeKind::Inside,
        );
    }
    if lit {
        painter.rect_filled(square.shrink(3.0), 0.0, Color32::from_white_alpha(18));
    }
    hourglass(painter, square.shrink(SIDE * 0.2), sand);
}

/// The hourglass in `rect`, its sand `ran` of the way through (0 to 1).
///
/// Drawn rather than taken from the game: the game's own hourglass (its
/// revive timer's) is dark grey and nearly gone at this size (looked at on
/// 2026-12-26).
fn hourglass(painter: &egui::Painter, rect: Rect, ran: f32) {
    let (cx, cy) = (rect.center().x, rect.center().y);
    // The glass: two cones meeting at a neck, between two caps.
    let half = rect.width() * 0.36;
    let neck = rect.width() * 0.05;
    let (top, bottom) = (rect.top() + 2.0, rect.bottom() - 2.0);
    let tall = cy - top;
    // How far out the glass is at `up` of the way from the neck to a cap.
    let out = |up: f32| neck + (half - neck) * up;
    let quad = |a: (f32, f32), b: (f32, f32), colour| {
        egui::Shape::convex_polygon(
            vec![
                pos2(cx - a.1, a.0),
                pos2(cx + a.1, a.0),
                pos2(cx + b.1, b.0),
                pos2(cx - b.1, b.0),
            ],
            colour,
            egui::Stroke::NONE,
        )
    };
    let glass = Color32::from_rgba_unmultiplied(150, 170, 190, 40);
    painter.add(quad((top, half), (cy, neck), glass));
    painter.add(quad((cy, neck), (bottom, half), glass));
    // The sand left above sinks towards the neck; what fell piles up below.
    let left = (1.0 - ran).clamp(0.0, 1.0) * 0.8;
    if left > 0.02 {
        painter.add(quad((cy - tall * left, out(left)), (cy, neck), SAND));
    }
    let pile = ran.clamp(0.0, 1.0) * 0.7;
    if pile > 0.02 {
        let up = 1.0 - pile;
        painter.add(quad((cy + tall * up, out(up) * 0.7), (bottom, half), SAND));
    }
    if ran > 0.0 && ran < 1.0 {
        painter.vline(cx, cy..=bottom, egui::Stroke::new(1.0, SAND));
    }
    let edge = egui::Stroke::new(1.4, GOLD);
    for side in [-1.0, 1.0] {
        painter.add(egui::Shape::line(
            vec![
                pos2(cx + side * half, top),
                pos2(cx + side * neck, cy),
                pos2(cx + side * half, bottom),
            ],
            edge,
        ));
    }
    for y in [top, bottom] {
        let cap = Rect::from_center_size(pos2(cx, y), vec2(rect.width() * 0.92, 3.0));
        painter.rect_filled(cap, 1.0, GOLD);
    }
}

/// The tab's contents, the list at most `height` tall.
pub fn contents(ui: &mut Ui, b: &mut BossTimer, height: f32) {
    clock(ui, b);
    super::look::separator(ui);
    let known = Arc::clone(&b.tell.known);
    let mut k = known.lock().unwrap();
    let playing = k.playing.clone();
    if k.times.of(playing.as_deref()).next().is_none() {
        ui.add(egui::Label::new("No kills timed yet.").wrap());
        return;
    }
    let averages = k.times.averages(playing.as_deref());
    average_line(ui, "Map bosses", averages.map);
    average_line(ui, "Pinnacle bosses", averages.pinnacle);
    ui.add(
        egui::Label::new(
            RichText::new(
                "To work out your damage over your own average, tick \"Use my boss timer\" under The fight in the Skill rotation window.",
            )
            .small()
            .color(MUTED),
        )
        .wrap(),
    );
    super::look::separator(ui);
    let changed = egui::ScrollArea::vertical()
        .id_salt("boss times")
        .max_height(height)
        .show(ui, |ui| {
            list(ui, &k.times, playing.as_deref(), &mut b.older)
        })
        .inner;
    match changed {
        None => return,
        Some(Change::Remove(at)) => {
            k.times.kills.remove(at);
        }
        Some(Change::Kind(at)) => {
            let kill = &mut k.times.kills[at];
            kill.kind = kill.kind.other();
        }
    }
    b.tell.write(&k.times);
}

/// The hourglass itself in the tab, and what it takes to use it: it works
/// here too, with the one over the game turned off.
fn clock(ui: &mut Ui, b: &mut BossTimer) {
    ui.horizontal(|ui| {
        let showing = b.showing();
        let averages = b.averages();
        let size = vec2(SIDE + time_width(ui.ctx(), &showing), SIDE);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        let running = matches!(showing, Showing::Running(_));
        // Named as what a click does, for screen readers and the harness.
        let name = if running { "Stop: boss dead" } else { "Start boss timer" };
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        paint(
            ui,
            rect,
            response.hovered(),
            &showing,
            sand(&showing, &averages),
        );
        if response.clicked() {
            b.press(Instant::now());
        }
        if response.secondary_clicked() {
            b.cancel();
        }
        let how = match (running, b.key.is_empty()) {
            (true, _) => "Click at the kill. Right-click: don't count this fight.".to_owned(),
            (false, false) => format!(
                "Press {} or click the hourglass when the boss can first be hurt, and again at the kill.",
                b.key
            ),
            (false, true) => "Click the hourglass when the boss can first be hurt, and again at the kill. Settings can give it a key.".to_owned(),
        };
        ui.add(egui::Label::new(RichText::new(how).color(MUTED)).wrap());
    });
    if let Some(problem) = &b.key_problem {
        let text = format!("{problem}. Pick another in Settings.");
        ui.add(egui::Label::new(RichText::new(text).color(BAD)).wrap());
    }
}

/// `Map bosses: 9.4 s on average`, and what it's over.
fn average_line(ui: &mut Ui, what: &str, average: Option<Average>) {
    let Some(a) = average else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("{what}:"));
        ui.label(
            RichText::new(format!("{} on average", shown(a.seconds)))
                .strong()
                .size(16.0)
                .color(PRICE),
        );
        let over = match a.kills {
            1 => "1 kill".to_owned(),
            n if n == AVERAGE_OVER => format!("your last {n} kills"),
            n => format!("{n} kills"),
        };
        let mut text = over;
        if a.kills > 1 {
            text.push_str(&format!(
                ", {} to {}",
                shown(a.fastest),
                shown(a.slowest)
            ));
        }
        ui.label(RichText::new(format!("({text})")).color(MUTED))
            .on_hover_text(format!(
                "Over your last {AVERAGE_OVER} kills at most, so it follows your build as it grows. A rotation can use it from {ENOUGH} kills on."
            ));
    });
}

/// What was clicked in the list: the kill's place in [`BossTimes::kills`].
enum Change {
    Remove(usize),
    Kind(usize),
}

fn list(
    ui: &mut Ui,
    times: &BossTimes,
    character: Option<&str>,
    older: &mut bool,
) -> Option<Change> {
    let mut change = None;
    let now = now_unix();
    let all = times.of(character).count();
    let listed = if *older { all } else { LISTED };
    egui::Grid::new("boss kills")
        .num_columns(5)
        .striped(true)
        .show(ui, |ui| {
            for (at, kill) in times.of(character).take(listed) {
                ui.label(RichText::new(shown(kill.seconds)).strong().color(PRICE));
                ui.label(kill.area.as_deref().unwrap_or("Unknown area"));
                let (kind, tip) = match kill.kind {
                    Kind::Map => ("Map boss", "Click to count it with your pinnacle bosses"),
                    Kind::Pinnacle => ("Pinnacle", "Click to count it with your map bosses"),
                };
                if ui.small_button(kind).on_hover_text(tip).clicked() {
                    change = Some(Change::Kind(at));
                }
                let ago = pricer_core::history::ago(now.saturating_sub(kill.at));
                ui.label(RichText::new(ago).small().color(MUTED));
                if ui
                    .small_button("Remove")
                    .on_hover_text("Forget this time (a press too early or too late)")
                    .clicked()
                {
                    change = Some(Change::Remove(at));
                }
                ui.end_row();
            }
        });
    if all > listed && ui.button("Show older").clicked() {
        *older = true;
    }
    change
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timer(dir: &Path) -> BossTimer {
        BossTimer::new(&egui::Context::default(), dir, true)
    }

    #[test]
    fn a_kill_has_its_place_and_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = timer(dir.path());
        let t0 = Instant::now();
        b.teller().tell(
            Some("Hero"),
            Some(("MapUberBoss_Monolith", Some("The Burning Monolith"))),
            1,
            false,
        );
        b.press(t0);
        b.press(t0 + Duration::from_secs(42));
        let kept = crate::boss_times::load(dir.path());
        let kill = &kept.kills[0];
        assert_eq!((kill.seconds, kill.kind), (42.0, Kind::Pinnacle));
        assert_eq!(kill.area.as_deref(), Some("The Burning Monolith"));
        assert_eq!(kill.character.as_deref(), Some("Hero"));
        assert_eq!(b.averages().pinnacle.unwrap().kills, 1);
        // Somebody else playing: not their average.
        b.teller().tell(Some("Alt"), None, 1, false);
        assert_eq!(b.averages(), Averages::default());
    }

    #[test]
    fn a_death_or_another_area_ends_the_fight_uncounted() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = timer(dir.path());
        let place = Some(("MapOasis", None));
        let tell = b.teller();
        tell.tell(Some("Hero"), place, 1, false);
        let long_ago = Instant::now() - Duration::from_secs(20);
        b.press(long_ago);
        tell.tell(Some("Hero"), place, 1, false);
        assert!(matches!(b.showing(), Showing::Running(_)));
        // The same map gone back into: a move, though the place is the same.
        tell.tell(Some("Hero"), place, 2, false);
        assert_eq!(b.showing(), Showing::Dropped(Dropped::Left));
        b.press(long_ago);
        tell.tell(Some("Hero"), place, 2, true);
        assert_eq!(b.showing(), Showing::Dropped(Dropped::Died));
        assert!(crate::boss_times::load(dir.path()).kills.is_empty());
    }

    fn at(from: Instant, seconds: f64) -> Instant {
        from + Duration::from_secs_f64(seconds)
    }

    /// A timer in a map, watching, and a bar seen full at the time given.
    fn watching(dir: &Path) -> (BossTimer, Instant) {
        let mut b = timer(dir);
        b.watch_for(Some("Path of Exile 2"));
        b.teller()
            .tell(Some("Hero"), Some(("MapOasis", Some("Oasis"))), 1, false);
        // In the past, so nothing here is timed in the future.
        let t0 = Instant::now() - Duration::from_secs(60);
        assert!(!b.teller().saw(t0, Some(1.0)));
        (b, t0)
    }

    #[test]
    fn a_fight_seen_on_the_screen_counts_once_the_map_is_completed() {
        let dir = tempfile::tempdir().unwrap();
        let (b, t0) = watching(dir.path());
        let tell = b.teller();
        assert!(!tell.saw(at(t0, 0.5), Some(0.9)));
        assert!(matches!(b.showing(), Showing::Running(_)));
        assert!(!tell.saw(at(t0, 8.0), Some(0.1)));
        assert!(tell.saw(at(t0, 8.5), None), "now look for the notice");
        assert!(crate::boss_times::load(dir.path()).kills.is_empty());
        tell.completed(at(t0, 9.0));
        let kept = crate::boss_times::load(dir.path());
        // From 0.25 s (between two looks) to 8.25 s.
        assert_eq!((kept.kills.len(), kept.kills[0].seconds), (1, 8.0));
        assert_eq!(kept.kills[0].area.as_deref(), Some("Oasis"));
    }

    #[test]
    fn another_unique_is_dropped_without_a_word() {
        let dir = tempfile::tempdir().unwrap();
        let (b, t0) = watching(dir.path());
        let tell = b.teller();
        tell.saw(at(t0, 0.5), Some(0.9));
        tell.saw(at(t0, 1.0), None);
        tell.saw(at(t0, 40.0), None);
        assert_eq!(b.showing(), Showing::Idle);
        tell.completed(at(t0, 40.5));
        assert!(crate::boss_times::load(dir.path()).kills.is_empty());
    }

    /// A press goes before what's seen, and the kill isn't counted twice.
    #[test]
    fn a_press_takes_the_clock_over() {
        let dir = tempfile::tempdir().unwrap();
        let (mut b, t0) = watching(dir.path());
        let tell = b.teller();
        tell.saw(at(t0, 0.5), Some(0.9));
        // The habit of pressing at the start: it runs already.
        b.press(at(t0, 1.5));
        assert!(matches!(b.showing(), Showing::Running(_)));
        b.press(at(t0, 7.25));
        assert!(!tell.saw(at(t0, 7.5), Some(0.1)), "its bar is still up");
        assert!(!tell.saw(at(t0, 8.0), None));
        tell.completed(at(t0, 8.5));
        let kills = crate::boss_times::load(dir.path()).kills;
        assert_eq!((kills.len(), kills[0].seconds), (1, 7.0));
        // Started by hand: not looked at until it's stopped.
        b.press(at(t0, 20.0));
        assert_eq!(tell.may_look(), None);
        assert!(!tell.saw(at(t0, 21.0), None));
        assert!(matches!(b.showing(), Showing::Running(_)));
    }

    #[test]
    fn the_screen_is_looked_at_only_when_asked_and_in_a_map() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = timer(dir.path());
        let tell = b.teller();
        tell.tell(None, Some(("MapOasis", None)), 1, false);
        assert_eq!(tell.may_look(), None, "off unless turned on");
        b.watch_for(Some("Path of Exile 2"));
        assert_eq!(tell.may_look().as_deref(), Some("Path of Exile 2"));
        tell.tell(None, Some(("HideoutFelled", None)), 2, false);
        assert_eq!(tell.may_look(), None);
        tell.tell(None, Some(("Abyss_Pinnacle", None)), 3, false);
        assert!(tell.may_look().is_some());
        // Turned off in a fight: its clock goes too.
        let t0 = Instant::now() - Duration::from_secs(10);
        tell.saw(t0, Some(1.0));
        tell.saw(at(t0, 0.5), Some(0.9));
        b.watch_for(None);
        assert_eq!(b.showing(), Showing::Idle);
    }

    #[test]
    fn the_sand_runs_out_at_the_average() {
        let averages = Averages {
            map: Some(Average {
                seconds: 8.0,
                kills: 5,
                fastest: 7.0,
                slowest: 9.0,
            }),
            pinnacle: None,
        };
        assert_eq!(sand(&Showing::Running(4.0), &averages), 0.5);
        assert_eq!(sand(&Showing::Running(30.0), &averages), 1.0);
        assert_eq!(sand(&Showing::Running(5.0), &Averages::default()), 0.5);
        assert_eq!(sand(&Showing::Idle, &averages), 0.0);
    }

    #[test]
    fn the_time_keeps_its_width_as_it_runs() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ctx| {
            let at = |s| time_width(ctx, &Showing::Running(s));
            assert_eq!(at(1.1), at(48.8));
            assert!(at(61.0) >= at(9.0));
            assert_eq!(time_width(ctx, &Showing::Idle), 0.0);
        });
        // egui panics when a frame's textures are dropped unlooked at.
        output.textures_delta.clear();
    }
}
