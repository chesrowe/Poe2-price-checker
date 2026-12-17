//! The passive tree's art: Path of Building's sprite sheets (WebP, in its
//! `TreeData/<version>` folder), decoded to RGBA for the tree window.

use std::path::Path;

use anyhow::{Context, Result};

/// A sheet decoded: its width and height in pixels, and its RGBA bytes.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Sheet {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes the WebP sheet at `path`.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn load(path: &Path) -> Result<Sheet> {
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

    #[test]
    #[ignore]
    fn pobs_tree_sheets_decode() {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let sheet = load(&Path::new(&dir).join("src/TreeData/1_0/frame.webp")).unwrap();
        assert!(sheet.width > 100 && sheet.height > 100);
        assert_eq!(sheet.rgba.len(), (sheet.width * sheet.height * 4) as usize);
        let skills = load(&Path::new(&dir).join("src/TreeData/1_0/skills.webp")).unwrap();
        assert!(skills.width > 1000, "{}", skills.width);
    }
}
