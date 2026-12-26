//! The game's own fonts and tooltip art, taken from its files and kept in
//! the cache folder (`ui/`) for the overlay to draw with (`game_look`):
//! - `ui/fontin-smallcaps.ttf`: the game's text.
//! - `ui/header-<kind>-<left|middle|right>.png`: the bar an item's name sits
//!   in, per rarity (`unique`, `rare`... and the one-line `uniquesingleline`,
//!   `raresingleline`), from the 4K folder.
//! - `ui/separator-<kind>.png`: the line between a tooltip's sections.
//! - `ui/close-<normal|hover|down>.png`: the round button that closes the
//!   game's windows, in each of its states.
//! - `ui/menu-<normal|hover|down>.png`: the game's HUD menu button (three
//!   bars), for the app's own menu button, and `ui/menu-surround.png`: the
//!   ornate gold frame the HUD draws around it (cut from its front layer).
//! - `ui/options-<normal|hover|down>.png`: the gear of the game's HUD that
//!   opens its options, in each of its states (the Market's gear for the
//!   Settings).
//! - `ui/slot.png`: a square slot with gold corners (the cosmetics list's),
//!   that the crafting simulator's orbs, omens and essences sit in.
//! - `ui/inventory-<panel|potions|socket>.png`: the inventory's equipment
//!   panel (its slots' frames painted in), the frame the flasks and charms
//!   sit in, and an empty socket, for the build optimizer's inventory.
//!
//! - `ui/skill-<piece>.png`: the game's skill menu (its Skills panel): a
//!   skill's row, collapsed and opened, plain and lit, and the sockets its
//!   gems sit in, untrimmed so the sockets stay where the rows cut them.
//! - `ui/art/<piece>.<state>[.<part>].png`: every piece of the list any
//!   window can draw with (`ui_art.txt`): buttons, tabs, frames, icons. New
//!   art goes there and not here: a line of that list is all it takes.
//!
//! Like the icons they are read from the install, never shipped, and are
//! extracted again when the game's index changes (`ui/source.txt`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use pricer_bundle::{GameFiles, dds};

use crate::icons::{install, stamp, write_atomically};

const DIR: &str = "ui";
const STAMP: &str = "source.txt";
/// Bumped when what is extracted changes, so it is extracted again.
const VERSION: &str = "ui-art";
/// The game's own list of its interface pictures: which part of each file
/// is the picture (the files are padded).
const CROPS_IN_GAME: &str = "art/uiimages1.txt";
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

/// The menu button's states (as the close button's), and the game's file
/// for each: the HUD's menu button.
pub const MENU_STATES: [(&str, &str); 3] = [
    ("normal", "menu"),
    ("hover", "menuhover"),
    ("down", "menupressed"),
];

#[cfg_attr(not(windows), allow(dead_code))]
pub fn menu_file(cache_dir: &Path, state: &str) -> PathBuf {
    dir(cache_dir).join(format!("menu-{state}.png"))
}

/// The HUD's left front layer: the frame drawn over its buttons (1280x456
/// in 1.0, over the HUD's 948x338 points, per `hud.ui`).
const HUD_LEFT_FRONT: &str = "art/2dart/pbrtextures/hud/kbm/hud_l_front_albedo.dds";
/// Where the menu button's surround is in that layer: x, y, width, height
/// (the button sits in it at [`MENU_IN_SURROUND`]). The button is at
/// (616, 167) of the HUD in `hud.ui`, 832, 225 in the layer's pixels.
pub const MENU_SURROUND: [usize; 4] = [822, 221, 122, 68];
/// Where the menu button (trimmed: 99x58) sits in the surround.
#[cfg_attr(not(windows), allow(dead_code))]
pub const MENU_IN_SURROUND: [f32; 2] = [10.0, 4.0];

#[cfg_attr(not(windows), allow(dead_code))]
pub fn menu_surround_file(cache_dir: &Path) -> PathBuf {
    dir(cache_dir).join("menu-surround.png")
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

/// The inventory's art, for the build optimizer's inventory: the cache's
/// name for each, and its file in the game. Trimming takes only their
/// right and bottom edges, so the slots measured in the panel
/// (`pricer_core::inventory::LAYOUT`) stay where they are.
pub const INVENTORY_ART: [(&str, &str); 3] = [
    (
        "panel",
        "art/textures/interface/2d/2dart/uiimages/ingame/inventorypanel/4k/inventorypanelupperbackground.dds",
    ),
    (
        "potions",
        "art/textures/interface/2d/2dart/uiimages/ingame/inventorypanel/4k/potionsareaframe.dds",
    ),
    (
        "socket",
        "art/textures/interface/2d/2dart/uiimages/ingame/4k/soulcoressocketempty.dds",
    ),
];

#[cfg_attr(not(windows), allow(dead_code))]
pub fn inventory_file(cache_dir: &Path, name: &str) -> PathBuf {
    dir(cache_dir).join(format!("inventory-{name}.png"))
}

/// The skill menu's art.
const SKILL_PANEL: &str = "art/textures/interface/2d/2dart/uiimages/ingame/skillpanel/";
/// The skill menu's pieces taken, by the game's names less `skillpanel`:
/// a skill's row (848x88 collapsed, 848x200 opened; `fill` lit, `item`
/// for a skill an item gives), the skill gem's socket (`active...`, white
/// or the main skill's gold) and the supports' (by gem colour).
pub const SKILL_PIECES: [&str; 14] = [
    "collapsegem",
    "collapsegemfill",
    "expandgem",
    "expandgemfill",
    "collapseitem",
    "expanditem",
    "socketactivecollapsewhite",
    "socketactivecollapsegold",
    "socketactiveexpandwhite",
    "socketactiveexpandgold",
    "socketsupportred",
    "socketsupportgreen",
    "socketsupportblue",
    "socketsupportwhite",
];

#[cfg_attr(not(windows), allow(dead_code))]
pub fn skill_file(cache_dir: &Path, piece: &str) -> PathBuf {
    dir(cache_dir).join(format!("skill-{piece}.png"))
}

/// A file of a piece of the list ([`crate::ui_art`]), by its name there.
pub fn piece_file(cache_dir: &Path, name: &str) -> PathBuf {
    dir(cache_dir).join("art").join(name)
}

/// What is kept of a file of the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keep {
    /// Its bytes as they are (a font).
    Bytes,
    /// The whole picture: every state the same size, what is measured in it
    /// (the gear, the sockets) in place.
    Whole,
    /// The picture without its clear edges ([`trim`]).
    Trimmed,
    /// This part of it: x, y, width, height.
    Part([usize; 4]),
    /// The part the game itself draws ([`CROPS_IN_GAME`]). Better than
    /// trimming where a piece has several looks: a glow that reaches further
    /// when hovered would make that look a little larger than the others,
    /// and a button would jump under the pointer.
    GamesCrop,
}

/// Every file taken: its path in the game, the file it becomes, and what
/// of it is kept.
fn wanted(cache_dir: &Path) -> Vec<(String, PathBuf, Keep)> {
    let pieces = crate::ui_art::pieces().iter().flat_map(|piece| {
        piece
            .files()
            .into_iter()
            .map(|f| (f.in_game, piece_file(cache_dir, &f.name), Keep::GamesCrop))
    });
    own_art(cache_dir)
        .into_iter()
        .map(|(path, file)| {
            let keep = if path == HUD_LEFT_FRONT {
                Keep::Part(MENU_SURROUND)
            } else if path.contains(OPTIONS_FILE) || path.starts_with(SKILL_PANEL) {
                Keep::Whole
            } else if path.ends_with(".dds") {
                Keep::Trimmed
            } else {
                Keep::Bytes
            };
            (path, file, keep)
        })
        .chain(pieces)
        .collect()
}

/// What this file names itself: the game's path of each, and the file it
/// becomes.
fn own_art(cache_dir: &Path) -> Vec<(String, PathBuf)> {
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
    let menu = MENU_STATES.iter().map(|(state, file)| {
        (
            format!("{HUD_IN_GAME}{file}.dds"),
            menu_file(cache_dir, state),
        )
    });
    let options = OPTIONS_STATES.iter().map(|state| {
        (
            format!("{ART_IN_GAME}{OPTIONS_FILE}{state}.dds"),
            options_file(cache_dir, state),
        )
    });
    let inventory = INVENTORY_ART
        .iter()
        .map(|(name, path)| ((*path).to_owned(), inventory_file(cache_dir, name)));
    let skill = SKILL_PIECES.iter().map(|piece| {
        (
            format!("{SKILL_PANEL}skillpanel{piece}.dds"),
            skill_file(cache_dir, piece),
        )
    });
    fonts
        .chain(headers)
        .chain(separators)
        .chain(close)
        .chain(menu)
        .chain(options)
        .chain(inventory)
        .chain(skill)
        .chain([
            (SLOT_IN_GAME.to_owned(), slot_file(cache_dir)),
            (HUD_LEFT_FRONT.to_owned(), menu_surround_file(cache_dir)),
        ])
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
/// quick when they are up to date, a few seconds when not (some 550 files,
/// once per patch of the game, in the background).
pub fn update(game_dir: &str, cache_dir: &Path) -> Result<Outcome> {
    let game_dir = install(game_dir)?;
    let dir = dir(cache_dir);
    let art = dir.join("art");
    std::fs::create_dir_all(&art).with_context(|| format!("creating {}", art.display()))?;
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
            .all(|(path, file, _)| known_failed.contains(path) || file.is_file())
    {
        return Ok(Outcome {
            game_dir,
            written: 0,
            failed: Vec::new(),
        });
    }
    // One picture can be wanted twice (the options gear, in two cuts): it is
    // read once.
    let mut by_path: HashMap<&str, Vec<(&Path, Keep)>> = HashMap::new();
    for (path, file, keep) in &wanted {
        by_path.entry(path).or_default().push((file, *keep));
    }
    let paths: Vec<&str> = by_path.keys().copied().collect();
    let with_crops: Vec<&str> = paths.iter().copied().chain([CROPS_IN_GAME]).collect();
    let files = GameFiles::open_for(&game_dir, &with_crops)
        .with_context(|| format!("reading the game's index in {}", game_dir.display()))?;
    let crops = files
        .read(CROPS_IN_GAME)
        .map(|bytes| crops(&bytes, |path| by_path.contains_key(path)))
        .inspect_err(|e| tracing::warn!(error = %e, "the game's crops not read: trimming"))
        .unwrap_or_default();
    let mut written = 0;
    let mut failed = Vec::new();
    // The first file that couldn't be written: the disk's fault, not the
    // game's, so it ends the update instead of counting as not in the game.
    let mut disk = None;
    // Bundle by bundle: read one at a time, each of some 550 files would
    // unpack its whole bundle over again.
    files.read_each(&paths, |path, bytes| {
        for &(file, keep) in &by_path[path] {
            if disk.is_some() {
                return;
            }
            let kept = bytes
                .as_ref()
                .map_err(ToString::to_string)
                .and_then(|bytes| {
                    kept(bytes, keep, crops.get(path).copied()).map_err(|e| e.to_string())
                });
            match kept {
                Ok(bytes) => match write_atomically(file, &bytes) {
                    Ok(()) => written += 1,
                    Err(e) => disk = Some(e),
                },
                Err(e) => {
                    tracing::warn!(path, error = %e, "not taken from the game");
                    failed.push(path.to_owned());
                }
            }
        }
    });
    if let Some(e) = disk {
        return Err(e);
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

/// What the cache keeps of a game file's `bytes`. `games_crop` is the part
/// the game draws, when its list has one.
fn kept(
    bytes: &[u8],
    keep: Keep,
    games_crop: Option<[usize; 4]>,
) -> std::result::Result<Vec<u8>, pricer_bundle::Error> {
    if keep == Keep::Bytes {
        return Ok(bytes.to_vec());
    }
    let image = dds::decode(bytes)?;
    dds::to_png(&match (keep, games_crop) {
        (Keep::Part(part), _) | (Keep::GamesCrop, Some(part)) => crop(&image, part)?,
        (Keep::GamesCrop, None) | (Keep::Trimmed, _) => trim(&image),
        (Keep::Whole | Keep::Bytes, _) => image,
    })
}

/// The game's crops (x, y, width, height) of the pictures `wanted` asks for,
/// by path in lowercase, out of its `uiimages1.txt`: UTF-16 lines of
/// `"name" "path" left top right bottom`, the last two included.
fn crops(bytes: &[u8], wanted: impl Fn(&str) -> bool) -> HashMap<String, [usize; 4]> {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .collect();
    String::from_utf16_lossy(&units)
        .lines()
        .filter_map(|line| {
            // `"name" "path" numbers`: the path is between the third quote
            // and the fourth.
            let mut quoted = line.split('"').skip(3);
            let path = quoted.next()?.to_lowercase();
            if !wanted(&path) {
                return None;
            }
            let numbers: Vec<usize> = quoted
                .next()?
                .split_whitespace()
                .map(|n| n.parse().ok())
                .collect::<Option<_>>()?;
            let [left, top, right, bottom] = numbers[..] else {
                return None;
            };
            let width = (right + 1).checked_sub(left)?;
            let height = (bottom + 1).checked_sub(top)?;
            Some((path, [left, top, width, height]))
        })
        .collect()
}

/// The part of `image` at x, y, width, height; an error when it isn't all
/// inside (art the game changed).
fn crop(
    image: &dds::Image,
    [x, y, w, h]: [usize; 4],
) -> std::result::Result<dds::Image, pricer_bundle::Error> {
    let (iw, ih) = (image.width as usize, image.height as usize);
    if w == 0 || h == 0 || x + w > iw || y + h > ih {
        return Err(pricer_bundle::Error::Image(format!(
            "{w}x{h} at ({x}, {y}) isn't inside the {iw}x{ih} picture"
        )));
    }
    let mut rgba = Vec::with_capacity(w * h * 4);
    for row in y..y + h {
        rgba.extend_from_slice(&image.rgba[(row * iw + x) * 4..(row * iw + x + w) * 4]);
    }
    Ok(dds::Image {
        width: w as u32,
        height: h as u32,
        rgba,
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
    fn a_crop_takes_its_part_and_refuses_one_outside() {
        // 3x2: pixels 0..6.
        let rgba: Vec<u8> = (0..6u8).flat_map(|v| [v, v, v, 255]).collect();
        let image = dds::Image {
            width: 3,
            height: 2,
            rgba,
        };
        let out = crop(&image, [1, 0, 2, 2]).unwrap();
        assert_eq!((out.width, out.height), (2, 2));
        let values: Vec<u8> = out.rgba.chunks(4).map(|p| p[0]).collect();
        assert_eq!(values, [1, 2, 4, 5]);
        assert!(crop(&image, [2, 0, 2, 1]).is_err());
        assert!(crop(&image, [0, 1, 1, 2]).is_err());
        assert!(crop(&image, [0, 0, 0, 1]).is_err());
    }

    #[test]
    fn the_games_crops_are_read_for_what_is_wanted() {
        let text = "\"Art/2DArt/A\" \"Art/Textures/A.dds\" 8 0 50 77\r\n\
                    \"Art/2DArt/B\" \"Art/Textures/B.dds\" 0 0 9 9\r\n\
                    \"Art/2DArt/C\" \"Art/Textures/C.dds\" 9 9 0 0\r\n\
                    nonsense\r\n";
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let crops = crops(&bytes, |p| p != "art/textures/b.dds");
        assert_eq!(
            crops,
            HashMap::from([("art/textures/a.dds".to_owned(), [8, 0, 43, 78])])
        );
    }

    #[test]
    fn the_list_of_pieces_is_taken_with_the_rest() {
        let cache = Path::new("cache");
        let wanted = wanted(cache);
        assert!(wanted.contains(&(
            "art/textures/interface/2d/2dart/uiimages/common/4k/buttongenerichoverleft.dds".into(),
            cache.join("ui").join("art").join("button.hover.left.png"),
            Keep::GamesCrop,
        )));
        // What was taken before the list keeps its own cut.
        let gear = "ingame/4k/hudoptionspanelnormal.dds";
        let cuts: Vec<Keep> = wanted
            .iter()
            .filter(|(path, ..)| path.ends_with(gear))
            .map(|(_, _, keep)| *keep)
            .collect();
        assert_eq!(cuts, [Keep::Whole, Keep::GamesCrop]);
        let files: std::collections::HashSet<_> = wanted.iter().map(|(_, f, _)| f).collect();
        assert_eq!(files.len(), wanted.len(), "no two share a file");
    }

    #[test]
    fn every_piece_has_its_own_file_in_the_ui_folder() {
        let cache = Path::new("cache");
        let wanted = own_art(cache);
        assert_eq!(wanted.len(), 1 + 8 * 3 + 6 + 3 + 3 + 3 + 3 + 14 + 2);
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
            "art/textures/interface/2d/2dart/uiimages/ingame/hud/4k/menupressed.dds".into(),
            cache.join("ui").join("menu-down.png"),
        )));
        assert!(wanted.contains(&(
            "art/textures/interface/2d/2dart/uiimages/ingame/4k/soulcoressocketempty.dds".into(),
            cache.join("ui").join("inventory-socket.png"),
        )));
        assert!(wanted.contains(&(
            "art/textures/interface/2d/2dart/uiimages/ingame/skillpanel/skillpanelcollapsegem.dds"
                .into(),
            cache.join("ui").join("skill-collapsegem.png"),
        )));
        assert!(wanted.contains(&(
            HUD_LEFT_FRONT.into(),
            cache.join("ui").join("menu-surround.png"),
        )));
        assert!(wanted.contains(&(
            "art/2dart/fonts/fontin-smallcaps.ttf".into(),
            cache.join("ui").join("fontin-smallcaps.ttf"),
        )));
    }
}
