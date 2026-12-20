//! The passive tree's art: Path of Building's sprite sheets, in its
//! `TreeData/<version>` folder, decoded to RGBA for the tree window.
//!
//! Two kinds, by PoB version:
//! - PoB 0.26: WebP sprite sheets (`skills.webp`, `frame.webp`...), each
//!   sprite a rectangle of a sheet (the tree's `spriteCoords`).
//! - PoB 0.27: zstd-compressed DDS texture arrays (`skills_64_64_BC1.dds
//!   .zst`...), each sprite a layer of an array, or a rectangle of one (the
//!   tree's `ddsCoords`). The driver names such a sheet `<file>#<layer>`
//!   (PoB's layer number, from 1): one layer is one texture here, since a
//!   whole array (hundreds of icons, or 36 ascendancy backgrounds of
//!   1500x1500) is far past any texture size a graphics card takes.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// A sheet decoded: its width and height in pixels, and its RGBA bytes.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Sheet {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Loads sheets one after another, keeping the last texture array read:
/// a tree's icons are many layers of a few files (decompressing a file
/// for each of its layers would read it hundreds of times over).
#[derive(Default)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Loader {
    last: Option<(PathBuf, Vec<u8>)>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Loader {
    /// Decodes the sheet at `path`: a WebP file, or `<file>.dds.zst#<layer>`.
    pub fn load(&mut self, path: &Path) -> Result<Sheet> {
        let name = path.to_string_lossy();
        let Some((file, layer)) = name.rsplit_once('#') else {
            return load_webp(path);
        };
        let layer: u32 = layer
            .parse()
            .with_context(|| format!("no layer number in {name}"))?;
        // PoB counts layers from 1 (Lua), the DDS file from 0.
        let layer = layer
            .checked_sub(1)
            .with_context(|| format!("layer 0 in {name}"))?;
        let file = PathBuf::from(file);
        if self.last.as_ref().is_none_or(|(p, _)| *p != file) {
            self.last = Some((file.clone(), read_dds(&file)?));
        }
        let bytes = &self.last.as_ref().expect("just read").1;
        let image = pricer_bundle::dds::decode_layer(bytes, layer)
            .with_context(|| format!("decoding {name}"))?;
        Ok(Sheet {
            width: image.width,
            height: image.height,
            rgba: image.rgba,
        })
    }
}

/// A DDS file's bytes: as they are, or unpacked from zstd (`.zst`).
fn read_dds(path: &Path) -> Result<Vec<u8>> {
    let raw = std::fs::read(path).with_context(|| format!("opening {}", path.display()))?;
    if path.extension().is_none_or(|e| e != "zst") {
        return Ok(raw);
    }
    let mut out = Vec::new();
    let mut decoder = ruzstd::decoding::StreamingDecoder::new(&raw[..])
        .map_err(|e| anyhow::anyhow!("unpacking {}: {e}", path.display()))?;
    std::io::Read::read_to_end(&mut decoder, &mut out)
        .with_context(|| format!("unpacking {}", path.display()))?;
    Ok(out)
}

/// Decodes the WebP sheet at `path` (PoB 0.26's tree art).
fn load_webp(path: &Path) -> Result<Sheet> {
    let file = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut decoder = image_webp::WebPDecoder::new(std::io::BufReader::new(file))
        .with_context(|| format!("reading {}", path.display()))?;
    let (width, height) = decoder.dimensions();
    let has_alpha = decoder.has_alpha();
    let size = decoder
        .output_buffer_size()
        .context("a sheet too big to decode")?;
    let mut bytes = vec![0; size];
    decoder
        .read_image(&mut bytes)
        .with_context(|| format!("decoding {}", path.display()))?;
    let rgba = if has_alpha {
        bytes
    } else {
        bytes
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect()
    };
    Ok(Sheet {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sheets of the clone's tree: PoB 0.26's WebP sheets, or PoB
    /// 0.27's texture arrays (a layer of the icons' and of the frames').
    /// On PoB 0.27 the WebP files are gone, and the tree window had no
    /// pictures (its sheets were looked for under 0.26's names).
    #[test]
    #[ignore]
    fn pobs_tree_sheets_decode() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        // A clone keeps PoB's files under `src/`; the app's own copy of
        // PoB (cache/pob/<version>) has them at its top.
        let root = Path::new(&dir);
        let src = if root.join("src").is_dir() {
            root.join("src")
        } else {
            root.to_path_buf()
        };
        let art = src.join("TreeData/1_0");
        let (frames, icons) = if art.join("frame.webp").exists() {
            (art.join("frame.webp"), art.join("skills.webp"))
        } else {
            (
                art.join("group-background_112_112_BC7.dds.zst#6"),
                art.join("skills_64_64_BC1.dds.zst#1"),
            )
        };
        let mut loader = Loader::default();
        let sheet = loader.load(&frames).unwrap();
        assert!(sheet.width >= 64 && sheet.height >= 64);
        assert_eq!(sheet.rgba.len(), (sheet.width * sheet.height * 4) as usize);
        let skills = loader.load(&icons).unwrap();
        assert!(skills.width >= 64 && skills.height >= 64);
        // Not blank: some pixel is seen.
        assert!(
            skills
                .rgba
                .chunks(4)
                .any(|p| p[3] > 0 && p[..3] != [0, 0, 0])
        );
    }
}
