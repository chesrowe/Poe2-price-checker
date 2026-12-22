//! The game's DDS images -> RGBA, and RGBA -> PNG.
//!
//! Only the top mip level is decoded. Handled: 32-bit RGBA/BGRA, and the
//! block formats BC1, BC2, BC3 and BC7 (DX10 or legacy headers). Icons seen
//! so far (December 2026) are 32-bit BGRA with a DX10 header.

use ddsfile::{D3DFormat, Dds, DxgiFormat};

use crate::Error;

/// The largest side accepted: the game's art is at most 8K.
const MAX_SIDE: usize = 8192;

/// Straight (not premultiplied) RGBA, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
enum Layout {
    Rgba,
    Bgra,
    /// BGRA with the alpha byte unused.
    Bgrx,
    Bc1,
    Bc2,
    Bc3,
    Bc7,
}

/// Decodes a DDS file's top mip level.
pub fn decode(bytes: &[u8]) -> Result<Image, Error> {
    decode_layer(bytes, 0)
}

/// How many images a DDS file holds: 1, or a texture array's layers.
pub fn layers(bytes: &[u8]) -> Result<u32, Error> {
    let dds = Dds::read(bytes).map_err(|e| Error::Image(format!("not a DDS file: {e}")))?;
    Ok(dds.get_num_array_layers())
}

/// Decodes the top mip level of image `layer` (from 0) of a DDS texture
/// array; layer 0 of a plain DDS file is its one image.
///
/// Path of Building 0.27 ships its passive tree's art as texture arrays
/// (`skills_64_64_BC1.dds.zst`: every 64x64 icon a layer of its own,
/// each with its mips), where 0.26 had WebP sprite sheets: the tree
/// window decodes the layers its nodes use from these.
pub fn decode_layer(bytes: &[u8], layer: u32) -> Result<Image, Error> {
    let dds = Dds::read(bytes).map_err(|e| Error::Image(format!("not a DDS file: {e}")))?;
    let layout = layout(&dds)?;
    let (width, height) = (dds.get_width(), dds.get_height());
    let (w, h) = (width as usize, height as usize);
    // The game's art is at most 8K a side; a bigger size is a damaged
    // header, and w * h * 4 must neither overflow nor size a huge buffer.
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(Error::Image(format!("an image of {w}x{h} pixels")));
    }
    // A layer's data starts with its top mip (its smaller mips follow,
    // then the next layer's).
    let layers = dds.get_num_array_layers();
    if layer >= layers {
        return Err(Error::Image(format!(
            "no layer {layer}: the file has {layers}"
        )));
    }
    let data = if layers == 1 {
        &dds.data[..]
    } else {
        dds.get_data(layer)
            .map_err(|e| Error::Image(format!("layer {layer}: {e}")))?
    };
    let rgba = match layout {
        Layout::Rgba | Layout::Bgra | Layout::Bgrx => {
            let top = data
                .get(..w * h * 4)
                .ok_or_else(|| Error::Image("the image data is cut short".into()))?;
            let mut out = top.to_vec();
            if !matches!(layout, Layout::Rgba) {
                for px in out.as_chunks_mut::<4>().0 {
                    px.swap(0, 2);
                    if matches!(layout, Layout::Bgrx) {
                        px[3] = 255;
                    }
                }
            }
            out
        }
        Layout::Bc1 | Layout::Bc2 | Layout::Bc3 | Layout::Bc7 => {
            let decode = match layout {
                Layout::Bc1 => texture2ddecoder::decode_bc1,
                Layout::Bc2 => texture2ddecoder::decode_bc2,
                Layout::Bc3 => texture2ddecoder::decode_bc3,
                _ => texture2ddecoder::decode_bc7,
            };
            // Each 4x4 block is 8 bytes in BC1, 16 in the others: the data must
            // be there before the pixels are sized from the header.
            let block = if matches!(layout, Layout::Bc1) { 8 } else { 16 };
            if data.len() < w.div_ceil(4) * h.div_ceil(4) * block {
                return Err(Error::Image("the image data is cut short".into()));
            }
            let mut pixels = vec![0u32; w * h];
            decode(data, w, h, &mut pixels).map_err(|e| Error::Image(e.to_owned()))?;
            // The decoder's pixels are little-endian [b, g, r, a].
            pixels
                .iter()
                .flat_map(|p| {
                    let [b, g, r, a] = p.to_le_bytes();
                    [r, g, b, a]
                })
                .collect()
        }
    };
    Ok(Image {
        width,
        height,
        rgba,
    })
}

fn layout(dds: &Dds) -> Result<Layout, Error> {
    if let Some(f) = dds.get_dxgi_format() {
        use DxgiFormat::*;
        return Ok(match f {
            R8G8B8A8_UNorm | R8G8B8A8_UNorm_sRGB => Layout::Rgba,
            B8G8R8A8_UNorm | B8G8R8A8_UNorm_sRGB => Layout::Bgra,
            B8G8R8X8_UNorm | B8G8R8X8_UNorm_sRGB => Layout::Bgrx,
            BC1_UNorm | BC1_UNorm_sRGB => Layout::Bc1,
            BC2_UNorm | BC2_UNorm_sRGB => Layout::Bc2,
            BC3_UNorm | BC3_UNorm_sRGB => Layout::Bc3,
            BC7_UNorm | BC7_UNorm_sRGB => Layout::Bc7,
            other => return Err(Error::Image(format!("unsupported DDS format {other:?}"))),
        });
    }
    if let Some(f) = dds.get_d3d_format() {
        use D3DFormat::*;
        return Ok(match f {
            A8B8G8R8 => Layout::Rgba,
            A8R8G8B8 => Layout::Bgra,
            X8R8G8B8 => Layout::Bgrx,
            DXT1 => Layout::Bc1,
            DXT3 => Layout::Bc2,
            DXT5 => Layout::Bc3,
            other => return Err(Error::Image(format!("unsupported DDS format {other:?}"))),
        });
    }
    Err(Error::Image("the DDS file names no known format".into()))
}

/// Encodes an image as PNG.
pub fn to_png(image: &Image) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|e| Error::Image(e.to_string()))?;
    writer
        .write_image_data(&image.rgba)
        .map_err(|e| Error::Image(e.to_string()))?;
    writer.finish().map_err(|e| Error::Image(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddsfile::NewDxgiParams;

    fn dds(format: DxgiFormat, width: u32, height: u32, data: &[u8]) -> Vec<u8> {
        let mut dds = Dds::new_dxgi(NewDxgiParams {
            height,
            width,
            depth: None,
            format,
            mipmap_levels: Some(1),
            array_layers: None,
            caps2: None,
            is_cubemap: false,
            resource_dimension: ddsfile::D3D10ResourceDimension::Texture2D,
            alpha_mode: ddsfile::AlphaMode::Straight,
        })
        .unwrap();
        dds.data = data.to_vec();
        let mut out = Vec::new();
        dds.write(&mut out).unwrap();
        out
    }

    #[test]
    fn bgra_is_turned_into_rgba() {
        let file = dds(DxgiFormat::B8G8R8A8_UNorm, 2, 1, &[1, 2, 3, 4, 5, 6, 7, 8]);
        let image = decode(&file).unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(image.rgba, [3, 2, 1, 4, 7, 6, 5, 8]);
    }

    #[test]
    fn a_bc1_block_decodes() {
        // One 4x4 block: both endpoints pure red (RGB565 0xF800), all indices 0.
        let file = dds(
            DxgiFormat::BC1_UNorm,
            4,
            4,
            &[0x00, 0xF8, 0x00, 0xF8, 0, 0, 0, 0],
        );
        let image = decode(&file).unwrap();
        assert_eq!(image.rgba.len(), 4 * 4 * 4);
        assert!(image.rgba.chunks(4).all(|p| p == [255, 0, 0, 255]));
    }

    #[test]
    fn short_data_is_an_error() {
        let file = dds(DxgiFormat::R8G8B8A8_UNorm, 4, 4, &[0; 8]);
        assert!(decode(&file).is_err());
    }

    #[test]
    fn a_damaged_size_is_an_error_not_a_huge_buffer() {
        // Sizes as a damaged header could give: refused before anything is
        // sized from them (they'd ask for terabytes, or overflow).
        // A valid 4x4 file with its header's height (byte 12) and width
        // (byte 16) patched.
        for (format, side) in [
            (DxgiFormat::BC1_UNorm, 0x4000_0000u32),
            (DxgiFormat::B8G8R8A8_UNorm, 0x8000_0000),
            (DxgiFormat::BC7_UNorm, 8192),
        ] {
            let mut file = dds(format, 4, 4, &[0; 64]);
            file[12..16].copy_from_slice(&side.to_le_bytes());
            file[16..20].copy_from_slice(&side.to_le_bytes());
            let decoded = std::panic::catch_unwind(|| decode(&file));
            assert!(
                matches!(decoded, Ok(Err(_))),
                "{format:?} {side}: an error, not a panic"
            );
        }
    }

    #[test]
    fn a_png_round_trips_its_size() {
        let image = Image {
            width: 2,
            height: 2,
            rgba: vec![255; 16],
        };
        let png = to_png(&image).unwrap();
        assert_eq!(&png[1..4], b"PNG");
    }
}
