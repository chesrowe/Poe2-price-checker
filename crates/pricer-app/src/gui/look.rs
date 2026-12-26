//! The game's look (`game_look`): its fonts for the panel's text, and its
//! tooltip header bars and separators, as `game_ui` extracts them into the
//! cache. Without them (not extracted yet, no install, or `game_look` off)
//! the panel keeps egui's fonts and plain lines.
//!
//! The art is loaded once ([`load`]) and handed to what is drawn through the
//! context ([`set_art`], [`set_dress`]), so the panel's and the Market's
//! functions draw a separator in the item's colours (the Market's: currency)
//! without being handed anything.
//!
//! Any other piece of the game's art (a button, a tab, a frame, an icon) is
//! drawn by its name in `ui_art.txt`: [`paint_piece`], [`art_icon`] and
//! [`art_button`]. Each draws nothing without the game's look, and says so,
//! so the caller draws its plain self instead.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use eframe::egui::{self, Color32, FontFamily, Rect, Ui, pos2, vec2};
use pricer_core::item::{ParsedItem, Rarity};

use super::textures::png_rgba;
use crate::{game_ui, ui_art};

/// The family item names are written in: Fontin SmallCaps, or the usual
/// font without it. Always defined ([`set_fonts`]).
pub fn small_caps() -> FontFamily {
    FontFamily::Name("smallcaps".into())
}

/// Sets the fonts: the game's when `on` and extracted, else egui's. All
/// text is Fontin SmallCaps, as the game's labels, buttons and item names
/// are (its plain Fontin, the "Normal" font, was tried and looked less
/// like the game). Fontin's letters are small for their size, so they are
/// drawn a little larger to match egui's. Gives whether the game's font is
/// used.
pub fn set_fonts(ctx: &egui::Context, cache_dir: &Path, on: bool) -> bool {
    let mut fonts = egui::FontDefinitions::default();
    let game = on
        .then(|| std::fs::read(game_ui::font_file(cache_dir, "fontin-smallcaps")).ok())
        .flatten();
    let used = game.is_some();
    if let Some(bytes) = game {
        let mut data = egui::FontData::from_owned(bytes);
        data.tweak.scale = 1.12;
        fonts
            .font_data
            .insert("fontin-smallcaps".to_owned(), Arc::new(data));
        // egui's own fonts stay behind for what Fontin lacks (arrows, ✓).
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "fontin-smallcaps".to_owned());
    }
    let proportional = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    fonts.families.insert(small_caps(), proportional);
    ctx.set_fonts(fonts);
    // Small capitals at egui's small size (9 points) were hard to read, and
    // the hints and headings of every screen are written in it.
    let small = if used { 10.5 } else { 9.0 };
    ctx.all_styles_mut(|style| {
        style
            .text_styles
            .insert(egui::TextStyle::Small, egui::FontId::proportional(small));
    });
    used
}

/// A header bar's three pieces.
struct Bar {
    left: egui::TextureHandle,
    middle: egui::TextureHandle,
    right: egui::TextureHandle,
}

/// The game's close button: as drawn, under the pointer, pressed.
struct Close {
    normal: egui::TextureHandle,
    hover: egui::TextureHandle,
    down: egui::TextureHandle,
}

/// The game's tooltip art, loaded.
pub struct Art {
    bars: HashMap<&'static str, Bar>,
    separators: HashMap<&'static str, egui::TextureHandle>,
    /// None when it couldn't be taken: the plain x stays.
    close: Option<Close>,
    /// The HUD's menu button, in the close button's states (None: the
    /// menu button keeps its plain look).
    menu: Option<Close>,
    /// The ornate frame the HUD draws around its menu button.
    menu_surround: Option<egui::TextureHandle>,
    /// The game's options gear (None: the Market's gear is a plain one).
    options: Option<Close>,
    /// The square slot the crafting simulator's pictures sit in.
    slot: Option<egui::TextureHandle>,
    /// The inventory's equipment panel (its slots' frames painted in), the
    /// frame its flasks and charms sit in, and an empty socket: the build
    /// optimizer's inventory.
    inventory: Option<egui::TextureHandle>,
    potions: Option<egui::TextureHandle>,
    socket: Option<egui::TextureHandle>,
    /// The skill menu's pieces that were taken ([`game_ui::SKILL_PIECES`]).
    skill: HashMap<&'static str, egui::TextureHandle>,
    /// Where the pieces of the list are, and those drawn so far, by their
    /// file's name (`None`: not there). Each is loaded when it is first
    /// drawn: the list has hundreds, and a window uses a few.
    cache_dir: PathBuf,
    pieces: Mutex<HashMap<String, Option<egui::TextureHandle>>>,
}

/// Loads the tooltip art from the cache, if `on` and every piece is there.
pub fn load(ctx: &egui::Context, cache_dir: &Path, on: bool) -> Option<Arc<Art>> {
    if !on {
        return None;
    }
    let texture = |name: String, file: PathBuf| texture(ctx, name, &file);
    let mut bars = HashMap::new();
    for kind in game_ui::HEADERS {
        let [left, middle, right] = game_ui::PARTS.map(|part| {
            texture(
                format!("header-{kind}-{part}"),
                game_ui::header_file(cache_dir, kind, part),
            )
        });
        bars.insert(
            kind,
            Bar {
                left: left?,
                middle: middle?,
                right: right?,
            },
        );
    }
    let mut separators = HashMap::new();
    for kind in game_ui::SEPARATORS {
        let file = game_ui::separator_file(cache_dir, kind);
        separators.insert(kind, texture(format!("separator-{kind}"), file)?);
    }
    let [normal, hover, down] = game_ui::CLOSE_STATES.map(|state| {
        texture(
            format!("close-{state}"),
            game_ui::close_file(cache_dir, state),
        )
    });
    let close = states(normal, hover, down);
    let [normal, hover, down] = game_ui::MENU_STATES.map(|(state, _)| {
        texture(
            format!("menu-{state}"),
            game_ui::menu_file(cache_dir, state),
        )
    });
    let menu = states(normal, hover, down);
    let menu_surround = texture(
        "menu-surround".to_owned(),
        game_ui::menu_surround_file(cache_dir),
    );
    let [normal, hover, down] = game_ui::OPTIONS_STATES.map(|state| {
        texture(
            format!("options-{state}"),
            game_ui::options_file(cache_dir, state),
        )
    });
    let options = states(normal, hover, down);
    let slot = texture("slot".to_owned(), game_ui::slot_file(cache_dir));
    let [inventory, potions, socket] = game_ui::INVENTORY_ART.map(|(name, _)| {
        texture(
            format!("inventory-{name}"),
            game_ui::inventory_file(cache_dir, name),
        )
    });
    let skill = game_ui::SKILL_PIECES
        .iter()
        .filter_map(|&piece| {
            let file = game_ui::skill_file(cache_dir, piece);
            Some((piece, texture(format!("skill-{piece}"), file)?))
        })
        .collect();
    Some(Arc::new(Art {
        bars,
        separators,
        close,
        menu,
        menu_surround,
        options,
        slot,
        inventory,
        potions,
        socket,
        skill,
        cache_dir: cache_dir.to_owned(),
        pieces: Mutex::default(),
    }))
}

/// A picture of the cache as a texture (`None`: not there, or not a picture).
fn texture(ctx: &egui::Context, name: String, file: &Path) -> Option<egui::TextureHandle> {
    let bytes = std::fs::read(file).ok()?;
    let ([w, h], rgba) = png_rgba(&bytes)
        .inspect_err(|e| tracing::warn!(file = %file.display(), error = %e, "bad game art"))
        .ok()?;
    let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
    Some(ctx.load_texture(name, image, egui::TextureOptions::LINEAR))
}

/// A button's three states, if all were loaded.
fn states(
    normal: Option<egui::TextureHandle>,
    hover: Option<egui::TextureHandle>,
    down: Option<egui::TextureHandle>,
) -> Option<Close> {
    Some(Close {
        normal: normal?,
        hover: hover?,
        down: down?,
    })
}

/// How an item is dressed: its header bar, separator and name colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dress {
    /// The header for a one-line name (`<kind>`, or `<kind>singleline` for
    /// a rare or unique).
    pub bar: &'static str,
    /// The header for a name over a base type (rares and uniques).
    pub two_line_bar: &'static str,
    pub separator: &'static str,
    pub colour: Color32,
}

/// The game's colours and art for each rarity.
pub fn dress(rarity: &Rarity) -> Dress {
    let (bar, two_line_bar, separator, colour) = match rarity {
        Rarity::Unique => ("uniquesingleline", "unique", "unique", (175, 96, 37)),
        Rarity::Rare => ("raresingleline", "rare", "rare", (255, 255, 119)),
        Rarity::Magic => ("magic", "magic", "magic", (136, 136, 255)),
        Rarity::Normal => ("white", "white", "white", (200, 200, 200)),
        Rarity::Gem => ("gem", "gem", "gem", (27, 162, 155)),
        _ => ("currency", "currency", "currency", (170, 158, 130)),
    };
    Dress {
        bar,
        two_line_bar,
        separator,
        colour: Color32::from_rgb(colour.0, colour.1, colour.2),
    }
}

/// What is drawn with: the art, and the dress of what is shown.
#[derive(Clone)]
struct Frame {
    art: Arc<Art>,
    dress: Dress,
}

fn art_id() -> egui::Id {
    egui::Id::unique("game look art")
}

fn dress_id() -> egui::Id {
    egui::Id::unique("game look dress")
}

/// Hands the art to everything drawn from now on (none: the plain look).
pub fn set_art(ctx: &egui::Context, art: Option<&Arc<Art>>) {
    ctx.data_mut(|d| {
        if let Some(art) = art {
            d.insert_temp(art_id(), Arc::clone(art));
        } else {
            d.remove::<Arc<Art>>(art_id());
        }
    });
}

/// Dresses what is drawn next for `item` (none: as currency, the Market's).
pub fn set_dress(ctx: &egui::Context, item: Option<&ParsedItem>) {
    let dress = dress(item.map_or(&Rarity::Currency, |i| &i.rarity));
    ctx.data_mut(|d| d.insert_temp(dress_id(), dress));
}

/// Draws `add` dressed for `rarity` (the crafting simulator's item), then
/// puts the dress back as it was.
pub fn with_dress<R>(ui: &mut Ui, rarity: &Rarity, add: impl FnOnce(&mut Ui) -> R) -> R {
    let before = ui.ctx().data(|d| d.get_temp::<Dress>(dress_id()));
    let ctx = ui.ctx().clone();
    ctx.data_mut(|d| d.insert_temp(dress_id(), dress(rarity)));
    let out = add(ui);
    ctx.data_mut(|d| match before {
        Some(b) => {
            d.insert_temp(dress_id(), b);
        }
        None => d.remove::<Dress>(dress_id()),
    });
    out
}

fn frame(ctx: &egui::Context) -> Option<Frame> {
    ctx.data(|d| {
        Some(Frame {
            art: d.get_temp::<Arc<Art>>(art_id())?,
            dress: d
                .get_temp::<Dress>(dress_id())
                .unwrap_or(dress(&Rarity::Currency)),
        })
    })
}

/// The dress of what is drawn, when the game's art is there.
pub fn current(ctx: &egui::Context) -> Option<Dress> {
    frame(ctx).map(|f| f.dress)
}

/// A piece of the game's skill menu ([`game_ui::SKILL_PIECES`]), when the
/// game's look is on and it was taken.
pub fn skill_piece(ctx: &egui::Context, piece: &str) -> Option<egui::TextureHandle> {
    frame(ctx)?.art.skill.get(piece).cloned()
}

/// One file of a piece of the list, loaded the first time it is drawn.
fn piece_file(
    ctx: &egui::Context,
    art: &Art,
    piece: &str,
    state: &str,
    part: &str,
) -> Option<egui::TextureHandle> {
    let name = ui_art::file_name(piece, state, part);
    // Not held while the file is read: loading a texture takes a lock of
    // egui's, and two locks taken in turn can wait for each other.
    let known = {
        let pieces = art.pieces.lock().unwrap_or_else(PoisonError::into_inner);
        pieces.get(&name).cloned()
    };
    known.unwrap_or_else(|| {
        let loaded = texture(
            ctx,
            format!("piece-{name}"),
            &game_ui::piece_file(&art.cache_dir, &name),
        );
        let mut pieces = art.pieces.lock().unwrap_or_else(PoisonError::into_inner);
        pieces.insert(name, loaded.clone());
        loaded
    })
}

/// A piece of the list as it is drawn over `size`: each file and where it
/// goes. `None` unless all of them are there, so never half a piece.
fn piece_slices(
    ctx: &egui::Context,
    art: &Art,
    piece: &ui_art::Piece,
    state: &str,
    size: egui::Vec2,
) -> Option<Vec<(egui::TextureHandle, ui_art::Slice)>> {
    let state = piece.state(state);
    let file = |part: &str| piece_file(ctx, art, piece.name, state, part);
    let pixels = |part: &str| file(part).map(|t| t.resolution().map(|v| v as f32));
    ui_art::slices(piece.shape, size.into(), pixels)?
        .into_iter()
        .map(|slice| Some((file(slice.part)?, slice)))
        .collect()
}

/// Paints the piece `name` of the game's art (`ui_art.txt`) over `rect`, in
/// its look `state` (`normal`, `hover`, `down`, `on`, `off`...; one it
/// lacks: the nearest it has). A bar, a frame or a tab keeps its ends and
/// corners and stretches between them; a plain picture is stretched to
/// `rect`, so give it one of its own shape. `tint` colours it
/// (`Color32::WHITE`: as it is). False, with nothing painted, without the
/// game's look or the piece.
pub fn paint_piece(ui: &Ui, name: &str, state: &str, rect: Rect, tint: Color32) -> bool {
    let Some(f) = frame(ui.ctx()) else {
        return false;
    };
    let Some(piece) = ui_art::piece(name) else {
        // A name mistyped in the code: the harness's log check sees it.
        tracing::error!(name, "no such piece in ui_art.txt");
        return false;
    };
    let Some(slices) = piece_slices(ui.ctx(), &f.art, piece, state, rect.size()) else {
        return false;
    };
    for (texture, slice) in slices {
        let [x, y, w, h] = slice.to;
        let [u0, v0, u1, v1] = slice.from;
        ui.painter().image(
            texture.id(),
            Rect::from_min_size(rect.min + vec2(x, y), vec2(w, h)),
            Rect::from_min_max(pos2(u0, v0), pos2(u1, v1)),
            tint,
        );
    }
    true
}

/// The icon `name` of the game's art, `side` points square. Nothing, and no
/// room taken, without it: what it stands for is always in words beside it.
pub fn art_icon(ui: &mut Ui, name: &str, side: f32) -> Option<egui::Response> {
    // Asked for before the room is taken, so a missing one leaves no hole.
    let f = frame(ui.ctx())?;
    let size = vec2(side, side);
    piece_slices(ui.ctx(), &f.art, ui_art::piece(name)?, "normal", size)?;
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    paint_piece(ui, name, "normal", rect, Color32::WHITE);
    Some(response)
}

/// A button of the game's art: the piece `plate` over `size`, brighter under
/// the pointer and darker while pressed, with the icon `icon` on it, or else
/// `label` written on it if there is room for words (`button`; a round or
/// square plate says it by its picture). `label` is its name for screen
/// readers and the harness either way. `None` without the art: draw egui's
/// own button instead.
pub fn art_button(
    ui: &mut Ui,
    plate: &str,
    icon: Option<&str>,
    size: egui::Vec2,
    label: &str,
) -> Option<egui::Response> {
    let f = frame(ui.ctx())?;
    let piece = ui_art::piece(plate)?;
    piece_slices(ui.ctx(), &f.art, piece, "normal", size)?;
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let on = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, label));
    let state = if response.is_pointer_button_down_on() {
        "down"
    } else if response.hovered() {
        "hover"
    } else {
        "normal"
    };
    // Dimmed while it can't be pressed, as egui dims its own.
    let tint = if on {
        Color32::WHITE
    } else {
        Color32::from_gray(110)
    };
    paint_piece(ui, plate, state, rect, tint);
    if let Some(icon) = icon {
        let side = rect.width().min(rect.height());
        let at = Rect::from_center_size(rect.center(), vec2(side, side));
        paint_piece(ui, icon, state, at, tint);
    } else if piece.shape != ui_art::Shape::Picture {
        // The game's own colour for a button's words.
        let colour = Color32::from_rgb(186, 173, 134).gamma_multiply(if on { 1.0 } else { 0.5 });
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::TextStyle::Button.resolve(ui.style()),
            colour,
        );
    }
    Some(response)
}

/// A window's main button ("Find improvements"): the game's green one, as
/// wide as `label` needs, or `plain` without its art. Greyed out unless
/// `enabled`.
pub fn main_button(
    ui: &mut Ui,
    enabled: bool,
    label: &str,
    plain: egui::Button<'_>,
) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let words = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::WHITE)
        .size();
    // The plate's ornate ends are some 14 points each at this height.
    let size = vec2(words.x + 44.0, 32.0);
    ui.add_enabled_ui(enabled, |ui| {
        art_button(ui, "button-green", None, size, label).unwrap_or_else(|| ui.add(plain))
    })
    .inner
}

/// The background of the windows, and of what is sunk into it (a text box,
/// a list) or stands out of it: the game's near-black browns, not egui's
/// greys, which looked cold beside its art.
pub const GROUND: Color32 = Color32::from_rgb(24, 21, 18);
/// Behind a window's tabs: darker, so that the open one stands out.
pub const TAB_GROUND: Color32 = Color32::from_rgb(17, 15, 13);
/// The game's own colour of a window's title.
pub const TITLE: Color32 = Color32::from_rgb(231, 180, 120);

/// The colours egui draws every window's plain widgets in.
pub fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.panel_fill = GROUND;
    v.window_fill = GROUND;
    v.window_stroke.color = Color32::from_rgb(74, 60, 40);
    v.extreme_bg_color = Color32::from_rgb(12, 11, 9);
    v.faint_bg_color = Color32::from_rgb(32, 28, 23);
    v.selection.bg_fill = Color32::from_rgb(98, 82, 54);
    v.selection.stroke.color = Color32::from_rgb(255, 236, 196);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = GROUND;
    w.noninteractive.bg_stroke.color = Color32::from_rgb(62, 52, 38);
    for (state, fill) in [
        (&mut w.inactive, Color32::from_rgb(50, 42, 30)),
        (&mut w.hovered, Color32::from_rgb(74, 61, 41)),
        (&mut w.active, Color32::from_rgb(38, 31, 22)),
        (&mut w.open, Color32::from_rgb(44, 37, 27)),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(98, 80, 52));
    }
    v
}

/// A scroll area inside another (a list in a scrolling window): drawn on
/// a contrasting background, and a wheel over it scrolls only it, never the
/// window too (egui hands what's left at its ends to the outer one).
pub fn inner_scroll<R>(ui: &mut Ui, area: egui::ScrollArea, add: impl FnOnce(&mut Ui) -> R) -> R {
    let out = egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(4.0)
        .inner_margin(6.0)
        .show(ui, |ui| area.show(ui, add));
    if ui.rect_contains_pointer(out.response.rect) {
        ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
    }
    out.inner.inner
}

/// A window's contents, scrolled across when wider than it (a high UI
/// scale): its lists scroll up and down themselves, in the window's height.
pub fn across<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    // A solid bar, shown whenever it scrolls (a floating one hides until hovered).
    let floating = std::mem::replace(
        &mut ui.spacing_mut().scroll,
        egui::style::ScrollStyle::solid(),
    );
    egui::ScrollArea::horizontal()
        .id_salt("across")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // The lists inside keep the usual bars.
            ui.spacing_mut().scroll = floating;
            add(ui)
        })
        .inner
}

/// A line between sections: the game's, in the dress's colours, or egui's.
pub fn separator(ui: &mut Ui) {
    let Some(f) = frame(ui.ctx()) else {
        ui.separator();
        return;
    };
    let texture = &f.art.separators[f.dress.separator];
    let height = 9.0;
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), height + 4.0),
        egui::Sense::hover(),
    );
    let line = Rect::from_center_size(rect.center(), vec2(rect.width(), height));
    egui::Image::new(texture).paint_at(ui, line);
}

/// A one-line header bar across the width, `text` centred in it in the
/// dress's colour (the Market's and the Settings' headings). Without the
/// art, a plain heading. Draggable (the Settings' title moves the panel)
/// and named `text` for screen readers and the harness.
pub fn heading(ui: &mut Ui, text: &str) -> egui::Response {
    let Some(f) = frame(ui.ctx()) else {
        let label = egui::Label::new(egui::RichText::new(text).heading())
            .selectable(false)
            .sense(egui::Sense::drag());
        return ui.add(label);
    };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 40.0), egui::Sense::drag());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    if let Some(room) = paint_bar(ui, f.dress.bar, rect) {
        let font = egui::FontId::new(17.0, small_caps());
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_owned(), font, f.dress.colour);
        let at = room.center() - galley.size() / 2.0;
        ui.painter_at(room).galley(at, galley, f.dress.colour);
    }
    response
}
/// One line of the panel, its widgets left to right (wrapping when they
/// don't fit), centred across the width as the game centres every line of
/// its item tooltips. Ches asked (2026-12-19) for the price check to look
/// more like the game's tooltips, so with the game's look on, the panel's
/// lines are centred; without it (`game_look` off, or the art not taken
/// yet) they stay left-aligned as egui lays them out, as before.
///
/// egui can't centre a row of several widgets as it lays them out: a
/// widget is placed before the next one's width is known. So the row's
/// width is measured as it is drawn and kept, and the row is indented by
/// half the room it leaves the next time; when the width changes (a new
/// line, other text), the pass is discarded and drawn again at once
/// (`request_discard`), so a misplaced line is never shown. A row that
/// fills the width (it wrapped) is kept as wide as the room, so it isn't
/// indented and can't flip between wrapping and not.
pub fn line<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    if frame(ui.ctx()).is_none() {
        return ui.horizontal_wrapped(add).inner;
    }
    // The auto id the row is about to get: the same each frame for the
    // same line, as egui's own widgets rely on.
    let id = ui.next_auto_id().with("centred line");
    let room = ui.available_rect_before_wrap();
    let width = room.width();
    let known: Option<f32> = ui.ctx().data(|d| d.get_temp(id));
    // Whole points: a half-point indent blurs the text.
    let pad = known.map_or(0.0, |w| ((width - w) / 2.0).max(0.0)).floor();
    // One row high, as `horizontal_wrapped` makes it: the layout centres
    // its widgets across the rect's height, so a rect running to the
    // bottom of the room would put each line in the middle of all the
    // room left. A line that wraps grows past it, as egui's own rows do.
    let rect = Rect::from_min_size(
        pos2(room.left() + pad, room.top()),
        vec2(width - pad, ui.spacing().interact_size.y),
    );
    let out = ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true)),
        add,
    );
    let used = out.response.rect.width();
    let natural = if pad + used >= width - 1.0 {
        width
    } else {
        used
    };
    if known.is_none_or(|k| (k - natural).abs() > 0.5) {
        ui.ctx().data_mut(|d| d.insert_temp(id, natural));
        ui.ctx().request_discard("centring a line of the panel");
    }
    out.inner
}

/// The colour a tooltip-style frame's edge is drawn in for `dress`: the
/// rarity's colour, dimmed, as the game edges an item's tooltip in a
/// darker shade of its name's colour (a full-strength edge drew the eye
/// away from the price).
pub fn edge(dress: Dress) -> Color32 {
    let dim = |c: u8| (f32::from(c) * 0.55).round() as u8;
    let [r, g, b, _] = dress.colour.to_array();
    Color32::from_rgb(dim(r), dim(g), dim(b))
}

/// A header bar `width` points wide holding `lines` (a name, and its base
/// type under it) centred in the dress's colour, as the game heads an item's
/// tooltip: the two-line bar for two lines, else the one-line one. The
/// listings' hover tooltips use it, so a listing reads as the item would
/// in the game. False (nothing drawn) without the art.
pub fn title_bar(ui: &mut Ui, lines: &[&str], width: f32) -> bool {
    let Some(f) = frame(ui.ctx()) else {
        return false;
    };
    let (bar, height) = if lines.len() > 1 {
        (f.dress.two_line_bar, 58.0)
    } else {
        (f.dress.bar, 40.0)
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), egui::Sense::hover());
    let one_line = lines.join(", ");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &one_line));
    let Some(room) = paint_bar(ui, bar, rect) else {
        return false;
    };
    // Shrunk to fit, as the panel's own title: a long name gets smaller
    // rather than run over the bar's ornaments.
    let mut size = 17.0;
    let galleys = loop {
        let font = egui::FontId::new(size, small_caps());
        let galleys: Vec<_> = lines
            .iter()
            .map(|l| {
                ui.painter()
                    .layout_no_wrap((*l).to_owned(), font.clone(), f.dress.colour)
            })
            .collect();
        let widest = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max);
        if widest <= room.width() || size <= 11.0 {
            break galleys;
        }
        size -= 1.0;
    };
    let total: f32 = galleys.iter().map(|g| g.size().y).sum();
    let mut y = rect.center().y - total / 2.0;
    let painter = ui.painter_at(room);
    for galley in galleys {
        let h = galley.size().y;
        let x = room.center().x - galley.size().x / 2.0;
        painter.galley(pos2(x, y), galley, f.dress.colour);
        y += h;
    }
    true
}

/// Paints the header bar `kind` across `rect`: its ends at their own
/// shape, its middle stretched between them. Gives the room between the
/// ends' ornaments.
pub fn paint_bar(ui: &Ui, kind: &str, rect: Rect) -> Option<Rect> {
    let f = frame(ui.ctx())?;
    let bar = f.art.bars.get(kind)?;
    let painter = ui.painter_at(rect);
    let scale = |t: &egui::TextureHandle| {
        let [w, h] = t.resolution().map(|v| v as f32);
        w * rect.height() / h
    };
    let (left_w, right_w) = (scale(&bar.left), scale(&bar.right));
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let from = rect.left() + left_w;
    let to = rect.right() - right_w;
    // The middle is stretched: repeated, its edges show as seams.
    let middle = Rect::from_min_max(pos2(from - 1.0, rect.top()), pos2(to + 1.0, rect.bottom()));
    painter.image(bar.middle.id(), middle, full, Color32::WHITE);
    let left = Rect::from_min_size(rect.min, vec2(left_w, rect.height()));
    painter.image(bar.left.id(), left, full, Color32::WHITE);
    let right = Rect::from_min_size(pos2(to, rect.top()), vec2(right_w, rect.height()));
    painter.image(bar.right.id(), right, full, Color32::WHITE);
    // The ornaments reach most of the way in from each end.
    Some(Rect::from_min_max(
        pos2(rect.left() + left_w * 0.8, rect.top()),
        pos2(rect.right() - right_w * 0.8, rect.bottom()),
    ))
}

/// The game's round close button, `side` points across, when its art is
/// there: brighter under the pointer, darker while pressed. Read by the
/// harness (and screen readers) as a button named "x", as the plain one.
pub fn close_button(ui: &mut Ui, side: f32) -> Option<egui::Response> {
    let f = frame(ui.ctx())?;
    state_button(ui, f.art.close.as_ref()?, side, "x")
}

/// The game's options gear, `side` points across, when its art is there,
/// in its states as [`close_button`]'s. Read as a button named "\u{2699}",
/// as the plain one.
pub fn options_button(ui: &mut Ui, side: f32) -> Option<egui::Response> {
    let f = frame(ui.ctx())?;
    state_button(ui, f.art.options.as_ref()?, side, "\u{2699}")
}

/// A square button drawn with `close`'s picture for its state.
fn state_button(ui: &mut Ui, close: &Close, side: f32, name: &str) -> Option<egui::Response> {
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let texture = if response.is_pointer_button_down_on() {
        &close.down
    } else if response.hovered() {
        &close.hover
    } else {
        &close.normal
    };
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(texture.id(), rect, full, Color32::WHITE);
    Some(response)
}

/// Paints the game's HUD menu button in `rect` (pressed: `down`; hovered or
/// `lit`: as hovered), at its own shape, centred. False (nothing painted)
/// without the art.
pub fn paint_menu_button(ui: &Ui, rect: Rect, down: bool, lit: bool) -> bool {
    let Some(f) = frame(ui.ctx()) else {
        return false;
    };
    let Some(button) = f.art.menu.as_ref() else {
        return false;
    };
    let texture = if down {
        &button.down
    } else if lit {
        &button.hover
    } else {
        &button.normal
    };
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let fit = |[w, h]: [f32; 2]| {
        let scale = (rect.width() / w).min(rect.height() / h);
        (
            Rect::from_center_size(rect.center(), vec2(w, h) * scale),
            scale,
        )
    };
    let button_size = texture.resolution().map(|v| v as f32);
    match f.art.menu_surround.as_ref() {
        // The button in its window of the frame, the frame over it (as
        // the HUD draws them).
        Some(surround) => {
            let (at, scale) = fit(surround.resolution().map(|v| v as f32));
            let [x, y] = game_ui::MENU_IN_SURROUND;
            let button = Rect::from_min_size(
                at.min + vec2(x, y) * scale,
                vec2(button_size[0], button_size[1]) * scale,
            );
            ui.painter()
                .image(texture.id(), button, full, Color32::WHITE);
            ui.painter().image(surround.id(), at, full, Color32::WHITE);
        }
        None => {
            let (at, _) = fit(button_size);
            ui.painter().image(texture.id(), at, full, Color32::WHITE);
        }
    }
    true
}

/// Paints the game's gold-cornered slot over `rect`. False (nothing
/// painted) without the art.
pub fn paint_slot(ui: &Ui, rect: Rect) -> bool {
    let Some(slot) = frame(ui.ctx()).and_then(|f| f.art.slot.clone()) else {
        return false;
    };
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(slot.id(), rect, full, Color32::WHITE);
    true
}

/// The game's inventory art: the equipment panel, the flasks' and charms'
/// frame, an empty socket (each `None` without the game's look).
pub fn inventory_art(ctx: &egui::Context) -> [Option<egui::TextureHandle>; 3] {
    match frame(ctx) {
        Some(f) => [
            f.art.inventory.clone(),
            f.art.potions.clone(),
            f.art.socket.clone(),
        ],
        None => [None, None, None],
    }
}

/// A picture button (an orb, omen or essence): `texture` `icon` points
/// across, in the game's square slot when its art is there (a plain image
/// button otherwise). Brighter hovered, gold-edged when `selected`, dimmed
/// and unclickable unless `enabled` (its hover text still shows, with
/// `on_disabled_hover_ui`).
pub fn slot_button(
    ui: &mut Ui,
    texture: &egui::TextureHandle,
    icon: f32,
    enabled: bool,
    selected: bool,
) -> egui::Response {
    let slot = frame(ui.ctx()).and_then(|f| f.art.slot.clone());
    let Some(slot) = slot else {
        let button =
            egui::Button::image(egui::Image::new(texture).fit_to_exact_size(vec2(icon, icon)))
                .selected(selected);
        return ui.add_enabled(enabled, button);
    };
    // The slot's border and bevel take about a tenth of each side.
    let side = (icon / 0.8).round();
    let response = ui
        .add_enabled_ui(enabled, |ui| {
            ui.allocate_exact_size(vec2(side, side), egui::Sense::click())
                .1
        })
        .inner;
    let rect = response.rect;
    let painter = ui.painter();
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let tint = if enabled {
        Color32::WHITE
    } else {
        Color32::from_gray(120)
    };
    painter.image(slot.id(), rect, full, tint);
    let inner = rect.shrink(side * 0.09);
    if enabled && response.hovered() {
        painter.rect_filled(inner, 0.0, Color32::from_white_alpha(18));
    }
    if selected {
        painter.rect_stroke(
            inner,
            0.0,
            egui::Stroke::new(2.0, Color32::from_rgb(230, 190, 90)),
            egui::StrokeKind::Inside,
        );
    }
    // Pressed: the picture sinks a point.
    let down = if response.is_pointer_button_down_on() {
        1.0
    } else {
        0.0
    };
    let at = Rect::from_center_size(rect.center() + vec2(0.0, down), vec2(icon, icon));
    let tint = if enabled {
        Color32::WHITE
    } else {
        Color32::from_gray(110)
    };
    painter.image(texture.id(), at, full, tint);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_rarity_is_dressed_in_art_the_game_has() {
        for rarity in [
            Rarity::Unique,
            Rarity::Rare,
            Rarity::Magic,
            Rarity::Normal,
            Rarity::Gem,
            Rarity::Currency,
            Rarity::DivinationCard,
            Rarity::Other("Relic".into()),
        ] {
            let d = dress(&rarity);
            assert!(game_ui::HEADERS.contains(&d.bar), "{rarity:?}");
            assert!(game_ui::HEADERS.contains(&d.two_line_bar), "{rarity:?}");
            assert!(game_ui::SEPARATORS.contains(&d.separator), "{rarity:?}");
        }
        assert_eq!(dress(&Rarity::Unique).two_line_bar, "unique");
        assert_eq!(dress(&Rarity::Unique).bar, "uniquesingleline");
    }
}
