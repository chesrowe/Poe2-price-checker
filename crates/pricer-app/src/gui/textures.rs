//! The currency and item icons as textures, each loaded once from the cache
//! folder (`icons::update` and `icons::ItemArt` write them there). A missing
//! currency icon is remembered as missing until `forget` (after the icons
//! are written again); a missing item picture is looked for again.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::PathBuf;

use eframe::egui;

pub struct Icons {
    cache_dir: PathBuf,
    loaded: HashMap<String, Option<egui::TextureHandle>>,
}

impl Icons {
    pub fn new(cache_dir: PathBuf) -> Self {
        Self {
            cache_dir,
            loaded: HashMap::new(),
        }
    }

    /// Loads every icon again when next asked for.
    pub fn forget(&mut self) {
        self.loaded.clear();
    }

    /// The icon for a currency id, if there is one.
    pub fn get(&mut self, ctx: &egui::Context, id: &str) -> Option<egui::TextureHandle> {
        let path = crate::icons::file(&self.cache_dir, id);
        self.load(ctx, id, path)
    }

    /// An item's picture (`Art/2DItems/...dds`), once it is extracted.
    pub fn item(&mut self, ctx: &egui::Context, art: &str) -> Option<egui::TextureHandle> {
        let path = crate::icons::item_file(&self.cache_dir, art);
        let key = format!("item:{art}");
        if let Some(Some(texture)) = self.loaded.get(&key) {
            return Some(texture.clone());
        }
        // Not there yet is not remembered: it may be extracted any moment.
        if !path.is_file() {
            return None;
        }
        self.loaded.remove(&key);
        self.load(ctx, &key, Some(path))
    }

    fn load(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        path: Option<PathBuf>,
    ) -> Option<egui::TextureHandle> {
        self.loaded
            .entry(id.to_owned())
            .or_insert_with(|| {
                let path = path?;
                let bytes = std::fs::read(&path).ok()?;
                let image = decode_png(&bytes)
                    .inspect_err(|e| tracing::warn!(path = %path.display(), error = %e, "bad icon"))
                    .ok()?;
                Some(ctx.load_texture(format!("icon-{id}"), image, egui::TextureOptions::LINEAR))
            })
            .clone()
    }
}

/// An 8-bit RGBA PNG, as `icons::update` writes them.
pub(super) fn decode_png(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    let ([width, height], rgba) = png_rgba(bytes)?;
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [width as usize, height as usize],
        &rgba,
    ))
}

/// An 8-bit PNG's size and pixels as RGBA, unmultiplied. The app's own
/// pictures have transparency; a screenshot from another program, handed to
/// `--picture`, often has none, and is then opaque.
pub(crate) fn png_rgba(bytes: &[u8]) -> Result<([u32; 2], Vec<u8>), String> {
    let mut reader = png::Decoder::new(Cursor::new(bytes))
        .read_info()
        .map_err(|e| e.to_string())?;
    let size = reader
        .output_buffer_size()
        .ok_or("the image is too large")?;
    let mut buf = vec![0; size];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    buf.truncate(info.buffer_size());
    let rgba = match (info.color_type, info.bit_depth) {
        (png::ColorType::Rgba, png::BitDepth::Eight) => buf,
        (png::ColorType::Rgb, png::BitDepth::Eight) => buf
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect(),
        (color, depth) => return Err(format!("{color:?} {depth:?}, not 8-bit RGB or RGBA")),
    };
    Ok(([info.width, info.height], rgba))
}
