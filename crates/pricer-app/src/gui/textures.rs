//! The currency icons as textures, each loaded once from the cache folder
//! (`icons::update` writes them there). A missing icon is remembered as
//! missing until `forget` (after the icons are written again).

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
        let cache_dir = &self.cache_dir;
        self.loaded
            .entry(id.to_owned())
            .or_insert_with(|| {
                let path = crate::icons::file(cache_dir, id)?;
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
fn decode_png(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    let mut reader = png::Decoder::new(Cursor::new(bytes))
        .read_info()
        .map_err(|e| e.to_string())?;
    let size = reader
        .output_buffer_size()
        .ok_or("the image is too large")?;
    let mut buf = vec![0; size];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    if (info.color_type, info.bit_depth) != (png::ColorType::Rgba, png::BitDepth::Eight) {
        return Err(format!(
            "{:?} {:?}, not 8-bit RGBA",
            info.color_type, info.bit_depth
        ));
    }
    buf.truncate(info.buffer_size());
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [info.width as usize, info.height as usize],
        &buf,
    ))
}
