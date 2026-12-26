//! The game's art the app can draw with, by name: `ui_art.txt` beside this
//! file, read. Ches asked (2026-12-26) for the game's interface pictures to
//! be found once and listed, so that every window is made from the same
//! ones; this is that list, for the code. `game_ui` takes each piece out of
//! the player's game into the cache, `gui/look.rs` draws them
//! (`paint_piece`, `art_icon`, `art_button`), and `docs/ui-art.md` says how
//! to pick one and how to add one.
//!
//! The list is a text file and not Rust because it is read by people first:
//! one line says what a piece is, where the game keeps it and what it suits.
//! Only paths are in the repository, never the pictures: they are GGG's.

use std::sync::LazyLock;

const LIST: &str = include_str!("ui_art.txt");
/// Where the game keeps every piece.
const IN_GAME: &str = "art/textures/interface/2d/2dart/uiimages/";

/// How a piece's files make the whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// One file, drawn whole.
    Picture,
    /// One file whose ends keep their shape while the rest stretches: this
    /// many pixels at the left and right, and at the top and bottom.
    Stretch([u16; 2]),
    /// Left, middle and right: the middle stretches.
    Bar,
    /// The same, with the game calling the middle `center`.
    BarCenter,
    /// Four corners and four sides.
    Frame,
    /// A frame with no top side: a title bar is its top.
    FrameNoTop,
}

impl Shape {
    /// Its files: our word for each, and the game's.
    fn parts(self) -> &'static [(&'static str, &'static str)] {
        const FRAME: [(&str, &str); 8] = [
            ("top", "top"),
            ("topleft", "topleft"),
            ("topright", "topright"),
            ("left", "left"),
            ("right", "right"),
            ("bottomleft", "bottomleft"),
            ("bottom", "bottom"),
            ("bottomright", "bottomright"),
        ];
        match self {
            Self::Picture | Self::Stretch(_) => &[("", "")],
            Self::Bar => &[("left", "left"), ("middle", "middle"), ("right", "right")],
            Self::BarCenter => &[("left", "left"), ("middle", "center"), ("right", "right")],
            Self::Frame => &FRAME,
            Self::FrameNoTop => FRAME.split_at(1).1,
        }
    }
}

/// One line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub name: &'static str,
    path: &'static str,
    pub shape: Shape,
    /// Our word for each look it has (`normal`, `hover`, `down`, `on`,
    /// `off`...), and the game's. The first is how it looks at rest.
    pub states: Vec<(&'static str, &'static str)>,
}

/// One file of a piece.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Its path in the game.
    pub in_game: String,
    /// What it is called in the cache.
    pub name: String,
}

impl Piece {
    /// Every file it is made of.
    pub fn files(&self) -> Vec<File> {
        let parts = self.shape.parts();
        self.states
            .iter()
            .flat_map(|&(ours, game)| {
                parts.iter().map(move |&(part, game_part)| File {
                    in_game: format!(
                        "{IN_GAME}{}.dds",
                        self.path
                            .replace("{state}", game)
                            .replace("{part}", game_part)
                    ),
                    name: file_name(self.name, ours, part),
                })
            })
            .collect()
    }

    /// The state to draw when `wanted` is asked for: that one; else, for a
    /// piece without a hovered look, the same not hovered (`off` for
    /// `off-hover`); else its look at rest (a flat icon has only that).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn state(&self, wanted: &str) -> &'static str {
        let has = |state: &str| self.states.iter().find(|(ours, _)| *ours == state);
        has(wanted)
            .or_else(|| has(wanted.strip_suffix("-hover")?))
            .unwrap_or(&self.states[0])
            .0
    }
}

/// What the cache calls a piece's file. The dots keep `title` + `blue-left`
/// and `title-blue` + `left` apart.
pub fn file_name(piece: &str, state: &str, part: &str) -> String {
    if part.is_empty() {
        format!("{piece}.{state}.png")
    } else {
        format!("{piece}.{state}.{part}.png")
    }
}

/// Every piece, in the list's order.
pub fn pieces() -> &'static [Piece] {
    static PIECES: LazyLock<Vec<Piece>> =
        // It is compiled in and a test reads it, so it can't be wrong here.
        LazyLock::new(|| parse(LIST).unwrap_or_else(|e| panic!("ui_art.txt: {e}")));
    &PIECES
}

/// The piece called `name`.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn piece(name: &str) -> Option<&'static Piece> {
    // A few hundred short names, looked through for each piece drawn: far
    // less work than drawing it.
    pieces().iter().find(|p| p.name == name)
}

/// The list read, or what is wrong with a line of it.
fn parse(list: &'static str) -> Result<Vec<Piece>, String> {
    list.lines()
        .filter(|l| !l.is_empty() && !l.starts_with(['#', '[']))
        .map(|line| {
            let fields: Vec<&str> = line.split('|').map(str::trim).collect();
            // The size and what it suits are for the reader.
            let [name, path, shape, states, _size, _suits] = fields[..] else {
                return Err(format!("not six fields: {line}"));
            };
            let shape = shape_of(shape).ok_or_else(|| format!("no such shape: {line}"))?;
            let states: Vec<_> = states
                .split_whitespace()
                .map(|s| s.split_once('=').unwrap_or((s, s)))
                .collect();
            if states.is_empty() {
                return Err(format!("no state: {line}"));
            }
            Ok(Piece {
                name,
                path,
                shape,
                states,
            })
        })
        .collect()
}

fn shape_of(word: &str) -> Option<Shape> {
    Some(match word {
        "picture" => Shape::Picture,
        "bar" => Shape::Bar,
        "bar-center" => Shape::BarCenter,
        "frame" => Shape::Frame,
        "frame-no-top" => Shape::FrameNoTop,
        _ => {
            let (x, y) = word.strip_prefix("stretch ")?.split_once('x')?;
            Shape::Stretch([x.parse().ok()?, y.parse().ok()?])
        }
    })
}

/// A part of a file and where it goes: x, y, width, height.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Slice {
    pub part: &'static str,
    /// Where it is drawn, from the top left of the whole.
    pub to: [f32; 4],
    /// Which part of the file, 0 to 1 of its width and height.
    pub from: [f32; 4],
}

/// How many points a pixel of the game's 4K art is drawn as where a piece
/// keeps its own size (a frame's sides and corners). Half: a frame's side is
/// then 6 to 8 points thick, in keeping with the app's text.
#[cfg_attr(not(windows), allow(dead_code))]
const SCALE: f32 = 0.5;

/// How to draw a piece `w` by `h` points: which part of which file goes
/// where, in the order to draw them. `size` tells a part's file's size in
/// pixels (`None`: it isn't there, and neither is the piece).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn slices(
    shape: Shape,
    [w, h]: [f32; 2],
    size: impl Fn(&str) -> Option<[f32; 2]>,
) -> Option<Vec<Slice>> {
    const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
    let slice = |part, to| Slice {
        part,
        to,
        from: WHOLE,
    };
    // Ends wider together than the whole are shrunk to meet in the middle,
    // not drawn over each other.
    let fit = |a: f32, b: f32, room: f32| {
        let k = (room / (a + b)).min(1.0);
        if k.is_finite() {
            (a * k, b * k)
        } else {
            (0.0, 0.0)
        }
    };
    Some(match shape {
        Shape::Picture => vec![slice("", [0.0, 0.0, w, h])],
        Shape::Stretch([mx, my]) => {
            let [fw, fh] = size("")?;
            let (mx, my) = (f32::from(mx), f32::from(my));
            // With nothing kept at the top and bottom the height is filled,
            // so the ends are scaled as it is.
            let scale = if my == 0.0 { h / fh } else { SCALE };
            let (left, right) = fit(mx * scale, mx * scale, w);
            let (top, bottom) = fit(my * scale, my * scale, h);
            // Each column and row: where it starts and ends in the whole,
            // and in the file.
            let xs = [0.0, left, w - right, w];
            let ys = [0.0, top, h - bottom, h];
            let us = [0.0, mx / fw, 1.0 - mx / fw, 1.0];
            let vs = [0.0, my / fh, 1.0 - my / fh, 1.0];
            let mut out = Vec::new();
            for row in 0..3 {
                for col in 0..3 {
                    let to = [
                        xs[col],
                        ys[row],
                        xs[col + 1] - xs[col],
                        ys[row + 1] - ys[row],
                    ];
                    if to[2] > 0.0 && to[3] > 0.0 {
                        out.push(Slice {
                            part: "",
                            to,
                            from: [us[col], vs[row], us[col + 1], vs[row + 1]],
                        });
                    }
                }
            }
            out
        }
        Shape::Bar | Shape::BarCenter => {
            // At the ends' own shape: as wide as the height makes them.
            let wide = |part| size(part).map(|[pw, ph]| pw * h / ph);
            size("middle")?;
            let (left, right) = fit(wide("left")?, wide("right")?, w);
            vec![
                slice("middle", [left, 0.0, w - left - right, h]),
                slice("left", [0.0, 0.0, left, h]),
                slice("right", [w - right, 0.0, right, h]),
            ]
        }
        Shape::Frame | Shape::FrameNoTop => {
            let scaled = |part| size(part).map(|[pw, ph]| [pw * SCALE, ph * SCALE]);
            let (tl, tr) = (scaled("topleft")?, scaled("topright")?);
            let (bl, br) = (scaled("bottomleft")?, scaled("bottomright")?);
            let (left, right, bottom) = (scaled("left")?, scaled("right")?, scaled("bottom")?);
            let mut out = vec![
                slice("left", [0.0, tl[1], left[0], (h - tl[1] - bl[1]).max(0.0)]),
                slice(
                    "right",
                    [w - right[0], tr[1], right[0], (h - tr[1] - br[1]).max(0.0)],
                ),
                slice(
                    "bottom",
                    [
                        bl[0],
                        h - bottom[1],
                        (w - bl[0] - br[0]).max(0.0),
                        bottom[1],
                    ],
                ),
                slice("topleft", [0.0, 0.0, tl[0], tl[1]]),
                slice("topright", [w - tr[0], 0.0, tr[0], tr[1]]),
                slice("bottomleft", [0.0, h - bl[1], bl[0], bl[1]]),
                slice("bottomright", [w - br[0], h - br[1], br[0], br[1]]),
            ];
            if shape == Shape::Frame {
                let top = scaled("top")?;
                out.push(slice(
                    "top",
                    [tl[0], 0.0, (w - tl[0] - tr[0]).max(0.0), top[1]],
                ));
            }
            out
        }
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn the_list_reads_and_no_two_pieces_share_a_name_or_a_file() {
        let pieces = parse(LIST).unwrap();
        assert!(pieces.len() > 200, "{} pieces", pieces.len());
        let mut names = HashSet::new();
        let mut files = HashSet::new();
        for p in &pieces {
            assert!(names.insert(p.name), "{} is there twice", p.name);
            // A word left out would take one file for every state or part.
            assert_eq!(p.path.contains("{state}"), p.states.len() > 1, "{p:?}");
            assert_eq!(p.path.contains("{part}"), p.shape.parts().len() > 1);
            assert_eq!(p.path, p.path.to_lowercase(), "the index is lowercase");
            for f in p.files() {
                assert!(!f.in_game.contains('{'), "{f:?}");
                assert!(files.insert(f.name.clone()), "{f:?} is there twice");
            }
        }
    }

    #[test]
    fn a_piece_names_the_games_files() {
        let files = piece("button-green").unwrap().files();
        assert_eq!(files.len(), 9);
        assert!(files.contains(&File {
            in_game: format!("{IN_GAME}common/4k/buttongreenpressedmiddle.dds"),
            name: "button-green.down.middle.png".to_owned(),
        }));
        let files = piece("info").unwrap().files();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "info.normal.png");
        // A frame without a top has no file for one.
        let files = piece("frame-red").unwrap().files();
        assert_eq!(files.len(), 7);
        assert!(files.iter().all(|f| !f.in_game.ends_with("redtop.dds")));
        assert_eq!(piece("nothing"), None);
    }

    #[test]
    fn a_state_it_lacks_is_drawn_as_at_rest() {
        assert_eq!(piece("button").unwrap().state("down"), "down");
        assert_eq!(piece("info").unwrap().state("down"), "normal");
        // The market's tab has no hovered look: a closed one stays closed.
        assert_eq!(piece("tab-market").unwrap().state("off-hover"), "off");
        assert_eq!(
            piece("tab-exchange").unwrap().state("off-hover"),
            "off-hover"
        );
    }

    #[test]
    fn a_wrong_line_says_what_is_wrong() {
        assert!(parse("a | b | picture | normal").is_err());
        assert!(parse("a | b | circle | normal | 1x1 | x").is_err());
        assert!(parse("a | b | stretch 5 | normal | 1x1 | x").is_err());
        assert!(parse("a | b | picture | | 1x1 | x").is_err());
    }

    /// The part drawn at each place, at its size.
    fn drawn(shape: Shape, whole: [f32; 2], size: [f32; 2]) -> Vec<(&'static str, [f32; 4])> {
        slices(shape, whole, |_| Some(size))
            .unwrap()
            .into_iter()
            .map(|s| (s.part, s.to))
            .collect()
    }

    #[test]
    fn a_bars_ends_keep_their_shape_and_its_middle_fills_the_rest() {
        // 43x78 files drawn 39 high: half size, so 21.5 wide.
        assert_eq!(
            drawn(Shape::Bar, [200.0, 39.0], [43.0, 78.0]),
            [
                ("middle", [21.5, 0.0, 157.0, 39.0]),
                ("left", [0.0, 0.0, 21.5, 39.0]),
                ("right", [178.5, 0.0, 21.5, 39.0]),
            ]
        );
        // Too narrow for both ends: they meet, with no middle.
        let narrow = drawn(Shape::Bar, [20.0, 39.0], [43.0, 78.0]);
        assert_eq!(narrow[0], ("middle", [10.0, 0.0, 0.0, 39.0]));
        assert_eq!(narrow[2], ("right", [10.0, 0.0, 10.0, 39.0]));
    }

    #[test]
    fn a_stretched_picture_keeps_its_ends() {
        // 100x50 drawn 50 high at 300 wide: its 20-pixel ends stay 20.
        let out = slices(Shape::Stretch([20, 0]), [300.0, 50.0], |_| {
            Some([100.0, 50.0])
        })
        .unwrap();
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].to, [0.0, 0.0, 20.0, 50.0]);
        assert_eq!(out[0].from, [0.0, 0.0, 0.2, 1.0]);
        assert_eq!(out[1].to, [20.0, 0.0, 260.0, 50.0]);
        assert_eq!(out[2].to, [280.0, 0.0, 20.0, 50.0]);
        // Kept at the top and bottom too: nine parts, at half their pixels.
        let out = slices(Shape::Stretch([20, 10]), [300.0, 200.0], |_| {
            Some([100.0, 50.0])
        })
        .unwrap();
        assert_eq!(out.len(), 9);
        assert_eq!(out[4].to, [10.0, 5.0, 280.0, 190.0]);
    }

    #[test]
    fn a_frame_goes_round_the_whole() {
        let out = drawn(Shape::Frame, [100.0, 60.0], [20.0, 20.0]);
        assert_eq!(out.len(), 8);
        assert!(out.contains(&("bottomright", [90.0, 50.0, 10.0, 10.0])));
        assert!(out.contains(&("top", [10.0, 0.0, 80.0, 10.0])));
        assert!(out.contains(&("left", [0.0, 10.0, 10.0, 40.0])));
        assert_eq!(
            drawn(Shape::FrameNoTop, [100.0, 60.0], [20.0, 20.0]).len(),
            7
        );
    }

    #[test]
    fn a_piece_with_a_file_missing_is_not_drawn_in_part() {
        let size = |part: &str| (part != "middle").then_some([10.0, 10.0]);
        assert_eq!(slices(Shape::Bar, [50.0, 10.0], size), None);
        assert_eq!(slices(Shape::Stretch([1, 1]), [9.0, 9.0], |_| None), None);
    }
}
