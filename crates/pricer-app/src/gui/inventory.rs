//! The build optimizer's items laid out as the game's inventory
//! (`pricer_core::inventory`): each equipment slot where the game puts it,
//! with the item's picture and its sockets' runes and soul cores, the
//! game's own art. A slot the search would change is lit green and shows
//! the new item, with what it gains; hovering any slot tells what's there.

use eframe::egui::{self, Color32, Rect, RichText, Stroke, StrokeKind, Ui, pos2, vec2};
use pricer_core::inventory::{POTIONS, Shown, Slot, size};
use pricer_core::item::{ModKind, Rarity};
use pricer_core::optimize::{Move, UniquePrices};

use super::panel::{BAD, MUTED, RISING};

/// The most the panel is drawn at, of its 4K pixels (about 520 points
/// across); less when the window is narrower.
pub const SCALE: f32 = 0.4;

const PANEL_FILL: Color32 = Color32::from_rgb(24, 22, 20);
/// A mod line, in the blue the game writes them in.
pub const MOD_TEXT: Color32 = Color32::from_rgb(136, 136, 255);
const SLOT_FILL: Color32 = Color32::from_rgb(12, 11, 10);
const SLOT_EDGE: Color32 = Color32::from_rgb(110, 90, 55);
const NEW_TINT: Color32 = Color32::from_rgba_premultiplied(20, 60, 20, 90);
const NEW_EDGE: Color32 = Color32::from_rgb(90, 200, 90);

fn rarity(r: Option<&str>) -> Rarity {
    match r {
        Some("UNIQUE" | "RELIC") => Rarity::Unique,
        Some("RARE") => Rarity::Rare,
        Some("MAGIC") => Rarity::Magic,
        _ => Rarity::Normal,
    }
}

const FULL: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

/// The panel drawn: where it went, and how to place a slot on it.
struct Backdrop {
    area: Rect,
    scale: f32,
    /// The game's panel art was drawn (its frames are in it).
    art: bool,
    /// The game's flask frame was drawn.
    potions: bool,
}

impl Backdrop {
    fn at(&self, x: f32, y: f32, pw: f32, ph: f32) -> Rect {
        Rect::from_min_size(
            self.area.min + vec2(x * self.scale, y * self.scale),
            vec2(pw * self.scale, ph * self.scale),
        )
    }

    /// Whether `slot`'s frame is in the art (else it's drawn plain).
    fn framed(&self, slot: &str) -> bool {
        self.art && !is_potion(slot) || self.potions && is_potion(slot)
    }
}

/// Draws the inventory on the game's equipment panel (plain frames
/// without the game's art), at most [`SCALE`].
pub fn show(ui: &mut Ui, slots: &[Slot], moves: &[Move], priced: Option<&UniquePrices>) {
    let back = backdrop(ui, slots);
    for (i, slot) in slots.iter().enumerate() {
        let p = slot.place;
        let rect = back.at(p.x, p.y, p.w, p.h);
        let id = ui.scope_id().with(("inventory-slot", i));
        let response = ui.interact(rect, id, egui::Sense::hover());
        let framed = back.framed(p.slot);
        paint_slot(ui, slot, moves, rect, response.hovered(), framed);
        response.on_hover_ui(|ui| tooltip(ui, slot, moves, priced));
    }
}

/// The inventory as My character's Items tab shows it: what is worn, `tip` telling of the slot hovered (by
/// PoB's name of it), and the one `picked` outlined. Returns the slot
/// hovered and the slot clicked.
pub fn worn(
    ui: &mut Ui,
    slots: &[Slot],
    picked: Option<&str>,
    tip: impl Fn(&mut Ui, &str),
) -> (Option<&'static str>, Option<&'static str>) {
    let back = backdrop(ui, slots);
    let (mut hovered, mut clicked) = (None, None);
    for (i, slot) in slots.iter().enumerate() {
        let p = slot.place;
        let rect = back.at(p.x, p.y, p.w, p.h);
        let id = ui.scope_id().with(("inventory-worn", i));
        let response = ui.interact(rect, id, egui::Sense::click());
        let on = picked == Some(p.slot);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, p.slot));
        paint_slot(ui, slot, &[], rect, response.hovered(), back.framed(p.slot));
        if on {
            ui.painter()
                .rect_stroke(rect, 0.0, Stroke::new(2.0, PICKED_EDGE), StrokeKind::Inside);
        }
        if response.hovered() {
            hovered = Some(p.slot);
        }
        if response.clicked() {
            clicked = Some(p.slot);
        }
        response.on_hover_ui(|ui| {
            ui.label(RichText::new(p.slot).color(MUTED).small());
            if slot.worn.is_some() {
                tip(ui, p.slot);
            } else {
                ui.label("Nothing worn.");
            }
        });
    }
    (hovered, clicked)
}

/// What the set-up's picker says of a slot: whether the search may change
/// it, and its budget as shown (`≤ 50 ex`; none: any price).
pub struct Mark {
    pub searched: bool,
    pub budget: Option<String>,
}

/// A click on the set-up's inventory ([`pick`]), and the slot it was on.
pub enum Picked {
    /// Left: show the slot's settings.
    Settings(&'static str),
    /// Right: leave the slot out of the search, or search it again.
    Toggle(&'static str),
}

/// The inventory as the optimizer's set-up shows it (Ches, 2026-12-19:
/// pick the slots to search and each one's budget on the game's own
/// inventory, as the results show it): each slot with what's worn, dimmed
/// and marked "Off" when the search leaves it alone, its budget written
/// along its foot, and the one being edited (`picked`) outlined. A slot
/// is a button to the harness and to screen readers, named for the slot;
/// a click picks it (its settings show under the inventory), a right click
/// takes it out of the search or puts it back (Ches, 2026-12-24: skipping
/// a slot took two clicks, one of them away from the slot itself). Returns
/// what was clicked: the caller keeps the settings.
pub fn pick(
    ui: &mut Ui,
    slots: &[Slot],
    mark: impl Fn(&str) -> Mark,
    picked: Option<&str>,
) -> Option<Picked> {
    let back = backdrop(ui, slots);
    let mut clicked = None;
    for (i, slot) in slots.iter().enumerate() {
        let p = slot.place;
        let rect = back.at(p.x, p.y, p.w, p.h);
        let id = ui.scope_id().with(("inventory-pick", i));
        let response = ui.interact(rect, id, egui::Sense::click());
        let m = mark(p.slot);
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, picked == Some(p.slot), p.slot)
        });
        paint_slot(ui, slot, &[], rect, response.hovered(), back.framed(p.slot));
        paint_mark(ui, &m, rect, foot(&back, p), picked == Some(p.slot));
        if response.clicked() {
            clicked = Some(Picked::Settings(p.slot));
        } else if response.secondary_clicked() {
            clicked = Some(Picked::Toggle(p.slot));
        }
        response.on_hover_ui(|ui| {
            ui.label(RichText::new(p.slot).color(MUTED).small());
            match slot.worn.as_ref() {
                Some(item) => describe(ui, item, None),
                None => {
                    ui.label("Nothing worn.");
                }
            }
            ui.add_space(4.0);
            ui.label(match (m.searched, &m.budget) {
                (false, _) => "Left alone: the search changes nothing here.".to_owned(),
                (true, Some(b)) => format!("Searched, up to {b}."),
                (true, None) => "Searched, at any price.".to_owned(),
            });
            ui.label(RichText::new(skip_hint(m.searched)).color(MUTED).small());
        });
    }
    clicked
}

/// What the two clicks do on a slot, by whether it's searched now (the
/// set-up's slots that aren't on the inventory say it too).
pub fn skip_hint(searched: bool) -> &'static str {
    if searched {
        "Right-click to skip it. Click for its settings."
    } else {
        "Right-click to search it again. Click for its settings."
    }
}

/// Where a slot's budget is written: the middle of the bottom edge of
/// this point, the label's foot. Seen on Ches's PC (2026-12-19): written
/// inside a ring's or the amulet's small frame it hid half the item, and
/// in the flask belt the charms' (short cells) and flasks' (tall ones)
/// labels sat at two heights. So the small slots have theirs just under
/// the frame (the panel leaves a gap there), every flask and charm at the
/// foot of its opening in the belt's frame (one line for all five), and
/// the big slots inside along their foot, where an item's picture is
/// mostly empty.
fn foot(back: &Backdrop, p: pricer_core::inventory::Place) -> egui::Pos2 {
    if is_potion(p.slot) {
        let opening = back.at(p.x, POTIONS.1 + 12.0, p.w, 204.0);
        return pos2(opening.center().x, opening.bottom() - 1.0);
    }
    let rect = back.at(p.x, p.y, p.w, p.h);
    if p.w < 150.0 {
        // Under the frame: the label's top just below it.
        return pos2(rect.center().x, rect.bottom() + 1.0 + 12.0);
    }
    pos2(rect.center().x, rect.bottom() - 1.0)
}

/// A picker slot's mark: dimmed and "Off" when left alone, its budget
/// at `foot` (see [`foot`]) when it has one, a bright outline while it's
/// picked.
fn paint_mark(ui: &Ui, m: &Mark, rect: Rect, foot: egui::Pos2, picked: bool) {
    let painter = ui.painter();
    let font = egui::FontId::proportional(10.0);
    if !m.searched {
        // Dimmed, and "Off" on a plate of its own: on Ches's PC the word
        // alone, grey on the gloves' purple picture, could hardly be read.
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(170));
        let galley = painter.layout_no_wrap("Off".to_owned(), font, Color32::from_gray(230));
        let plate = Rect::from_center_size(rect.center(), galley.size() + vec2(8.0, 2.0));
        painter.rect_filled(plate, 2.0, Color32::from_black_alpha(230));
        painter.rect_stroke(
            plate,
            2.0,
            Stroke::new(1.0, Color32::from_gray(120)),
            StrokeKind::Inside,
        );
        painter.galley(
            rect.center() - galley.size() / 2.0,
            galley,
            Color32::from_gray(230),
        );
    } else if let Some(b) = &m.budget {
        let galley = painter.layout_no_wrap(b.clone(), font, PRICE_MARK);
        let at = pos2(foot.x - galley.size().x / 2.0, foot.y - galley.size().y);
        painter.rect_filled(
            Rect::from_min_size(at - vec2(2.0, 0.0), galley.size() + vec2(4.0, 0.0)),
            1.0,
            Color32::from_black_alpha(200),
        );
        painter.galley(at, galley, PRICE_MARK);
    }
    if picked {
        painter.rect_stroke(rect, 0.0, Stroke::new(2.0, PICKED_EDGE), StrokeKind::Inside);
    }
}

/// A budget written on a slot: the gold the app prices in.
const PRICE_MARK: Color32 = Color32::from_rgb(220, 190, 110);
/// The slot being edited.
const PICKED_EDGE: Color32 = Color32::from_rgb(240, 210, 120);

/// The panel's background, the game's art if it's there, and the
/// flasks' openings; the slots go on top.
fn backdrop(ui: &mut Ui, slots: &[Slot]) -> Backdrop {
    let (w, h) = size();
    let scale = (ui.available_width() / w).min(SCALE);
    let (area, _) = ui.allocate_exact_size(vec2(w * scale, h * scale), egui::Sense::hover());
    let [panel, potions, _] = super::look::inventory_art(ui.ctx());
    let back = Backdrop {
        area,
        scale,
        art: panel.is_some(),
        potions: potions.is_some(),
    };
    let at = |x, y, pw, ph| back.at(x, y, pw, ph);
    {
        let painter = ui.painter();
        match &panel {
            Some(t) => {
                painter.image(t.id(), area, FULL, Color32::WHITE);
            }
            None => {
                painter.rect_filled(area, 4.0, PANEL_FILL);
            }
        }
        // The flasks' and charms' openings are see-through in the frame.
        let (px, py, pw, ph) = POTIONS;
        let frame = at(px, py, pw, ph);
        for s in slots.iter().filter(|s| is_potion(s.place.slot)) {
            let p = s.place;
            let opening = at(p.x, py + 12.0, p.w, 204.0);
            painter.rect_filled(opening, 0.0, SLOT_FILL);
        }
        if let Some(t) = &potions {
            painter.image(t.id(), frame, FULL, Color32::WHITE);
        }
    }
    back
}

/// A flask's picture: a strip of three (glass, glass, liquid).
fn is_flask_strip(art: &str) -> bool {
    art.starts_with("Art/2DItems/Flasks/")
}

fn is_potion(slot: &str) -> bool {
    slot.starts_with("Flask") || slot.starts_with("Charm")
}

fn paint_slot(ui: &Ui, slot: &Slot, moves: &[Move], rect: Rect, hovered: bool, framed: bool) {
    let painter = ui.painter();
    let item = slot.shown();
    // An item covers the slot's outline, as in the game.
    if item.is_some() || !framed {
        painter.rect_filled(rect, 0.0, SLOT_FILL);
    }
    if slot.new.is_some() {
        painter.rect_filled(rect, 0.0, NEW_TINT);
    }
    if hovered {
        painter.rect_filled(rect, 0.0, Color32::from_white_alpha(14));
    }
    if slot.new.is_some() {
        painter.rect_stroke(rect, 0.0, Stroke::new(1.5, NEW_EDGE), StrokeKind::Inside);
    } else if !framed {
        painter.rect_stroke(rect, 0.0, Stroke::new(1.0, SLOT_EDGE), StrokeKind::Inside);
    }
    let Some(item) = item else {
        if !framed {
            // An empty slot names itself, dimly.
            let label = slot.place.slot.trim_end_matches(char::is_numeric).trim();
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(10.0),
                Color32::from_gray(70),
            );
        }
        return;
    };
    paint_art(ui, item, rect.shrink(2.0));
    paint_sockets(ui, item, rect);
    // A move with no gain written (the long search's finds clear them:
    // see optimizer_long::find_body) has no badge.
    if let Some(m) = slot
        .move_at
        .and_then(|at| moves.get(at))
        .filter(|m| !m.gain.is_empty())
    {
        // One line per number, from the bottom up, each shrunk to the slot
        // if need be: in one line "+39.6%, EHP -16.1%" ran over the slots
        // beside it (Ches's PC, 2026-12-24).
        let mut bottom = rect.bottom() - 1.0;
        for line in badge_lines(&m.gain).iter().rev() {
            let colour = if line.contains('-') { BAD } else { RISING };
            let lay = |size: f32| {
                painter.layout_no_wrap(line.clone(), egui::FontId::proportional(size), colour)
            };
            let mut galley = lay(10.0);
            let room = rect.width() - 4.0;
            if galley.size().x > room {
                galley = lay((10.0 * room / galley.size().x).max(7.0));
            }
            let at = egui::pos2(
                rect.right() - 2.0 - galley.size().x,
                bottom - galley.size().y,
            );
            bottom = at.y;
            painter.rect_filled(
                Rect::from_min_size(at - vec2(1.0, 0.0), galley.size() + vec2(2.0, 0.0)),
                1.0,
                Color32::from_black_alpha(190),
            );
            painter.galley(at, galley, colour);
        }
    }
}

/// A move's gain for its badge on a slot: a line for each of its numbers
/// ("+39.6%, EHP -16.1%" is "+40%" over "EHP -16%"), in whole percents
/// when there are several (the row under the inventory has the tenths).
fn badge_lines(gain: &str) -> Vec<String> {
    let parts: Vec<&str> = gain.split(", ").collect();
    if parts.len() < 2 {
        return vec![gain.to_owned()];
    }
    parts
        .iter()
        .map(|part| {
            let (name, number) = part.rsplit_once(' ').unwrap_or(("", part));
            let short = match number.strip_suffix('%').and_then(|n| n.parse::<f64>().ok()) {
                Some(n) if n.abs() < 0.5 => "0%".to_owned(),
                Some(n) => format!("{n:+.0}%"),
                None => number.to_owned(),
            };
            format!("{name} {short}").trim_start().to_owned()
        })
        .collect()
}

/// An item's picture, as big as fits in `inner` and centred there; the
/// name in its rarity's colour while there's no picture (yet).
fn paint_art(ui: &Ui, item: &Shown, inner: Rect) {
    let painter = ui.painter();
    match item
        .art
        .as_deref()
        .and_then(|a| super::gem_icons::art_texture(ui.ctx(), a))
    {
        Some(t) => {
            let flask = item.art.as_deref().is_some_and(is_flask_strip);
            let mut size = t.resolution_vec2();
            if flask {
                size.x /= 3.0;
            }
            let fit = (inner.width() / size.x).min(inner.height() / size.y);
            let at = Rect::from_center_size(inner.center(), size * fit);
            if flask {
                // The game's flask pictures are three side by side: the
                // glass, the glass again with a dark stopper, and the
                // liquid alone; a full flask is the liquid under the glass.
                let third =
                    |i: f32| Rect::from_min_max(pos2(i / 3.0, 0.0), pos2((i + 1.0) / 3.0, 1.0));
                painter.image(t.id(), at, third(2.0), Color32::WHITE);
                painter.image(t.id(), at, third(0.0), Color32::WHITE);
            } else {
                painter.image(t.id(), at, FULL, Color32::WHITE);
            }
        }
        None => {
            // No picture (yet): the name, in its rarity's colour.
            let colour = super::look::dress(&rarity(item.rarity.as_deref())).colour;
            let galley = painter.layout(
                item.name.clone(),
                egui::FontId::proportional(10.0),
                colour,
                inner.width(),
            );
            let at = inner.center() - galley.size() / 2.0;
            painter.galley(at, galley, colour);
        }
    }
}

/// An item's picture in a `side` square (the optimizer's change list
/// shows one on each item row, as it does a gem's or a passive's: Ches
/// asked, 2026-12-19). Without a picture the square stays empty rather
/// than squeezing the name into it: the row's text names the item.
pub fn picture(ui: &mut Ui, item: &Shown, side: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), egui::Sense::hover());
    if item
        .art
        .as_deref()
        .and_then(|a| super::gem_icons::art_texture(ui.ctx(), a))
        .is_some()
    {
        paint_art(ui, item, rect);
    }
    response
}

/// The item's sockets down its middle, as the game shows them: the
/// game's socket, with the rune or soul core in it.
fn paint_sockets(ui: &Ui, item: &Shown, rect: Rect) {
    let n = item.sockets.len();
    if n == 0 {
        return;
    }
    let painter = ui.painter();
    let side = (rect.width() * 0.4).min(rect.height() * 0.9 / n as f32);
    let gap = side * 0.08;
    let total = n as f32 * side + (n - 1) as f32 * gap;
    let top = rect.center().y - total / 2.0;
    let [_, _, socket] = super::look::inventory_art(ui.ctx());
    let full = FULL;
    for (i, s) in item.sockets.iter().enumerate() {
        let centre = pos2(rect.center().x, top + side / 2.0 + i as f32 * (side + gap));
        let at = Rect::from_center_size(centre, vec2(side, side));
        match &socket {
            Some(t) => {
                painter.image(t.id(), at, full, Color32::WHITE);
            }
            None => {
                painter.circle_filled(centre, side / 2.0, Color32::from_rgb(20, 18, 16));
                painter.circle_stroke(
                    centre,
                    side / 2.0 - 0.5,
                    Stroke::new(1.5, Color32::from_rgb(120, 110, 95)),
                );
            }
        }
        if let Some(t) = s
            .art
            .as_deref()
            .and_then(|a| super::gem_icons::art_texture(ui.ctx(), a))
        {
            let inner = Rect::from_center_size(centre, vec2(side, side) * 0.78);
            painter.image(t.id(), inner, full, Color32::WHITE);
        }
    }
}

fn tooltip(ui: &mut Ui, slot: &Slot, moves: &[Move], priced: Option<&UniquePrices>) {
    let Some(item) = slot.shown() else {
        ui.label(RichText::new(slot.place.slot).color(MUTED).small());
        ui.label("Nothing worn.");
        return;
    };
    match (slot.new.as_ref(), slot.move_at.and_then(|at| moves.get(at))) {
        (Some(new), Some(m)) => compare(ui, slot.place.slot, new, slot.worn.as_ref(), m, priced),
        _ => {
            ui.label(RichText::new(slot.place.slot).color(MUTED).small());
            describe(ui, item, None);
        }
    }
}

/// A column of the comparison: the room for an item's longest mod lines
/// without each wrapping onto three.
const COLUMN_W: f32 = 270.0;
/// The narrowest a column is worth: below it, the columns stack.
const MIN_COLUMN_W: f32 = 200.0;
/// The space between the two columns.
const GAP: f32 = 16.0;

/// What a change of item does, as the inventory's slot and the change
/// list's row both show it on hover: the new item and the one it replaces
/// side by side, each mod the other lacks marked (green "+" on the new
/// one, red "-" on the old one: what it gives, what it gives up), then
/// what the search gains by it and its price, then PoB's own comparison
/// of the build with it and without, which is what makes it better on
/// this build (Ches, 2026-12-19: "I should see a comparison of the items
/// and what makes that one better"). A unique PoB adds by name has no
/// mod lines here (PoB knows them, the app doesn't), so its column names
/// it alone and PoB's lines carry the comparison.
pub fn compare(
    ui: &mut Ui,
    slot: &str,
    new: &Shown,
    worn: Option<&Shown>,
    m: &Move,
    priced: Option<&UniquePrices>,
) {
    ui.label(RichText::new(slot).color(MUTED).small());
    // Two columns, each its own width, side by side: a tooltip's default
    // width wraps every mod line, and egui's `columns` would split the
    // tooltip's (narrow) width rather than grow it. The tooltip can't go
    // past the window it's in (the panel), so the columns share what the
    // window has; too narrow for two readable columns (seen on Ches's
    // PC: the second ran off the panel), the old item goes under the new.
    let room = ui.ctx().content_rect().width() - 40.0;
    let side_by_side = room >= 2.0 * MIN_COLUMN_W + GAP;
    let column_w = if side_by_side {
        ((room - GAP) / 2.0).min(COLUMN_W)
    } else {
        room.clamp(MIN_COLUMN_W, 2.0 * COLUMN_W)
    };
    let pick = |ui: &mut Ui| {
        ui.vertical(|ui| {
            ui.set_width(column_w);
            ui.label(RichText::new("The search's pick").color(MUTED).small());
            describe(ui, new, worn.map(|w| (w, true)));
        });
    };
    let old = |ui: &mut Ui| {
        ui.vertical(|ui| {
            ui.set_width(column_w);
            ui.label(RichText::new("Instead of").color(MUTED).small());
            match worn {
                Some(w) => describe(ui, w, Some((new, false))),
                None => {
                    ui.label(RichText::new("Nothing: the slot is empty now.").color(MUTED));
                }
            }
        });
    };
    if side_by_side {
        ui.horizontal_top(|ui| {
            pick(ui);
            // A gap, not a separator: in a row, egui's separator is a
            // vertical line as tall as the room below, and a tooltip's
            // room is the whole screen's, so it pushed everything under
            // the columns some 20,000 points down (seen on Ches's PC).
            ui.add_space(GAP);
            old(ui);
        });
    } else {
        pick(ui);
        ui.separator();
        old(ui);
    }
    if !new.mods.is_empty() && worn.is_some_and(|w| !w.mods.is_empty()) {
        ui.label(
            RichText::new("+ a mod the old item hasn't got; - one the pick hasn't")
                .color(MUTED)
                .small(),
        );
    }
    ui.add_space(4.0);
    if !m.gain.is_empty() {
        // Red only for a plain loss: with EHP beside it, less damage may be
        // just what the slider asked for.
        let colour = if m.gain.starts_with('-') && !m.gain.contains(", ") {
            BAD
        } else {
            RISING
        };
        ui.label(RichText::new(format!("The search puts it on: {}", m.gain)).color(colour));
    }
    // A bought rare's price is its listing's asking price; a unique's,
    // poe.ninja's.
    if let Some(asking) = m.listing.as_ref().and_then(|b| b.asking()) {
        ui.label(format!("Listed at {asking}"));
    } else if let (Some(p), Some(v)) = (priced, m.price) {
        ui.label(format!("About {}", p.show(v)));
    } else if priced.is_some() && m.is_bought() {
        ui.label(RichText::new("No price").color(MUTED));
    }
    let lines: Vec<(String, bool)> = m
        .lines
        .iter()
        .filter_map(|l| Some((pricer_core::optimize::tidy_line(&l.text)?, l.good)))
        .collect();
    if !lines.is_empty() {
        ui.add_space(4.0);
        ui.label(RichText::new("What it changes, by Path of Building:").color(MUTED));
        for (text, good) in lines {
            ui.label(RichText::new(text).color(if good { RISING } else { BAD }));
        }
    }
}

/// The colour of a mod line, by its kind, as the game's tooltips use:
/// the blue of a mod, the lighter one of a rune's or an enchant's.
fn mod_colour(kind: ModKind) -> Color32 {
    match kind {
        ModKind::Rune | ModKind::Enchant => Color32::from_rgb(180, 180, 255),
        ModKind::Desecrated => Color32::from_rgb(200, 120, 220),
        _ => MOD_TEXT,
    }
}

/// An item: its name and base in its rarity's colour, its sockets, then
/// its mod lines, implicits first and set off by a line. With `against`
/// (the other item, and whether this is the new one), each line the other
/// item hasn't got (by its words, not its numbers) is marked: a green
/// "+" on the new item, a red "-" on the old.
pub(super) fn describe(ui: &mut Ui, item: &Shown, against: Option<(&Shown, bool)>) {
    let colour = super::look::dress(&rarity(item.rarity.as_deref())).colour;
    ui.label(RichText::new(&item.name).color(colour).strong());
    if let Some(base) = item.base.as_deref().filter(|b| *b != item.name) {
        ui.label(RichText::new(base).color(colour));
    }
    for s in &item.sockets {
        let text = s.name.as_deref().unwrap_or("Empty socket");
        ui.label(
            RichText::new(format!("Socket: {text}"))
                .color(MUTED)
                .small(),
        );
    }
    let implicits = item
        .mods
        .iter()
        .filter(|m| m.kind == ModKind::Implicit)
        .count();
    for (i, m) in item.mods.iter().enumerate() {
        if i == implicits && implicits > 0 {
            ui.separator();
        }
        // Only when the other item's mods are known: a unique added by
        // name has none, and every line would read as missing from it.
        let mark = against
            .filter(|(other, _)| !other.mods.is_empty() && !m.on(&other.mods))
            .map(|(_, is_new)| if is_new { ("+ ", RISING) } else { ("- ", BAD) });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if let Some((sign, c)) = mark {
                ui.label(RichText::new(sign).color(c).strong());
            }
            // A skill the item grants gets the skill's icon.
            if let Some(skill) = pricer_core::items::granted_skill(&m.text) {
                let size = super::gem_icons::size_for(ui, egui::TextStyle::Body);
                super::gem_icons::paint_skill(ui, skill, size);
                ui.add_space(3.0);
            }
            ui.label(RichText::new(&m.text).color(mod_colour(m.kind)));
        });
    }
}

#[cfg(test)]
mod badge_tests {
    use super::badge_lines;

    /// A badge fits its slot: each number its own short line.
    #[test]
    fn a_gain_of_two_numbers_is_two_short_lines() {
        assert_eq!(badge_lines("+39.6%, EHP -16.1%"), ["+40%", "EHP -16%"]);
        assert_eq!(badge_lines("+0.2%, EHP 0%"), ["0%", "EHP 0%"]);
        assert_eq!(
            badge_lines("set 1 +4.2%, set 2 0%, EHP +3.0%"),
            ["set 1 +4%", "set 2 0%", "EHP +3%"]
        );
        // One number stays as it was.
        assert_eq!(badge_lines("+39.6%"), ["+39.6%"]);
        assert_eq!(
            badge_lines("+5.0% damage, EHP 0%"),
            ["+5.0% damage", "EHP 0%"]
        );
    }
}
