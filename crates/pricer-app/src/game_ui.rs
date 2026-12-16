//! The game's own fonts and tooltip art, taken from its files and kept in
//! the cache folder (`ui/`) for the overlay to draw with (`game_look`):
//! - `ui/fontin-smallcaps.ttf`: the game's text.
//! - `ui/header-<kind>-<left|middle|right>.png`: the bar an item's name sits
//!   in, per rarity (`unique`, `rare`... and the one-line `uniquesingleline`,
//!   `raresingleline`), from the 4K folder.
//! - `ui/separator-<kind>.png`: the line between a tooltip's sections.
//! - `ui/close-<normal|hover|down>.png`: the round button that closes the
//!   game's windows, in each of its states.
//! - `ui/hudbutton-<normal|hover|down>.png`: the frame of the game's HUD
//!   buttons (its Portal button's, with the spiral painted out).
//! - `ui/options-<normal|hover|down>.png`: the gear of the game's HUD that
//!   opens its options, in each of its states (the Market's gear for the
//!   Settings).
//! - `ui/slot.png`: a square slot with gold corners (the cosmetics list's),
//!   that the crafting simulator's orbs, omens and essences sit in.
//!
//! Like the icons they are read from the install, never shipped, and are
//! extracted again when the game's index changes (`ui/source.txt`).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use pricer_bundle::{GameFiles, dds};

use crate::icons::{install, stamp, write_atomically};

const DIR: &str = "ui";
const STAMP: &str = "source.txt";
/// Bumped when what is extracted changes, so it is extracted again.
const VERSION: &str = "options";
const FONTS_IN_GAME: &str = "art/2dart/fonts/";
const ART_IN_GAME: &str = "art/textures/interface/2d/2dart/uiimages/ingame/4k/";
const HUD_IN_GAME: &str = "art/textures/interface/2d/2dart/uiimages/ingame/hud/4k/";
const COMMON_IN_GAME: &str = "art/textures/interface/2d/2dart/uiimages/common/4k/";

/// The fonts taken: the game's small caps, for all the panel's text.
pub const FONTS: [&str; 1] = ["fontin-smallcaps"];
/// The header bars taken, by the game's name for each.
pub const HEADERS: [&str; 8] = [
    "unique",
    "rare",
    "magic",
    "white",
    "currency",
    "gem",
    "uniquesingleline",
    "raresingleline",
];
pub const PARTS: [&str; 3] = ["left", "middle", "right"];
/// The separators taken.
pub const SEPARATORS: [&str; 6] = ["unique", "rare", "magic", "white", "currency", "gem"];
/// The close button's states, by the game's name for each.
pub const CLOSE_STATES: [&str; 3] = ["normal", "hover", "down"];

/// The `ui` folder under the cache folder.
pub fn dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join(DIR)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn font_file(cache_dir: &Path, font: &str) -> PathBuf {
    dir(cache_dir).join(format!("{font}.ttf"))
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn header_file(cache_dir: &Path, kind: &str, part: &str) -> PathBuf {
    dir(cache_dir).join(format!("header-{kind}-{part}.png"))
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn separator_file(cache_dir: &Path, kind: &str) -> PathBuf {
    dir(cache_dir).join(format!("separator-{kind}.png"))
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn close_file(cache_dir: &Path, state: &str) -> PathBuf {
    dir(cache_dir).join(format!("close-{state}.png"))
}

/// The HUD button's states (as the close button's), and the game's file
/// for each: the Portal button, the plainest of the HUD's.
pub const HUD_BUTTON_STATES: [(&str, &str); 3] = [
    ("normal", "portal"),
    ("hover", "portalhover"),
    ("down", "portalpressed"),
];
/// The columns the Portal button's spiral takes (after trimming, the
/// same in every state): measured on the 1.0 art, 99x58 once trimmed. The
/// frame alone is on either side.
pub const SPIRAL: std::ops::Range<usize> = 24..76;

#[cfg_attr(not(windows), allow(dead_code))]
pub fn hud_button_file(cache_dir: &Path, state: &str) -> PathBuf {
    dir(cache_dir).join(format!("hudbutton-{state}.png"))
}

/// The options gear's states (as the close button's), the game's
/// `hudoptionspanel<state>.dds`.
pub const OPTIONS_STATES: [&str; 3] = ["normal", "hover", "down"];
const OPTIONS_FILE: &str = "hudoptionspanel";

#[cfg_attr(not(windows), allow(dead_code))]
pub fn options_file(cache_dir: &Path, state: &str) -> PathBuf {
    dir(cache_dir).join(format!("options-{state}.png"))
}

/// The square slot: the cosmetics list's filled slot.
const SLOT_IN_GAME: &str =
    "art/textures/interface/2d/2dart/uiimages/ingame/cosmetics/4k/listslotfilled.dds";

#[cfg_attr(not(windows), allow(dead_code))]
pub fn slot_file(cache_dir: &Path) -> PathBuf {
    dir(cache_dir).join("slot.png")
}

/// Every file taken: its path in the game, and the file it becomes.
fn wanted(cache_dir: &Path) -> Vec<(String, PathBuf)> {
    let fonts = FONTS
        .iter()
        .map(|f| (format!("{FONTS_IN_GAME}{f}.ttf"), font_file(cache_dir, f)));
    let headers = HEADERS.iter().flat_map(|kind| {
        PARTS.iter().map(move |part| {
            (
                format!("{ART_IN_GAME}itemsheader{kind}{part}.dds"),
                header_file(cache_dir, kind, part),
            )
        })
    });
    let separators = SEPARATORS.iter().map(|kind| {
        (
            format!("{ART_IN_GAME}itemsseparator{kind}.dds"),
            separator_file(cache_dir, kind),
        )
    });
    let close = CLOSE_STATES.iter().map(|state| {
        (
            format!("{COMMON_IN_GAME}buttonclose{state}.dds"),
            close_file(cache_dir, state),
        )
    });
    let hud = HUD_BUTTON_STATES.iter().map(|(state, file)| {
        (
            format!("{HUD_IN_GAME}{file}.dds"),
            hud_button_file(cache_dir, state),
        )
    });
    let options = OPTIONS_STATES.iter().map(|state| {
        (
            format!("{ART_IN_GAME}{OPTIONS_FILE}{state}.dds"),
            options_file(cache_dir, state),
        )
    });
    fonts
        .chain(headers)
        .chain(separators)
        .chain(close)
        .chain(hud)
        .chain(options)
        .chain(std::iter::once((
            SLOT_IN_GAME.to_owned(),
            slot_file(cache_dir),
        )))
        .collect()
}

#[derive(Debug)]
pub struct Outcome {
    /// Logged by the overlay (Windows only).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub game_dir: PathBuf,
    /// Files written this time (0 when all were up to date).
    pub written: usize,
    /// Game paths that couldn't be read or decoded.
    pub failed: Vec<String>,
}

/// Makes sure the fonts and tooltip art are in the cache, extracting them
/// from the install `game_dir` names (empty: the Steam install found):
/// quick when they are up to date, about a second when not.
pub fn update(game_dir: &str, cache_dir: &Path) -> Result<Outcome> {
    let game_dir = install(game_dir)?;
    let dir = dir(cache_dir);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let stamp = format!("{}{VERSION}\n", stamp(&game_dir)?);
    let wanted = wanted(cache_dir);
    let stamped = std::fs::read_to_string(dir.join(STAMP)).ok();
    // Up to date: each is there, or failed under this same install and
    // index (one that can't be taken mustn't make every start open the
    // index and write all the others again).
    let known_failed = crate::icons::failed_under(stamped.as_deref(), &stamp);
    if let Some(known_failed) = &known_failed
        && wanted
            .iter()
            .all(|(path, file)| known_failed.contains(path) || file.is_file())
    {
        return Ok(Outcome {
            game_dir,
            written: 0,
            failed: Vec::new(),
        });
    }
    let paths: Vec<&str> = wanted.iter().map(|(path, _)| path.as_str()).collect();
    let files = GameFiles::open_for(&game_dir, &paths)
        .with_context(|| format!("reading the game's index in {}", game_dir.display()))?;
    let mut written = 0;
    let mut failed = Vec::new();
    for (path, file) in &wanted {
        let bytes = files.read(path).and_then(|bytes| {
            if path.contains(OPTIONS_FILE) {
                // Untrimmed: each state the same size, the gear in place.
                dds::to_png(&dds::decode(&bytes)?)
            } else if path.starts_with(HUD_IN_GAME) {
                dds::to_png(&frame_only(&trim(&dds::decode(&bytes)?), SPIRAL))
            } else if path.ends_with(".dds") {
                dds::to_png(&trim(&dds::decode(&bytes)?))
            } else {
                Ok(bytes)
            }
        });
        match bytes {
            Ok(bytes) => {
                write_atomically(file, &bytes)?;
                written += 1;
            }
            Err(e) => {
                tracing::warn!(path, error = %e, "not taken from the game");
                failed.push(path.clone());
            }
        }
    }
    write_atomically(
        &dir.join(STAMP),
        crate::icons::stamp_text(&stamp, &failed).as_bytes(),
    )?;
    Ok(Outcome {
        game_dir,
        written,
        failed,
    })
}

/// The image without the fully transparent rows and columns at its edges.
/// The game pads its pictures to whole compression blocks (a header bar's
/// middle, 79 pixels wide, is stored 88 wide); stretched, the padding
/// would show as a gap.
fn trim(image: &dds::Image) -> dds::Image {
    let (w, h) = (image.width as usize, image.height as usize);
    let opaque = |x: usize, y: usize| image.rgba[(y * w + x) * 4 + 3] > 0;
    let cols: Vec<usize> = (0..w).filter(|&x| (0..h).any(|y| opaque(x, y))).collect();
    let rows: Vec<usize> = (0..h).filter(|&y| (0..w).any(|x| opaque(x, y))).collect();
    let (Some(&x0), Some(&x1), Some(&y0), Some(&y1)) =
        (cols.first(), cols.last(), rows.first(), rows.last())
    else {
        return image.clone();
    };
    let mut rgba = Vec::with_capacity((x1 - x0 + 1) * (y1 - y0 + 1) * 4);
    for y in y0..=y1 {
        rgba.extend_from_slice(&image.rgba[(y * w + x0) * 4..(y * w + x1 + 1) * 4]);
    }
    dds::Image {
        width: (x1 - x0 + 1) as u32,
        height: (y1 - y0 + 1) as u32,
        rgba,
    }
}

/// The image with columns `icon` painted out: each row there takes the
/// colour of the column just left of them, so the frame's own shading (a
/// dark top, a lighter middle, the glow along the bottom) runs across.
/// Unchanged if `icon` doesn't fit inside the image with a column to its
/// left (art the game changed).
fn frame_only(image: &dds::Image, icon: std::ops::Range<usize>) -> dds::Image {
    let w = image.width as usize;
    if icon.start == 0 || icon.end > w || icon.is_empty() {
        return image.clone();
    }
    let mut out = image.clone();
    for row in out.rgba.chunks_exact_mut(w * 4) {
        let from = (icon.start - 1) * 4;
        let pixel: [u8; 4] = row[from..from + 4].try_into().expect("4 bytes");
        for x in icon.clone() {
            row[x * 4..x * 4 + 4].copy_from_slice(&pixel);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_is_trimmed_and_a_blank_image_left_alone() {
        // 4x3: one opaque pixel at (1, 1) and a half-clear one at (2, 1).
        let mut rgba = vec![0u8; 4 * 3 * 4];
        rgba[(4 + 1) * 4..(4 + 1) * 4 + 4].copy_from_slice(&[9, 9, 9, 255]);
        rgba[(4 + 2) * 4..(4 + 2) * 4 + 4].copy_from_slice(&[7, 7, 7, 1]);
        let image = dds::Image {
            width: 4,
            height: 3,
            rgba,
        };
        let trimmed = trim(&image);
        assert_eq!((trimmed.width, trimmed.height), (2, 1));
        assert_eq!(trimmed.rgba, [9, 9, 9, 255, 7, 7, 7, 1]);

        let blank = dds::Image {
            width: 2,
            height: 2,
            rgba: vec![0; 16],
        };
        assert_eq!(trim(&blank), blank);
    }

    #[test]
    fn the_icon_is_painted_out_with_the_frame_beside_it() {
        // 4x2: rows of a, b, c, d and e, f, g, h; the icon is columns 1..3.
        let px = |v: u8| [v, v, v, 255];
        let rgba: Vec<u8> = [1, 2, 3, 4, 5, 6, 7, 8].into_iter().flat_map(px).collect();
        let image = dds::Image {
            width: 4,
            height: 2,
            rgba,
        };
        let out = frame_only(&image, 1..3);
        let expected: Vec<u8> = [1, 1, 1, 4, 5, 5, 5, 8].into_iter().flat_map(px).collect();
        assert_eq!(out.rgba, expected);
        // Art that changed (the icon's columns don't fit): left alone.
        assert_eq!(frame_only(&image, 2..9), image);
        assert_eq!(frame_only(&image, 0..2), image);
    }

    #[test]
    fn every_piece_has_its_own_file_in_the_ui_folder() {
        let cache = Path::new("cache");
        let wanted = wanted(cache);
        assert_eq!(wanted.len(), 1 + 8 * 3 + 6 + 3 + 3 + 3 + 1);
        assert!(wanted.iter().all(|(_, f)| f.parent() == Some(&*dir(cache))));
        let mut files: Vec<_> = wanted.iter().map(|(_, f)| f).collect();
        files.dedup();
        assert_eq!(files.len(), wanted.len(), "no two pieces share a file");
        assert!(wanted.contains(&(
            "art/textures/interface/2d/2dart/uiimages/ingame/4k/itemsheaderuniqueleft.dds".into(),
            cache.join("ui").join("header-unique-left.png"),
        )));
        assert!(wanted.contains(&(
            "art/textures/interface/2d/2dart/uiimages/common/4k/buttonclosehover.dds".into(),
            cache.join("ui").join("close-hover.png"),
        )));
        assert!(wanted.contains(&(
            "art/textures/interface/2d/2dart/uiimages/ingame/4k/hudoptionspanelnormal.dds".into(),
            cache.join("ui").join("options-normal.png"),
        )));
        assert!(wanted.contains(&(
            "art/2dart/fonts/fontin-smallcaps.ttf".into(),
            cache.join("ui").join("fontin-smallcaps.ttf"),
        )));
    }
}
