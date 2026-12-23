//! The Skills window: Path of Building's Skills tab for the character
//! being played. PoB (in the `pob-calc` helper) lists the build's socket
//! groups and their gems (`pricer_core::pob_skills`); a change made here
//! (a gem added, taken out, levelled, turned off; a group labelled, turned
//! off, put on a weapon set or off it, counted in Full DPS, added, removed)
//! is made by PoB as its own tab
//! makes it, and kept as the build's plan until saved or dropped, so every
//! PoB number in the app shows what it would do first.
//!
//! The support gems for a group's skill ([`super::gems`]) used to sit
//! beside the groups; they're the build optimizer's "Support gems" tab
//! now (Ches, 2026-12-18), so this window is the groups alone. "Compare
//! supports" on the group shown opens that tab on its skill.
//!
//! The window asks; the app does: [`Skills::take_asks`] are the helper's
//! jobs, [`Skills::take_edits`] the plan's changes, and the answers come
//! back through [`Skills::answered`] and [`Skills::edit_answered`].

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::pob::Change;
use pricer_core::pob_skills::{SkillGem, SkillGroup, SkillsInfo};
use serde_json::{Value, json};

use super::panel::{BAD, MUTED};
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Skills";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const SKILLS: u64 = 1 << 55;

/// How many gems a search lists.
const FOUND: usize = 8;

pub struct Skills {
    pub open: bool,
    info: Option<Result<SkillsInfo, String>>,
    asking: Option<u64>,
    next: u64,
    asks: Vec<(u64, TraderAsk)>,
    /// The plan's changes (and its Save, Drop, Undo, Redo), for the app to send.
    edits: Vec<TraderAsk>,
    /// Sent and not yet answered.
    pub editing: usize,
    /// The last change PoB refused.
    pub failed: Option<String>,
    pub problem: Option<String>,
    stale: bool,
    skill: Option<String>,
    pub picked_skill: Option<String>,
    pub whose: Option<String>,
    pub mismatch: Option<String>,
    /// The group shown (from 0), and whether one was clicked (until
    /// then, the main skill's).
    selected: usize,
    picked: bool,
    /// The groups opened (as last seen), and whether each was open as
    /// last drawn (for the harness).
    opened: std::collections::HashSet<usize>,
    opened_once: bool,
    /// Whether the rows were drawn in the game's skill menu art.
    row_art: bool,
    shown_open: Vec<bool>,
    /// The gem search boxes (a gem for the group shown, a new group's
    /// first gem), and the label being typed.
    find: String,
    find_new: String,
    label: Option<(usize, String)>,
    /// A text box has the keyboard (the window takes it from the game
    /// while one is typed in), and whether it was given it.
    pub typing: bool,
    pub keyboard: bool,
    /// "Compare supports" was clicked on this group (from 1): for the app,
    /// which opens the build optimizer's Support gems tab on it.
    compare: Option<u32>,
}

impl Skills {
    pub fn new() -> Skills {
        Skills {
            open: false,
            info: None,
            asking: None,
            next: 0,
            asks: Vec::new(),
            edits: Vec::new(),
            editing: 0,
            failed: None,
            problem: None,
            stale: false,
            skill: None,
            picked_skill: None,
            whose: None,
            mismatch: None,
            selected: 0,
            picked: false,
            opened: std::collections::HashSet::new(),
            opened_once: false,
            row_art: false,
            shown_open: Vec::new(),
            find: String::new(),
            find_new: String::new(),
            label: None,
            typing: false,
            keyboard: false,
            compare: None,
        }
    }

    pub fn configure(&mut self, config: &pricer_core::Config) {
        let skill = config.pob_skill.trim().to_owned();
        if self.skill.as_ref().is_some_and(|s| *s != skill) {
            self.build_changed(false);
        }
        self.skill = Some(skill);
    }

    pub fn refresh(&mut self) {
        if self.asking.is_some() {
            return;
        }
        self.next += 1;
        let id = crate::pob_calc::TRADER | SKILLS | self.next;
        self.asking = Some(id);
        self.asks.push((id, TraderAsk::Skills));
    }

    pub fn wants_info(&self) -> bool {
        self.info.is_none() && self.asking.is_none() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed. The old groups
    /// stay shown until the new ones come.
    /// The build was saved, switched, or its plan changed: asked again.
    /// A label being typed is dropped either way: its text was the group's
    /// as it was, and the box keeps it, so focus leaving it would write it
    /// over whatever group is in that place now. For another build
    /// (`other_build`), the group shown goes back to the main skill's.
    /// (Audit: a label typed on one build was written into the build
    /// switched to.)
    pub fn build_changed(&mut self, other_build: bool) {
        self.label = None;
        if other_build {
            self.picked = false;
            self.opened.clear();
            self.opened_once = false;
        }
        self.stale = self.asking.is_some();
        if self.open {
            self.refresh();
        } else {
            self.info = None;
        }
    }

    /// The group at `removed` (from 0) is being taken out of the build.
    /// Eighth audit, finding 2: the group after it came into its place
    /// open, shown, and with its label box holding the removed group's
    /// label (which focus leaving the box gave it).
    fn group_removed(&mut self, removed: usize) {
        use pricer_core::pob_skills::after_removal;
        self.opened = self
            .opened
            .iter()
            .filter_map(|&i| after_removal(i, removed))
            .collect();
        match after_removal(self.selected, removed) {
            Some(i) => self.selected = i,
            // The one shown went: back to the main skill's when PoB answers.
            None => self.picked = false,
        }
        self.label = None;
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        std::mem::take(&mut self.asks)
    }

    pub fn take_edits(&mut self) -> Vec<TraderAsk> {
        std::mem::take(&mut self.edits)
    }

    /// The group whose supports are to be compared (in the build
    /// optimizer's Support gems tab), once.
    pub fn take_compare(&mut self) -> Option<u32> {
        self.compare.take()
    }

    /// A change to the plan was made (or refused).
    pub fn edit_answered(&mut self, answer: &Result<TraderAnswer, String>) {
        self.editing = self.editing.saturating_sub(1);
        self.failed = answer.as_ref().err().cloned();
    }

    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) {
        if self.asking != Some(id) {
            return;
        }
        self.asking = None;
        if std::mem::take(&mut self.stale) {
            if self.open {
                self.refresh();
            }
            return;
        }
        self.info = Some(match answer {
            Ok(TraderAnswer::Skills(info)) => {
                if !self.picked || self.selected >= info.groups.len() {
                    self.selected = info.groups.iter().position(|g| g.main).unwrap_or(0);
                }
                Ok(info)
            }
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        });
    }

    pub fn settled(&self) -> bool {
        self.asking.is_none()
            && self.asks.is_empty()
            && self.edits.is_empty()
            && self.editing == 0
            && !(self.open && self.info.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness: each group (title, on, in
    /// Full DPS, main, its gems as "name level/quality", off ones marked).
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            "asking": self.asking.is_some(),
            "editing": self.editing,
            "failed": self.failed,
            "problem": self.problem,
            "whose": self.whose,
            "mismatch": self.mismatch,
            "selected": self.selected,
            "find": self.find,
            "row_art": self.row_art,
        });
        match &self.info {
            Some(Ok(info)) => {
                let groups: Vec<Value> = info
                    .groups
                    .iter()
                    .enumerate()
                    .map(|(i, g)| {
                        json!({
                            "title": g.title(),
                            "enabled": g.enabled,
                            "full_dps": g.full_dps,
                            "main": g.main,
                            "editable": g.editable(),
                            // The weapon sets it's on, and those whose
                            // box can be clicked.
                            "sets": (g.weapon_sets.iter())
                                .filter(|t| t.on)
                                .map(|t| t.set)
                                .collect::<Vec<_>>(),
                            "sets_editable": (g.weapon_sets.iter())
                                .map(|t| t.set)
                                .filter(|&set| g.set_editable(set))
                                .collect::<Vec<_>>(),
                            "open": self.shown_open.get(i).copied().unwrap_or(false),
                            "gems": g.gems.iter().map(gem_text).collect::<Vec<_>>(),
                        })
                    })
                    .collect();
                v["skill"] = json!(info.build.main_name());
                v["dps"] = json!(info.build.dps);
                v["planned"] = json!(info.edits.unsaved);
                v["groups"] = json!(groups);
                v["catalogue"] = json!(info.catalogue.len());
            }
            Some(Err(e)) => v["error"] = json!(e),
            None => {}
        }
        v
    }
}

/// A gem as the state dump names it: `Brutality I 20/0`, `(off)` after.
fn gem_text(g: &SkillGem) -> String {
    let mut s = format!("{} {}/{}", g.name, g.level, g.quality);
    if !g.enabled {
        s.push_str(" (off)");
    }
    s
}

/// A gem's colour, as PoB draws its name.
fn gem_colour(colour: Option<&str>) -> Color32 {
    match colour {
        Some("str") => Color32::from_rgb(230, 90, 80),
        Some("dex") => Color32::from_rgb(120, 210, 110),
        Some("int") => Color32::from_rgb(110, 150, 240),
        _ => Color32::from_rgb(220, 220, 220),
    }
}

/// The groups alone (the support gems that stood beside them moved to the
/// build optimizer): a gem row's controls fit in this.
pub const MIN_SIZE: [f32; 2] = [520.0, 360.0];

pub fn window(
    ctx: &egui::Context,
    s: &mut Skills,
    fold: &mut super::title_bar::Fold,
) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard (but while a box is typed in).
        .with_active(false)
        .with_inner_size([640.0, 760.0])
        .with_min_inner_size(fold.least(MIN_SIZE));
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("pob_skills"),
            builder,
            |ui, _class| {
                let bar = super::title_bar::show(ui, WINDOW_TITLE, fold);
                if bar.closed {
                    s.open = false;
                    return;
                }
                if bar.folded {
                    // No box to type in: the game gets the keyboard back.
                    s.typing = false;
                    return;
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    super::look::across(ui, |ui| contents(ui, s, f32::INFINITY))
                });
                super::title_bar::resize_edges(ui);
                s.typing = ui.ctx().text_edit_focused();
            },
        )
    });
    hold
}

/// A group's row, as the game's skill menu lays a skill out: in the
/// game's own row art when it was taken ([`art_row`]), else plainly
/// ([`plain_row`]). Whether it was clicked.
fn group_row(
    ui: &mut Ui,
    g: &SkillGroup,
    selected: bool,
    open: bool,
    width: f32,
    text_size: f32,
) -> bool {
    let piece = |name: &str| super::look::skill_piece(ui.ctx(), name);
    let kind = if g.source.is_some() { "item" } else { "gem" };
    let state = if open { "expand" } else { "collapse" };
    let row = if selected && g.source.is_none() {
        piece(&format!("{state}{kind}fill")).or_else(|| piece(&format!("{state}{kind}")))
    } else {
        piece(&format!("{state}{kind}"))
    };
    let r = match row {
        Some(row) => art_row(ui, g, &row, open, width, text_size),
        None => plain_row(ui, g, selected, open),
    };
    let title = g.title();
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &title));
    let mut about = g.skills.clone();
    if let Some(sets) = g.sets_label() {
        about.push(format!("Used in weapon {} only", sets.to_lowercase()));
    }
    let r = if about.is_empty() {
        r
    } else {
        r.on_hover_text(about.join("\n"))
    };
    r.clicked()
}

/// The title a row shows: the main skill's starred.
fn row_title(g: &SkillGroup) -> String {
    format!("{}{}", if g.main { "★ " } else { "" }, g.title())
}

/// A group's row without the game's art: an arrow, its skill gems'
/// pictures, its title (an off group greyed), then its supports in round
/// sockets beside them.
fn plain_row(ui: &mut Ui, g: &SkillGroup, selected: bool, open: bool) -> egui::Response {
    let inner = ui.horizontal(|ui| {
        ui.label(if open { "⏷" } else { "⏵" });
        for gem in g.gems.iter().filter(|gem| !gem.support) {
            super::gem_icons::socket(ui, &gem.name, SKILL_ICON, gem.enabled && g.enabled)
                .on_hover_text(gem_hover(gem));
        }
        let mut text = RichText::new(row_title(g)).size(15.0);
        if !g.enabled {
            text = text.color(MUTED).strikethrough();
        } else if !g.editable() {
            text = text.color(MUTED);
        }
        let r = ui.selectable_label(selected, text);
        if let Some(sets) = g.sets_label() {
            ui.label(RichText::new(sets).small().color(MUTED));
        }
        ui.add_space(6.0);
        ui.spacing_mut().item_spacing.x = 3.0;
        for gem in g.gems.iter().filter(|gem| gem.support) {
            super::gem_icons::socket(ui, &gem.name, SUPPORT_ICON, gem.enabled && g.enabled)
                .on_hover_text(gem_hover(gem));
        }
        r
    });
    inner
        .inner
        .union(inner.response.interact(egui::Sense::click()))
}

/// A title laid out `size` points high, wrapped at `width`, each line
/// centred.
fn title_galley(
    ui: &Ui,
    title: &str,
    size: f32,
    width: f32,
    colour: Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(
        title.to_owned(),
        egui::FontId::new(size, super::look::small_caps()),
        colour,
        width,
    );
    job.halign = egui::Align::Center;
    ui.painter().layout_job(job)
}

/// The largest size (at most the usual 15 points) at which `title` fits a
/// row's name box on one line or two.
fn title_size(ui: &Ui, title: &str, area: egui::Vec2) -> f32 {
    let mut size = 15.0_f32;
    while size > 8.0 {
        let galley = title_galley(ui, title, size, area.x, Color32::WHITE);
        if galley.rows.len() <= 2 && galley.size().y <= area.y && galley.size().x <= area.x {
            break;
        }
        size -= 0.5;
    }
    size
}

/// A row's name box, inside its border, in points, for a row `width`
/// points across.
fn name_area(width: f32) -> egui::Vec2 {
    let scale = width / ROW_ART[0];
    let [x0, y0, x1, y1] = ROW_NAME;
    egui::vec2((x1 - x0) * scale - 10.0, (y1 - y0) * scale - 4.0)
}

/// The game's skill row art: 848 pixels across; collapsed 88 high, opened
/// 200 (an 88 high header over the socket strip).
const ROW_ART: [f32; 2] = [848.0, 88.0];
const ROW_OPEN_HIGH: f32 = 200.0;
/// Where the art cuts its pieces, in its pixels: the square for the
/// skill's picture, the name box (both rows' headers), and the sockets'
/// centres and radii: the skill gem's, then the supports' (five).
const ROW_SQUARE: [f32; 4] = [76.0, 12.0, 137.0, 72.0];
const ROW_NAME: [f32; 4] = [578.0, 19.0, 760.0, 58.0];
/// The bare stone right of the name box, up to the row's worn edge: where
/// "Set 2" goes on a skill that isn't on every weapon set.
const ROW_SETS: [f32; 4] = [764.0, 19.0, 836.0, 58.0];
const ROW_SKILL: [f32; 3] = [188.0, 43.5, 36.0];
const ROW_SUPPORTS: ([f32; 5], f32, f32) = ([262.5, 330.5, 398.5, 466.5, 534.5], 43.5, 27.5);
const OPEN_SKILL: [f32; 3] = [105.0, 139.0, 47.0];
const OPEN_SUPPORTS: ([f32; 5], f32, f32) = ([243.0, 361.0, 479.0, 597.0, 715.0], 139.0, 40.0);
/// The row's width at most, in points.
const ROW_WIDTH: f32 = 560.0;

/// A group's row in the game's art: the skill gem's picture in its square
/// and socket, its supports in the five sockets beside (or, opened, in the
/// strip below), its title in the name box. Dimmed when the group is off.
fn art_row(
    ui: &mut Ui,
    g: &SkillGroup,
    row: &egui::TextureHandle,
    open: bool,
    width: f32,
    text_size: f32,
) -> egui::Response {
    let scale = width / ROW_ART[0];
    let high = if open { ROW_OPEN_HIGH } else { ROW_ART[1] };
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, high * scale), egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let at = |x: f32, y: f32| rect.min + egui::vec2(x * scale, y * scale);
    let full = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    let dim = |on: bool| {
        if on && g.enabled {
            Color32::WHITE
        } else {
            Color32::from_gray(110)
        }
    };
    let lit = if response.hovered() {
        Color32::from_gray(255)
    } else {
        dim(true)
    };
    ui.painter().image(row.id(), rect, full, lit);
    let skills: Vec<&SkillGem> = g.gems.iter().filter(|gem| !gem.support).collect();
    let supports: Vec<&SkillGem> = g.gems.iter().filter(|gem| gem.support).collect();
    // The skill's picture in the square.
    if let Some(gem) = skills.first() {
        let [x0, y0, x1, y1] = ROW_SQUARE;
        let square = egui::Rect::from_min_max(at(x0, y0), at(x1, y1)).shrink(3.0 * scale);
        super::gem_icons::paint(ui, &gem.name, square, dim(gem.enabled));
    }
    // The name.
    let [x0, y0, x1, y1] = ROW_NAME;
    let name_box = egui::Rect::from_min_max(at(x0, y0), at(x1, y1));
    let colour = if g.enabled {
        Color32::from_rgb(200, 190, 170)
    } else {
        MUTED
    };
    let galley = title_galley(ui, &row_title(g), text_size, name_area(width).x, colour);
    // Centred lines are laid out about x = 0: centre the block itself.
    let pos = name_box.center() - galley.rect.center().to_vec2();
    ui.painter()
        .with_clip_rect(name_box)
        .galley(pos, galley, colour);
    // Its weapon sets, only when it isn't on all of them: most are, and a
    // word on every row would hide the one that matters.
    if let Some(sets) = g.sets_label() {
        let [x0, y0, x1, y1] = ROW_SETS;
        let area = egui::Rect::from_min_max(at(x0, y0), at(x1, y1));
        // On two lines when need be ("Sets 1, 3").
        let galley = title_galley(ui, &sets, text_size.min(12.0), area.width(), colour);
        let pos = area.center() - galley.rect.center().to_vec2();
        ui.painter().galley(pos, galley, colour);
    }
    // The sockets: the skill gem's, then the supports'.
    let ([sx, sy, sr], (xs, y, r)) = if open {
        (OPEN_SKILL, OPEN_SUPPORTS)
    } else {
        (ROW_SKILL, ROW_SUPPORTS)
    };
    let ring = if open { "expand" } else { "collapse" };
    let ring = if g.main {
        format!("socketactive{ring}gold")
    } else {
        format!("socketactive{ring}white")
    };
    let mut hover: Option<String> = None;
    let pointer = ui.ctx().pointer_hover_pos().filter(|_| response.hovered());
    let mut socket = |gem: Option<&SkillGem>,
                      piece: Option<egui::TextureHandle>,
                      cx: f32,
                      cy: f32,
                      radius: f32| {
        let centre = at(cx, cy);
        let radius = radius * scale;
        if let Some(t) = piece {
            let ring = egui::Rect::from_center_size(centre, egui::Vec2::splat(radius * 2.15));
            ui.painter()
                .image(t.id(), ring, full, dim(gem.is_none_or(|g| g.enabled)));
        }
        if let Some(gem) = gem {
            let pic = egui::Rect::from_center_size(centre, egui::Vec2::splat(radius * 1.55));
            super::gem_icons::paint(ui, &gem.name, pic, dim(gem.enabled));
            if pointer.is_some_and(|p| p.distance(centre) <= radius) {
                hover = Some(gem_hover(gem));
            }
        }
    };
    socket(
        skills.first().copied(),
        super::look::skill_piece(ui.ctx(), &ring),
        sx,
        sy,
        sr,
    );
    for (n, cx) in xs.iter().enumerate() {
        let gem = supports.get(n).copied();
        let colour = match gem.and_then(|g| g.colour.as_deref()) {
            Some("str") => "red",
            Some("dex") => "green",
            Some("int") => "blue",
            _ => "white",
        };
        let piece =
            gem.and_then(|_| super::look::skill_piece(ui.ctx(), &format!("socketsupport{colour}")));
        socket(gem, piece, *cx, y, r);
    }
    match hover {
        Some(text) => response.on_hover_text(text),
        None => response,
    }
}

/// A gem's hover text in a group's row: its name, level and quality.
fn gem_hover(g: &SkillGem) -> String {
    // PoE2's support gems have no level or quality.
    let mut s = if g.support {
        format!("{}\nSupport gem", g.name)
    } else {
        format!("{}\nLevel {}, quality {}%", g.name, g.level, g.quality)
    };
    if !g.enabled {
        s.push_str("\nTurned off");
    }
    if let Some(e) = &g.error {
        s.push_str(&format!("\n{e}"));
    }
    s
}

/// A group row's skill pictures and its supports' sockets, in points.
const SKILL_ICON: f32 = 34.0;
const SUPPORT_ICON: f32 = 26.0;

/// A gem's picture beside its name, in points.
pub(super) const ICON: f32 = 20.0;

/// One gem's row: its picture, its name (in its colour), level and quality (- and +;
/// none for a support gem, which has neither in PoE2),
/// on or off, and Remove. The change made, if any.
fn gem_row(ui: &mut Ui, group: u32, at: u32, g: &SkillGem, editable: bool) -> Option<Change> {
    let mut change = None;
    let mut name = RichText::new(&g.name).color(gem_colour(g.colour.as_deref()));
    if !g.enabled {
        name = name.strikethrough();
    }
    if g.support {
        name = name.italics();
    }
    // One cell of the grid: the picture and the name.
    let r = ui
        .horizontal(|ui| {
            super::gem_icons::show(ui, &g.name, ICON);
            ui.label(name)
        })
        .inner;
    if let Some(e) = &g.error {
        r.on_hover_text(e);
    }
    let gem = |level: Option<u32>, quality: Option<u32>, enabled: Option<bool>| Change::Gem {
        group,
        gem: at,
        level,
        quality,
        enabled,
    };
    // A cell for each control, so that they line up down the group (one
    // `add_enabled_ui` around them all was one cell: a support's tick sat
    // under the skill gem's level, part of what made this window "a little
    // messy", Ches, 2026-12-23).
    // PoE2's support gems have no level or quality: their cells stay
    // empty.
    if g.support {
        ui.label("");
        ui.label("");
    } else {
        ui.add_enabled_ui(editable, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .small_button("-")
                    .on_hover_text("One level down")
                    .clicked()
                    && g.level > 1
                {
                    change = Some(gem(Some(g.level - 1), None, None));
                }
                ui.label(format!("Lv {}", g.level))
                    .on_hover_text(match g.max_level {
                        Some(max) => format!("Level (its usual most: {max})"),
                        None => "Level".to_owned(),
                    });
                if ui.small_button("+").on_hover_text("One level up").clicked() {
                    change = Some(gem(Some(g.level + 1), None, None));
                }
            });
        });
        ui.add_enabled_ui(editable, |ui| {
            ui.horizontal(|ui| {
                if ui.small_button("-").on_hover_text("Less quality").clicked() && g.quality > 0 {
                    change = Some(gem(None, Some(g.quality.saturating_sub(5)), None));
                }
                ui.label(format!("{}%", g.quality)).on_hover_text("Quality");
                if ui.small_button("+").on_hover_text("More quality").clicked() {
                    change = Some(gem(None, Some((g.quality + 5).min(20)), None));
                }
            });
        });
    }
    let mut on = g.enabled;
    let r = ui.add_enabled(editable, egui::Checkbox::without_text(&mut on));
    r.widget_info(|| {
        let name = format!("{} on", g.name);
        egui::WidgetInfo::selected(egui::Role::CheckBox, editable, on, name)
    });
    if r.on_hover_text("Turn the gem on or off").changed() {
        change = Some(gem(None, None, Some(on)));
    }
    if ui
        .add_enabled(editable, egui::Button::new("x").small())
        .on_hover_text(format!("Take {} out", g.name))
        .clicked()
    {
        change = Some(Change::RemoveGem { group, gem: at });
    }
    if let Some(e) = &g.error {
        ui.colored_label(BAD, "!").on_hover_text(e);
    }
    change
}

pub fn contents(ui: &mut Ui, s: &mut Skills, height: f32) {
    if let Some(problem) = &s.problem {
        super::no_build::show(ui, problem);
        return;
    }
    let working = s.asking.is_some() || s.editing > 0;
    let info = match &s.info {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is reading your build's skills...");
            });
            return;
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            if ui.button("Try again").clicked() {
                s.info = None;
                s.refresh();
            }
            return;
        }
        Some(Ok(info)) => info,
    };
    let mut edits: Vec<TraderAsk> = Vec::new();
    let mut change = |c: Change| edits.push(TraderAsk::Edit(c));
    ui.horizontal_wrapped(|ui| {
        if let Some(whose) = &s.whose {
            ui.label(RichText::new(format!("Path of Building's skills for {whose}.")).color(MUTED));
        }
        if working {
            ui.spinner();
        }
    });
    if let Some(m) = &s.mismatch {
        ui.colored_label(BAD, m);
    }
    let mut plan = None;
    ui.horizontal_wrapped(|ui| {
        if info.edits.unsaved {
            ui.colored_label(BAD, "Planned changes not saved; the numbers include them.");
            if ui
                .small_button("Save plan")
                .on_hover_text("Write the plan into the build's file")
                .clicked()
            {
                plan = Some(TraderAsk::Save { anyway: false });
            }
            if ui
                .small_button("Drop plan")
                .on_hover_text("Back to the build as its file has it")
                .clicked()
            {
                plan = Some(TraderAsk::DropPlan);
            }
        } else {
            ui.label(
                RichText::new(
                    "Changes here are a plan: every Path of Building number in the app \
                     shows them until you save or drop it.",
                )
                .small()
                .color(MUTED),
            );
        }
        if info.edits.undo > 0 && ui.small_button("Undo").clicked() {
            plan = Some(TraderAsk::Undo);
        }
        if info.edits.redo > 0 && ui.small_button("Redo").clicked() {
            plan = Some(TraderAsk::Redo);
        }
    });
    if let Some(e) = &s.failed {
        ui.colored_label(BAD, format!("Not done: {e}"));
    }
    if let Some(skill) = super::panel::skill_picker(ui, &info.build) {
        s.picked_skill = Some(skill);
    }
    super::look::separator(ui);
    let mut compare = None;
    let mut groups = |ui: &mut Ui| {
        egui::ScrollArea::vertical()
            .id_salt("pob-skills-groups")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let mut all = None;
                ui.horizontal(|ui| {
                    // "Skills", as the game's skill menu calls them: PoE2
                    // gems aren't socketed in gear, so PoB's PoE1 name
                    // "Socket groups" means nothing to a PoE2 player.
                    ui.label(RichText::new("Skills").strong());
                    if ui
                        .small_button("Expand all")
                        .on_hover_text("Show every group's gems")
                        .clicked()
                    {
                        all = Some(true);
                    }
                    if ui
                        .small_button("Collapse all")
                        .on_hover_text("Show each group as one row")
                        .clicked()
                    {
                        all = Some(false);
                    }
                });
                if !s.opened_once {
                    // At first the group shown is open, the rest are rows.
                    s.opened_once = true;
                    s.opened.insert(s.selected);
                }
                match all {
                    Some(true) => s.opened.extend(0..info.groups.len()),
                    Some(false) => s.opened.clear(),
                    None => {}
                }
                s.shown_open.clear();
                // One size for every row's title: the largest at which
                // all fit their name boxes (on two lines if need be).
                // And one width, taken before any row is drawn: an open
                // group's controls can widen the list, which drew the rows
                // below it wider than those above.
                let width = ui.available_width().min(ROW_WIDTH);
                let area = name_area(width);
                let text_size = info
                    .groups
                    .iter()
                    .map(|g| title_size(ui, &row_title(g), area))
                    .fold(15.0_f32, f32::min);
                s.row_art = super::look::skill_piece(ui.ctx(), "collapsegem").is_some();
                for (i, g) in info.groups.iter().enumerate() {
                    let open = s.opened.contains(&i);
                    if group_row(ui, g, i == s.selected, open, width, text_size) {
                        // As the game's menu: a click opens a skill (and
                        // the supports beside are for it); a click on the
                        // one open and shown closes it.
                        if open && i == s.selected {
                            s.opened.remove(&i);
                        } else {
                            s.opened.insert(i);
                            s.selected = i;
                            s.picked = true;
                        }
                    }
                    let open = s.opened.contains(&i);
                    s.shown_open.push(open);
                    if open {
                        ui.indent(("pob-skills-group", i), |ui| {
                            if i == s.selected {
                                group_details(
                                    ui,
                                    &mut s.label,
                                    &mut s.find,
                                    &mut s.picked_skill,
                                    &mut compare,
                                    info,
                                    i,
                                    &mut change,
                                );
                            } else {
                                gem_grid(ui, g, i as u32 + 1, &mut change);
                                if ui
                                    .small_button("Change this skill...")
                                    .on_hover_text(
                                        "Turn it on or off, pick its weapon sets, add a gem, \
                                         label or remove it",
                                    )
                                    .clicked()
                                {
                                    s.selected = i;
                                    s.picked = true;
                                }
                            }
                        });
                        ui.add_space(4.0);
                    }
                    ui.add_space(2.0);
                }
                super::look::separator(ui);
                ui.label(
                    RichText::new("A new group starts with the gem picked here.")
                        .small()
                        .color(MUTED),
                );
                if let Some(name) = gem_search(ui, &mut s.find_new, info, "New group:") {
                    change(Change::AddGem {
                        group: 0,
                        name,
                        replace: None,
                    });
                    s.selected = info.groups.len();
                    s.picked = true;
                }
            });
    };
    groups(ui);
    if compare.is_some() {
        s.compare = compare;
    }
    if let Some(p) = plan {
        edits.push(p);
    }
    s.accept(edits, working);
}

impl Skills {
    /// The window's clicks this frame, queued for PoB, unless `working`
    /// (an edit of this window's is on its way, or the groups shown are
    /// being asked for again).
    ///
    /// Every change names its group and gem by position, as the groups
    /// were shown. Until PoB's answer and the groups read again, those
    /// positions may be out of date: a second click on a gem's "x" before
    /// PoB answered removed the gem that had moved into that place (audit
    /// 2026-12-18, finding 6). So, as the Support gems tab's `hold` does,
    /// nothing more is sent until the window shows the build as it now is;
    /// the click is refused with a line saying why, rather than queued
    /// against positions that may have moved.
    fn accept(&mut self, edits: Vec<TraderAsk>, working: bool) {
        if edits.is_empty() {
            return;
        }
        if working || self.stale {
            self.failed = Some(
                "Path of Building is still making the last change: try again once \
                 it's done"
                    .into(),
            );
            return;
        }
        // A group taken out moves the ones after it up a place: what's
        // open, shown and being labelled follows them (not the group that
        // comes into its place).
        for e in &edits {
            if let TraderAsk::Edit(Change::RemoveGroup { group }) = e {
                self.group_removed((*group as usize).saturating_sub(1));
            }
        }
        self.failed = None;
        self.edits.extend(edits);
    }
}

/// The group shown's details, in its opened row: on/off, Full DPS and its
/// weapon sets, its gems (each with its controls) and one to add, then its
/// label, Compare supports and Remove.
#[allow(clippy::too_many_arguments)]
fn group_details(
    ui: &mut Ui,
    label: &mut Option<(usize, String)>,
    find: &mut String,
    picked_skill: &mut Option<String>,
    compare: &mut Option<u32>,
    info: &SkillsInfo,
    selected: usize,
    change: &mut impl FnMut(Change),
) {
    let Some(g) = info.groups.get(selected) else {
        return;
    };
    let at = selected as u32 + 1;
    // The group looked at isn't always the skill the numbers are for (the
    // starred one): say so, and offer to switch.
    if !g.main
        && let Some(skill) = g.skills.first()
    {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!(
                    "Path of Building's numbers are for {}, not this group.",
                    info.build.main_name().unwrap_or("the starred skill")
                ))
                .small()
                .color(MUTED),
            );
            // A skill is picked by its name, and a name two groups share
            // picks the first: offer it only where it would land here.
            if info.build.skill_named(skill).is_some_and(|a| a.group == at) {
                if ui
                    .small_button(format!("Use {skill}"))
                    .on_hover_text("Work the numbers out for this group's skill instead")
                    .clicked()
                {
                    *picked_skill = Some(skill.clone());
                }
            } else {
                ui.label(
                    RichText::new(format!(
                        "An earlier group has {skill} too: Path of Building's numbers \
                         for it are that group's."
                    ))
                    .small()
                    .color(MUTED),
                );
            }
        });
    }
    // Laid out as it's used: what the skill counts in, its gems, then the
    // rarer things (its label, the supports list, taking it out) below.
    if let Some(source) = &g.source {
        ui.label(
            RichText::new(format!("From {source}: its gems can't be changed here."))
                .small()
                .color(MUTED),
        );
    }
    let edit = |enabled, full_dps, label, weapon_sets| Change::Group {
        group: at,
        enabled,
        full_dps,
        label,
        weapon_sets,
    };
    // An item's or a passive's skill has these too, as in PoB: only its
    // gems, and removing it, are the item's.
    ui.horizontal_wrapped(|ui| {
        let mut on = g.enabled;
        if ui
            .checkbox(&mut on, "Enabled")
            .on_hover_text("Turn the whole group on or off")
            .changed()
        {
            change(edit(Some(on), None, None, None));
        }
        let mut full = g.full_dps;
        if ui
            .checkbox(&mut full, "Include in Full DPS")
            .on_hover_text("Count its skills in Path of Building's Full DPS")
            .changed()
        {
            change(edit(None, Some(full), None, None));
        }
    });
    weapon_sets(ui, g, |sets| change(edit(None, None, None, Some(sets))));
    ui.add_space(4.0);
    gem_grid(ui, g, at, change);
    ui.add_space(4.0);
    if g.editable()
        && let Some(name) = gem_search(ui, find, info, "Add a gem:")
    {
        change(Change::AddGem {
            group: at,
            name,
            replace: None,
        });
    }
    ui.horizontal(|ui| {
        ui.label("Label:");
        let text = match label {
            Some((i, text)) if *i == selected => text,
            _ => &mut label.insert((selected, g.own_label.clone())).1,
        };
        let r = ui.add(
            egui::TextEdit::singleline(text)
                .hint_text("none: its first skill's name")
                .desired_width(200.0),
        );
        if r.lost_focus() && *text != g.own_label {
            change(edit(None, None, Some(text.clone()), None));
        }
    });
    ui.horizontal(|ui| {
        // The support gems for this group's skill, ranked by PoB: they're
        // in the build optimizer now (its Support gems tab), so a button
        // here takes the group there rather than leave the way to them
        // hidden.
        if !g.skills.is_empty()
            && ui
                .small_button("Compare supports")
                .on_hover_text(
                    "Rank every support gem for this group's skill by Path of Building's \
                     numbers, in the build optimizer's Support gems tab",
                )
                .clicked()
        {
            *compare = Some(at);
        }
        if g.editable()
            && ui
                .small_button("Remove group")
                .on_hover_text("Take the group and its gems out of the build")
                .clicked()
        {
            change(Change::RemoveGroup { group: at });
        }
    });
}

/// The group's weapon set boxes, as PoB's Skills tab has them, and why one
/// can't be clicked. `picked` is given the sets it's on after a click.
///
/// They're always shown, not only for a build with two weapons: a skill
/// left off a set (a friend's Cyclone, 2026-12-23) otherwise shows only as
/// numbers for the wrong weapon somewhere else in the app.
fn weapon_sets(ui: &mut Ui, g: &SkillGroup, mut picked: impl FnMut(Vec<u32>)) {
    if g.weapon_sets.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Weapon sets:");
        for t in &g.weapon_sets {
            let mut on = t.on;
            let r = ui
                .add_enabled(
                    g.set_editable(t.set),
                    egui::Checkbox::new(&mut on, format!("Set {}", t.set)),
                )
                .on_hover_text(format!("Use this skill in weapon set {}", t.set))
                .on_disabled_hover_text(g.sets_note().unwrap_or_else(|| {
                    "A skill is on at least one weapon set: untick Enabled to turn it off".into()
                }));
            if r.changed() {
                picked(g.sets_with(t.set, on));
            }
        }
        if let Some(note) = g.sets_note() {
            ui.label(RichText::new(note).small().color(MUTED));
        }
    });
}

/// A group's gems, a row each with its controls: the skill gems first,
/// then their supports, as the game's menu shows them (PoB's own order
/// kept within each, so the changes name the right gem).
fn gem_grid(ui: &mut Ui, g: &SkillGroup, at: u32, change: &mut impl FnMut(Change)) {
    if g.gems.is_empty() {
        ui.label(RichText::new("No gems.").color(MUTED));
        return;
    }
    let editable = g.editable();
    egui::Grid::new(("pob-skills-gems", at))
        .num_columns(6)
        // egui's columns are a button wide at least: the tick and the "x"
        // stood far apart, and pushed the window wider.
        .min_col_width(0.0)
        .spacing([8.0, 4.0])
        .striped(true)
        .show(ui, |ui| {
            let skills = g.gems.iter().enumerate().filter(|(_, gem)| !gem.support);
            let supports = g.gems.iter().enumerate().filter(|(_, gem)| gem.support);
            for (n, gem) in skills.chain(supports) {
                if let Some(c) = gem_row(ui, at, n as u32 + 1, gem, editable) {
                    change(c);
                }
                ui.end_row();
            }
        });
}

/// The gem search: a box, and the gems PoB knows whose name holds what's
/// typed, best first, as buttons. The gem clicked (the box empties).
fn gem_search(ui: &mut Ui, find: &mut String, info: &SkillsInfo, title: &str) -> Option<String> {
    let mut picked = None;
    ui.push_id(title, |ui| {
        ui.horizontal(|ui| {
            ui.label(title);
            ui.add(
                egui::TextEdit::singleline(find)
                    .hint_text("a gem's name, e.g. brutality")
                    .desired_width(220.0),
            );
        });
        for gem in info.find_gems(find, None, FOUND) {
            let mut text = RichText::new(&gem.name).color(gem_colour(gem.colour.as_deref()));
            if gem.support {
                text = text.italics();
            }
            let mut r = ui.button(text);
            if let Some(tags) = &gem.tags {
                r = r.on_hover_text(format!(
                    "{}{tags}",
                    if gem.support { "Support: " } else { "" }
                ));
            }
            if r.clicked() {
                picked = Some(gem.name.clone());
            }
        }
    });
    if picked.is_some() {
        find.clear();
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    // Audit: a label being typed was kept across a build change, and
    // focus leaving the box wrote it into the group now in that place.
    #[test]
    fn a_label_being_typed_goes_when_the_build_changes() {
        let mut s = Skills::new();
        s.label = Some((0, "typed for the old build".into()));
        s.build_changed(false);
        assert_eq!(s.label, None);
        s.label = Some((0, "typed".into()));
        s.opened.insert(3);
        s.build_changed(true);
        assert_eq!(s.label, None);
        assert!(s.opened.is_empty(), "another build's groups start closed");
    }

    /// Audit (2026-12-18), finding 6: while an edit is on its way the
    /// groups shown may be out of date, so a second click (by position)
    /// is held back, not sent to land on the gem that moved into place.
    #[test]
    fn a_click_while_an_edit_is_on_its_way_is_held_back() {
        let mut s = Skills::new();
        let remove = || vec![TraderAsk::Edit(Change::RemoveGem { group: 1, gem: 2 })];
        s.accept(remove(), false);
        assert_eq!(s.take_edits().len(), 1);
        // The app counts it as sent.
        s.editing = 1;
        s.accept(remove(), s.editing > 0);
        assert!(s.take_edits().is_empty());
        assert!(s.failed.is_some());
        // Answered and the groups read again: clicks go through again.
        s.editing = 0;
        s.accept(remove(), false);
        assert_eq!(s.take_edits().len(), 1);
        assert!(s.failed.is_none());
    }
}
