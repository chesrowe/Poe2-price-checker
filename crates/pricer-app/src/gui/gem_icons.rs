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
