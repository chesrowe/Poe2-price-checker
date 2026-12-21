//! The Skill rotation window's pack layout: where the enemies stand
//! (a preset and a spacing), and a picture of it, a grid of 1 m squares
//! with you and the enemies as dots and a step's area drawn round the
//! main target (Ches asked, 2026-12-20: "literally just a simple 2D grid
//! with dots that can represent enemies and the player").
//!
//! Only a picture: the play-out is `pricer_core::rotation`'s, on the
//! same positions (`pricer_core::pack_layout`).

use eframe::egui::{self, Color32, Pos2, RichText, Sense, Stroke, Ui, pos2, vec2};
use pricer_core::pack_layout::{self, Layout, PLAYER, Point, Preset, SPACING_RANGE};
use pricer_core::rotation::{PACK_MAX, Rotation};

use super::panel::MUTED;

/// You, the enemies, the main target's ring, an area, the grid's lines.
const PLAYER_DOT: Color32 = Color32::from_rgb(110, 170, 240);
const ENEMY_DOT: Color32 = Color32::from_rgb(200, 90, 80);
const ENEMY_REACHED: Color32 = Color32::from_rgb(250, 150, 90);
const MAIN_RING: Color32 = Color32::from_rgb(232, 196, 104);
/// The tough enemy (a rare's yellow), drawn larger.
const TOUGH_DOT: Color32 = Color32::from_rgb(240, 210, 80);
const AREA: Color32 = Color32::from_rgba_premultiplied(60, 50, 20, 60);
const AREA_EDGE: Color32 = Color32::from_rgb(232, 196, 104);
const GRID: Color32 = Color32::from_rgb(45, 46, 54);
const GRID_BACK: Color32 = Color32::from_rgb(24, 25, 30);

/// The picture's side, in points.
pub(super) const SIDE: f32 = 190.0;

/// What the layout picker offers: one target, each preset, and (only for
/// a rotation kept before the grid) its pack on one spot.
fn label_of(rotation: &Rotation) -> String {
    match rotation.layout {
        Some(l) => l.preset.label(),
        None if rotation.pack() > 1 => format!("{} enemies on one spot", rotation.pack()),
        None => Preset::BossAlone.label(),
    }
}

/// The layout picker and its Spacing. Returns whether the rotation
/// changed.
pub fn picker(ui: &mut Ui, rotation: &mut Rotation) -> bool {
    let mut edited = false;
    ui.horizontal(|ui| {
        ui.label("Where the enemies stand:").on_hover_text(
            "Dots on a grid in metres. Each step reaches the enemies within its area \
             (Path of Building's radius, your area modifiers counted) round the main target, \
             the enemy nearest you; Plague Burst and Herald of Plague round the enemy that \
             dies, Whispers of the Damned round you. So increased Area of Effect counts.",
        );
        egui::ComboBox::from_id_salt("rotation-layout")
            .selected_text(label_of(rotation))
            .show_ui(ui, |ui| {
                for p in Preset::OFFERED {
                    let on = rotation.layout.map(|l| l.preset) == Some(p)
                        || (p == Preset::BossAlone
                            && rotation.layout.is_none()
                            && rotation.pack() <= 1);
                    let text = format!(
                        "{} ({})",
                        p.label(),
                        match Layout::of(p).count() {
                            1 => "1 enemy".to_owned(),
                            n => format!("{n} enemies"),
                        }
                    );
                    if ui.selectable_label(on, text).clicked() && !on {
                        let spacing = rotation.layout.map_or(1.0, |l| l.spacing);
                        rotation.layout = Some(Layout { preset: p, spacing });
                        edited = true;
                    }
                }
                // A rotation kept before the grid: its pack on one spot,
                // offered back once another layout is picked.
                if rotation.pack > 1 {
                    let on = rotation.layout.is_none();
                    let text = format!(
                        "{} enemies on one spot (reached by count, as before)",
                        rotation.pack
                    );
                    if ui.selectable_label(on, text).clicked() && !on {
                        rotation.layout = None;
                        edited = true;
                    }
                }
            });
    });
    match rotation.layout {
        // A real layout: its spacing.
        Some(mut l) if l.count() > 1 => {
            ui.horizontal(|ui| {
                ui.label("Spacing:").on_hover_text(
                    "Stretches the gaps between the enemies: 2 doubles them, 0.5 halves them",
                );
                let mut s = l.spacing;
                if ui
                    .add(
                        egui::Slider::new(&mut s, SPACING_RANGE.0..=SPACING_RANGE.1)
                            .step_by(0.05)
                            .suffix("x"),
                    )
                    .changed()
                {
                    l.spacing = s;
                    rotation.layout = Some(l);
                    edited = true;
                }
            });
        }
        Some(_) => {}
        // A pack on one spot (kept before the grid): its size, as before.
        None if rotation.pack > 1 => {
            ui.horizontal(|ui| {
                let n = rotation.pack();
                ui.label("Enemies on the spot:");
                if ui.small_button("Fewer").clicked() && n > 1 {
                    rotation.pack = n - 1;
                    edited = true;
                }
                ui.label(n.to_string());
                if ui.small_button("More").clicked() && n < PACK_MAX {
                    rotation.pack = n + 1;
                    edited = true;
                }
            });
        }
        None => {}
    }
    edited
}

/// The picture: the layout's grid in metres, you and the enemies, and
/// `area` (a step's name and radius) drawn round the main target, the
/// enemies inside it lit. `tough`: the main target is the pack's tough
/// one ([`Rotation::tough`]), drawn larger in a rare's yellow (it stands
/// where the main target of a fresh pack does: the play-out's rule).
/// `reaches`: for a step with no area, how many enemies it reached a use
/// (the main target and those nearest it are lit), so the grid shows
/// the step whose card was clicked even when it hits by count (Ches,
/// 2026-12-21: the grid should show the picked step's state).
pub fn picture(
    ui: &mut Ui,
    layout: Layout,
    area: Option<(&str, f64)>,
    reaches: Option<f64>,
    tough: bool,
) {
    let enemies = layout.enemies();
    let main = pack_layout::main_target(&enemies, |_| true);
    // What to show: you, every enemy, and the area, with a metre round.
    let mut lo = PLAYER;
    let mut hi = PLAYER;
    let mut take = |p: Point, r: f64| {
        lo.x = lo.x.min(p.x - r);
        lo.y = lo.y.min(p.y - r);
        hi.x = hi.x.max(p.x + r);
        hi.y = hi.y.max(p.y + r);
    };
    for p in &enemies {
        take(*p, 1.0);
    }
    take(PLAYER, 1.0);
    if let (Some(m), Some((_, r))) = (main, area) {
        take(enemies[m], r + 0.3);
    }
    let span = (hi.x - lo.x).max(hi.y - lo.y).max(4.0);
    let mid = Point::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0);
    let (rect, _) = ui.allocate_exact_size(vec2(SIDE, SIDE), Sense::hover());
    let painter = ui.painter_at(rect);
    let scale = SIDE / span as f32;
    // Metres to the picture: +y (away from you) goes up the picture.
    let to = |p: Point| -> Pos2 {
        pos2(
            rect.center().x + (p.x - mid.x) as f32 * scale,
            rect.center().y - (p.y - mid.y) as f32 * scale,
        )
    };
    painter.rect_filled(rect, 4.0, GRID_BACK);
    // A line every metre.
    let half = span / 2.0;
    let mut x = (mid.x - half).floor();
    while x <= mid.x + half {
        let a = to(Point::new(x, mid.y - half));
        let b = to(Point::new(x, mid.y + half));
        painter.line_segment([a, b], Stroke::new(1.0, GRID));
        x += 1.0;
    }
    let mut y = (mid.y - half).floor();
    while y <= mid.y + half {
        let a = to(Point::new(mid.x - half, y));
        let b = to(Point::new(mid.x + half, y));
        painter.line_segment([a, b], Stroke::new(1.0, GRID));
        y += 1.0;
    }
    let reached: Vec<usize> = match (main, area, reaches) {
        (Some(m), Some((_, r)), _) => pack_layout::within(&enemies, enemies[m], r),
        // By count: the nearest to the main target (itself first), as
        // `within` orders them, taking every enemy and keeping the first
        // `n` (a use's average, rounded).
        (Some(m), None, Some(n)) => {
            let mut all = pack_layout::within(&enemies, enemies[m], f64::INFINITY);
            all.truncate(n.round().max(0.0) as usize);
            all
        }
        _ => Vec::new(),
    };
    if let (Some(m), Some((_, r))) = (main, area) {
        let c = to(enemies[m]);
        painter.circle_filled(c, r as f32 * scale, AREA);
        painter.circle_stroke(c, r as f32 * scale, Stroke::new(1.5, AREA_EDGE));
    }
    let dot = (0.22 * scale).clamp(3.0, 7.0);
    for (k, p) in enemies.iter().enumerate() {
        let is_tough = tough && Some(k) == main;
        let colour = if is_tough {
            TOUGH_DOT
        } else if reached.contains(&k) {
            ENEMY_REACHED
        } else {
            ENEMY_DOT
        };
        let size = if is_tough { dot * 1.6 } else { dot };
        painter.circle_filled(to(*p), size, colour);
        if Some(k) == main {
            painter.circle_stroke(to(*p), size + 2.5, Stroke::new(1.5, MAIN_RING));
        }
    }
    painter.circle_filled(to(PLAYER), dot, PLAYER_DOT);
    let note = match area {
        Some((name, r)) => format!(
            "1 m squares · you in blue · {name}: {r:.1} m round the main target (ringed), {} of {} reached",
            reached.len(),
            enemies.len()
        ),
        None if !reached.is_empty() => format!(
            "1 m squares · you in blue · the main target ringed · {} of {} reached",
            reached.len(),
            enemies.len()
        ),
        None => "1 m squares · you in blue · the main target ringed".to_owned(),
    };
    let note = if tough {
        format!("{note} · the tough one large and yellow")
    } else {
        note
    };
    ui.label(RichText::new(note).small().color(MUTED));
}
