//! The game's look (`game_look`): its fonts for the panel's text, and its
//! tooltip header bars and separators, as `game_ui` extracts them into the
//! cache. Without them (not extracted yet, no install, or `game_look` off)
//! the panel keeps egui's fonts and plain lines.
//!
//! The art is loaded once ([`load`]) and handed to each frame through the
//! context ([`set_frame`]), so the panel's functions draw a separator in the
//! item's colours without being handed anything.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use eframe::egui::{self, Color32, FontFamily, Rect, Ui, pos2, vec2};
use pricer_core::item::{ParsedItem, Rarity};

use super::textures::png_rgba;
use crate::game_ui;

/// The family item names are written in: Fontin SmallCaps, or the usual
/// font without it. Always defined ([`set_fonts`]).
pub fn small_caps() -> FontFamily {
    FontFamily::Name("smallcaps".into())
}

/// Sets the fonts: the game's when `on` and extracted, else egui's.
/// Fontin's letters are small for their size, so they are drawn a little
/// larger to match egui's. Gives whether the game's fonts are used.
pub fn set_fonts(ctx: &egui::Context, cache_dir: &Path, on: bool) -> bool {
    let mut fonts = egui::FontDefinitions::default();
    let read = |name: &str| std::fs::read(game_ui::font_file(cache_dir, name)).ok();
    let game = on
        .then(|| Some((read("fontin-regular")?, read("fontin-smallcaps")?)))
        .flatten();
    let proportional = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut caps = proportional.clone();
    let used = game.is_some();
    if let Some((regular, small_caps)) = game {
        for (name, bytes) in [("fontin", regular), ("fontin-smallcaps", small_caps)] {
            let mut data = egui::FontData::from_owned(bytes);
            data.tweak.scale = 1.12;
            fonts.font_data.insert(name.to_owned(), Arc::new(data));
        }
        // egui's own fonts stay behind for what Fontin lacks (arrows, ✓).
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "fontin".to_owned());
        caps.insert(0, "fontin-smallcaps".to_owned());
    }
    fonts.families.insert(small_caps(), caps);
    ctx.set_fonts(fonts);
    used
}

/// A header bar's three pieces.
struct Bar {
    left: egui::TextureHandle,
    middle: egui::TextureHandle,
    right: egui::TextureHandle,
}

/// The game's tooltip art, loaded.
pub struct Art {
    bars: HashMap<&'static str, Bar>,
    separators: HashMap<&'static str, egui::TextureHandle>,
}

/// Loads the tooltip art from the cache, if `on` and every piece is there.
pub fn load(ctx: &egui::Context, cache_dir: &Path, on: bool) -> Option<Arc<Art>> {
    if !on {
        return None;
    }
    let texture = |name: String, file: std::path::PathBuf| {
        let bytes = std::fs::read(&file).ok()?;
        let ([w, h], rgba) = png_rgba(&bytes)
            .inspect_err(|e| tracing::warn!(file = %file.display(), error = %e, "bad game art"))
            .ok()?;
        let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
        Some(ctx.load_texture(name, image, egui::TextureOptions::LINEAR))
    };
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
    Some(Arc::new(Art { bars, separators }))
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

/// What a frame draws with: the art, and the item's dress.
#[derive(Clone)]
struct Frame {
    art: Arc<Art>,
    dress: Dress,
}

fn frame_id() -> egui::Id {
    egui::Id::unique("game look")
}

/// Hands this frame the art (when loaded) and the item's dress; with no
/// item, the plain currency dress.
pub fn set_frame(ctx: &egui::Context, art: Option<&Arc<Art>>, item: Option<&ParsedItem>) {
    ctx.data_mut(|d| {
        if let Some(art) = art {
            let frame = Frame {
                art: Arc::clone(art),
                dress: dress(item.map_or(&Rarity::Currency, |i| &i.rarity)),
            };
            d.insert_temp(frame_id(), frame);
        } else {
            d.remove::<Frame>(frame_id());
        }
    });
}

fn frame(ctx: &egui::Context) -> Option<Frame> {
    ctx.data(|d| d.get_temp::<Frame>(frame_id()))
}

/// The item's dress, when the game's art is drawn this frame.
pub fn current(ctx: &egui::Context) -> Option<Dress> {
    frame(ctx).map(|f| f.dress)
}

/// A line between sections: the game's, in the item's colours, or egui's.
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
