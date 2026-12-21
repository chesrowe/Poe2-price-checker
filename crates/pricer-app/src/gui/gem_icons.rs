//! Gems' pictures beside their names in the PoB windows (Skills, its
//! support list, the optimizer's results): the game's own art
//! (`pricer_core::items::gem_art`), extracted into the cache by the
//! worker the first time a window shows the gem. Other items' pictures
//! (the optimizer's inventory: gear, runes) come the same way
//! ([`art_texture`]).
//!
//! Every window draws through [`show`]; the app hands what was asked for
//! to the worker ([`take_wanted`]) once a frame. Pictures are kept as
//! textures here, so the windows need nothing passed in.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

use eframe::egui::{self, Ui};

#[derive(Default)]
struct State {
    /// A picture's texture, or `None` for one that didn't read.
    loaded: HashMap<String, Option<egui::TextureHandle>>,
    /// Pictures asked of the worker once already.
    asked: HashSet<String>,
    /// Pictures to ask for.
    wanted: Vec<String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Where the pictures are kept (the app's cache folder); set once.
pub fn set_cache_dir(dir: PathBuf) {
    _ = CACHE_DIR.set(dir);
}

/// The pictures windows asked for since the last call, for the worker to
/// extract.
pub fn take_wanted() -> Vec<String> {
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    std::mem::take(&mut state.get_or_insert_with(State::default).wanted)
}

/// The pictures drawn so far, for the harness: each one's art path, and
/// those asked for that the cache still lacks.
pub fn state() -> serde_json::Value {
    let guard = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(state) = guard.as_ref() else {
        return serde_json::json!({ "shown": [], "asked": [], "from_game": from_game() });
    };
    let mut shown: Vec<&String> = state
        .loaded
        .iter()
        .filter(|(_, t)| t.is_some())
        .map(|(art, _)| art)
        .collect();
    shown.sort();
    let mut asked: Vec<&String> = state.asked.iter().collect();
    asked.sort();
    serde_json::json!({ "shown": shown, "asked": asked, "from_game": from_game() })
}

/// Whether the game's tables gave the pictures (not only EE2's list).
fn from_game() -> bool {
    pricer_core::items::gem_art_from_game() > 0
}

/// Forgets what was loaded or asked (the game's files were read again).
pub fn forget() {
    *STATE.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// The gem's picture, `size` points square, or the same space left empty
/// while it isn't extracted yet (or the gem has none), so rows line up.
pub fn show(ui: &mut Ui, name: &str, size: f32) {
    let size = egui::vec2(size, size);
    match texture(ui.ctx(), name) {
        Some(t) => {
            ui.add(egui::Image::new(&t).fit_to_exact_size(size));
        }
        None => {
            ui.allocate_space(size);
        }
    }
}

/// A gem in its socket, as the game's skill menu shows a skill's
/// supports: the picture on a dark round socket, dimmed when the gem is
/// off. The response, for its hover text.
pub fn socket(ui: &mut Ui, name: &str, size: f32, on: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let ring = if on {
            egui::Color32::from_rgb(120, 104, 78)
        } else {
            egui::Color32::from_gray(70)
        };
        painter.circle(
            rect.center(),
            size / 2.0,
            egui::Color32::from_rgb(18, 16, 14),
            egui::Stroke::new(1.5, ring),
        );
        if let Some(t) = texture(ui.ctx(), name) {
            let tint = if on {
                egui::Color32::WHITE
            } else {
                egui::Color32::from_white_alpha(70)
            };
            egui::Image::new(&t)
                .tint(tint)
                .paint_at(ui, rect.shrink(size * 0.08));
        }
    }
    response
}

/// The gem's picture painted into `rect` (nothing while it isn't
/// extracted yet), tinted.
pub fn paint(ui: &Ui, name: &str, rect: egui::Rect, tint: egui::Color32) {
    if let Some(t) = texture(ui.ctx(), name) {
        egui::Image::new(&t).tint(tint).paint_at(ui, rect);
    }
}

fn texture(ctx: &egui::Context, name: &str) -> Option<egui::TextureHandle> {
    art_texture(ctx, &pricer_core::items::gem_art(name)?)
}

// Skills by name, wherever a window mentions one (Ches, 2026-12-21:
// "anywhere a skill is mentioned, that skill's icon should be drawn").
//
// Why a separate lookup from `texture`: a gem's picture is found by the
// gem's exact name, but windows name skills as Path of Building does
// ("Viper Strike", "Raise Zombie: Slam", a skill an item or the
// ascendancy grants that has no gem at all). `pricer_core::items::skill_art`
// takes the gem's picture first (the one the Skills window already shows,
// so a skill looks the same everywhere) and the game's own skill-bar icon
// for the rest, trimming PoB's part names.

/// The skill's icon, once extracted.
pub fn skill_texture(ctx: &egui::Context, name: &str) -> Option<egui::TextureHandle> {
    art_texture(ctx, &pricer_core::items::skill_art(name)?)
}

/// The skill's icon as an atom, `size` points square, for egui's widgets
/// that take atoms (buttons, selectable rows, a drop-down's shown text):
/// `ui.selectable_label(on, (skill_atom(name, 16.0), name))`.
///
/// The atom always takes its space, drawn or not, so rows line up and a
/// row doesn't jump sideways the frame its picture arrives from the
/// worker. The texture is looked up while painting (not now), because
/// the atom is built before the `Ui` it lands in hands out its context.
pub fn skill_atom<'a>(name: &str, size: f32) -> egui::Atom<'a> {
    let name = name.to_owned();
    egui::Atom::paint(egui::vec2(size, size), move |ui, args| {
        if let Some(t) = skill_texture(ui.ctx(), &name) {
            egui::Image::new(&t).paint_at(ui, args.rect);
        }
    })
}

/// The icon size that sits on a line of `text`'s size: a little taller
/// than the letters, as the game's own skill names sit beside their icons.
pub fn size_for(ui: &Ui, style: egui::TextStyle) -> f32 {
    (ui.text_style_height(&style) * 1.25).round()
}

/// A skill's icon, then `text` (usually the skill's name; any words around
/// it are the caller's), on one line. The label's response, for hover text.
pub fn skill_label(ui: &mut Ui, name: &str, text: impl Into<egui::WidgetText>) -> egui::Response {
    let text = text.into();
    let size = size_for(ui, egui::TextStyle::Body);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        paint_skill(ui, name, size);
        ui.label(text)
    })
    .inner
}

/// A small-text [`skill_label`] (the size most windows' lists use).
pub fn skill_label_small(
    ui: &mut Ui,
    name: &str,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    let text = text.into();
    let size = size_for(ui, egui::TextStyle::Small);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        paint_skill(ui, name, size);
        ui.label(text)
    })
    .inner
}

/// Only the skill's icon, `size` points square, its space taken either way.
pub fn paint_skill(ui: &mut Ui, name: &str, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    if let Some(t) = skill_texture(ui.ctx(), name) {
        egui::Image::new(&t).paint_at(ui, rect);
    }
}

/// Any item picture from the game's files (`Art/2DItems/...dds`: an item,
/// a rune...), once the worker has extracted it; asked for the first time
/// it's wanted.
pub fn art_texture(ctx: &egui::Context, art: &str) -> Option<egui::TextureHandle> {
    let art = art.to_owned();
    let cache = CACHE_DIR.get()?;
    let mut guard = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let state = guard.get_or_insert_with(State::default);
    if let Some(loaded) = state.loaded.get(&art) {
        return loaded.clone();
    }
    let path = crate::icons::item_file(cache, &art);
    if !path.is_file() {
        if state.asked.insert(art.clone()) {
            state.wanted.push(art);
        }
        return None;
    }
    let texture = std::fs::read(&path)
        .ok()
        .and_then(|bytes| super::textures::decode_png(&bytes).ok())
        .map(|image| ctx.load_texture(format!("gem-{art}"), image, egui::TextureOptions::LINEAR));
    state.loaded.insert(art, texture.clone());
    texture
}

// Enemy debuffs' symbols (Ches, 2026-12-21: "Debuffs put on enemies
// should draw that debuff's symbol"): the game's own buff icons, which
// `pricer_core::debuffs` names. They come through the same worker and
// cache as every other picture here ([`art_texture`]).

/// A debuff's symbol as an atom, `size` points square, its space taken
/// either way (see [`skill_atom`]).
pub fn debuff_atom<'a>(debuff: &'static pricer_core::debuffs::Debuff, size: f32) -> egui::Atom<'a> {
    egui::Atom::paint(egui::vec2(size, size), move |ui, args| {
        if let Some(t) = art_texture(ui.ctx(), debuff.art) {
            egui::Image::new(&t).paint_at(ui, args.rect);
        }
    })
}

/// Only a debuff's symbol, `size` points square; its name on hover.
pub fn paint_debuff(ui: &mut Ui, debuff: &'static pricer_core::debuffs::Debuff, size: f32) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    if let Some(t) = art_texture(ui.ctx(), debuff.art) {
        egui::Image::new(&t).paint_at(ui, rect);
    }
    response.on_hover_text(debuff.name);
}

/// `text` with the symbol of each debuff it names before it ("Poisoned,
/// Shocked": both symbols, then the words), sized for `style`. Text that
/// names none is a plain label. The label's response, for hover text.
pub fn debuff_label(
    ui: &mut Ui,
    text: impl Into<egui::WidgetText>,
    style: egui::TextStyle,
) -> egui::Response {
    let text = text.into();
    let found = pricer_core::debuffs::find_all(text.text());
    if found.is_empty() {
        return ui.label(text);
    }
    let size = size_for(ui, style);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for d in found {
            paint_debuff(ui, d, size);
        }
        ui.label(text)
    })
    .inner
}

/// The debuff `words` name's symbol as an atom, or nothing: for a
/// checkbox or a drop-down row whose words may name one
/// (`ui.checkbox(&mut on, (debuff_atoms("Turns poison Necrotic", 16.0), text))`).
pub fn debuff_atoms<'a>(words: &str, size: f32) -> egui::Atoms<'a> {
    let mut atoms = egui::Atoms::default();
    if let Some(d) = pricer_core::debuffs::find(words) {
        atoms.push_right(debuff_atom(d, size));
    }
    atoms
}
