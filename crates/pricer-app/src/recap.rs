//! Takes the picture of the game's Death Summary and has Windows read the
//! text in it. What the words mean is `pricer_core::death`'s.
//!
//! The picture is of the screen, as any screenshot tool takes it: nothing
//! is read from the game itself, and nothing is sent to it.
//!
//! Windows' own text reading (`Windows.Media.Ocr`, there since Windows 10)
//! is used rather than a library of our own: it needs nothing downloaded,
//! works offline, and read every number of a real summary right at the
//! sizes 4K, 1440p and 1080p screens show (2026-12-26). Two things it does
//! badly are worked around here: small letters (the picture is enlarged)
//! and a digit standing alone, which it passes over (see [`count_hits`]).

use pricer_core::death::Area;
#[cfg(windows)]
use pricer_core::death::{self, Found, Recap, Text};

/// A picture: 8-bit RGBA.
#[derive(Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    /// The part of it `area` covers, as far as it reaches.
    fn cut(&self, area: Area) -> Option<Picture> {
        let clamp = |v: f32, max: u32| (v.max(0.0) as u32).min(max);
        let (x0, y0) = (clamp(area.x, self.width), clamp(area.y, self.height));
        let x1 = clamp((area.x + area.w).ceil(), self.width);
        let y1 = clamp((area.y + area.h).ceil(), self.height);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let row = |y: u32| {
            let at = |x: u32| (y as usize * self.width as usize + x as usize) * 4;
            &self.rgba[at(x0)..at(x1)]
        };
        Some(Picture {
            width: x1 - x0,
            height: y1 - y0,
            rgba: (y0..y1).flat_map(row).copied().collect(),
        })
    }

    /// The same picture `by` times as big (or small, under 1), smoothly:
    /// letters enlarged in blocks read worse than small ones.
    pub fn scaled(&self, by: f32) -> Picture {
        let to = |v: u32| ((v as f32 * by).round() as u32).max(1);
        // One direction at a time, turning the picture over in between.
        let wide = stretch(self, to(self.width));
        let tall = stretch(&turned(&wide), to(self.height));
        turned(&tall)
    }

    /// Whether it shows nothing: one colour all over. That is what Windows
    /// gives for a game in exclusive fullscreen.
    pub fn is_blank(&self) -> bool {
        let first = self.rgba.first_chunk::<4>();
        self.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| Some(p) == first)
    }
}

/// `p` with every row stretched to `width`, each new pixel weighing the old
/// ones it covers (or lies between) by how near they are.
fn stretch(p: &Picture, width: u32) -> Picture {
    let ratio = p.width as f32 / width as f32;
    let reach = ratio.max(1.0);
    // The same for every row, so worked out once.
    let weights: Vec<Vec<(usize, f32)>> = (0..width)
        .map(|x| {
            let centre = (x as f32 + 0.5) * ratio - 0.5;
            let from = (centre - reach).ceil().max(0.0) as u32;
            let to = ((centre + reach).floor() as u32).min(p.width - 1);
            let near: Vec<_> = (from..=to)
                .map(|i| (i as usize * 4, 1.0 - (i as f32 - centre).abs() / reach))
                .filter(|(_, w)| *w > 0.0)
                .collect();
            let all: f32 = near.iter().map(|(_, w)| w).sum();
            near.into_iter().map(|(i, w)| (i, w / all)).collect()
        })
        .collect();
    let mut rgba = Vec::with_capacity(width as usize * p.height as usize * 4);
    for row in p.rgba.chunks_exact(p.width as usize * 4) {
        for near in &weights {
            let mut sum = [0.0f32; 4];
            for (i, w) in near {
                for (s, v) in sum.iter_mut().zip(&row[*i..*i + 4]) {
                    *s += f32::from(*v) * w;
                }
            }
            rgba.extend(sum.map(|s| s.round() as u8));
        }
    }
    Picture {
        width,
        height: p.height,
        rgba,
    }
}

/// `p` with its rows and columns swapped.
fn turned(p: &Picture) -> Picture {
    let (w, h) = (p.width as usize, p.height as usize);
    let mut rgba = Vec::with_capacity(p.rgba.len());
    for x in 0..w {
        for y in 0..h {
            let at = (y * w + x) * 4;
            rgba.extend_from_slice(&p.rgba[at..at + 4]);
        }
    }
    Picture {
        width: p.height,
        height: p.width,
        rgba,
    }
}

/// Two pictures of one height side by side.
fn beside(a: &Picture, b: &Picture) -> Picture {
    let height = a.height.min(b.height);
    let row = |p: &Picture, y: u32| {
        let w = p.width as usize * 4;
        p.rgba[y as usize * w..][..w].to_vec()
    };
    Picture {
        width: a.width + b.width,
        height,
        rgba: (0..height)
            .flat_map(|y| [row(a, y), row(b, y)].concat())
            .collect(),
    }
}

/// Why no summary was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Problem {
    /// There is none in the picture: not opened, or covered.
    NoSummary,
    /// The screen came out as one colour.
    Blank,
    /// Windows has no language to read text in.
    NoReader,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Problem::NoSummary => "No death summary on the screen. Open it, then try again.",
            Problem::Blank => {
                "The picture came out black. Set the game to Windowed Fullscreen in its graphics options."
            }
            Problem::NoReader => {
                "Windows can't read text here. Add English under Windows' Settings > Time & language."
            }
        })
    }
}

/// Under this height (a 1440p screen's and less) the letters are small
/// enough that Windows reads them better at twice the size.
#[cfg(windows)]
const SMALL: u32 = 1800;

/// Whether the "Map Completed" notice is in `picture`, a part of the screen
/// (`pricer_core::boss_watch::notice_spot`).
#[cfg(windows)]
pub fn map_completed(picture: &Picture) -> bool {
    let Some(reader) = reader() else {
        return false;
    };
    // Its letters are about a tenth of this spot's height: at 1080p and
    // 1440p too small to be read surely as they are.
    let by = if picture.height < SMALL / 5 { 2.0 } else { 1.0 };
    let lines = text(&reader, picture, by);
    tracing::debug!(?lines, "where the notice comes up");
    lines
        .iter()
        .any(|line| pricer_core::boss_watch::says_completed(&line.text))
}

/// What a picture of the whole screen says of a boss fight, as the overlay
/// sees it: the life left, if a boss's bar is up, and whether the notice is.
#[cfg(windows)]
pub fn boss_fight(screen: &Picture) -> (Option<f64>, bool) {
    use pricer_core::boss_watch::{Spot, bar_spot, life_left, notice_spot};
    let (width, height) = (screen.width as i32, screen.height as i32);
    let cut = |s: Spot| {
        screen.cut(Area {
            x: s.x as f32,
            y: s.y as f32,
            w: s.width as f32,
            h: s.height as f32,
        })
    };
    let life = cut(bar_spot(width, height)).and_then(|p| life_left(p.width as usize, &p.rgba));
    let completed = cut(notice_spot(width, height)).is_some_and(|p| map_completed(&p));
    (life, completed)
}

/// Reads the Death Summary in a picture of the screen; what it says, and
/// the picture cut to it.
#[cfg(windows)]
pub fn read(screen: &Picture) -> Result<(Recap, Picture), Problem> {
    if screen.is_blank() {
        return Err(Problem::Blank);
    }
    let reader = reader().ok_or(Problem::NoReader)?;
    let by = if screen.height < SMALL { 2.0 } else { 1.0 };
    let found = death::read(&text(&reader, screen, by)).ok_or(Problem::NoSummary)?;
    let Some(cut) = found.panel.and_then(|p| screen.cut(p)) else {
        return Ok((counted(&reader, screen, found), screen.clone()));
    };
    // Once more on the summary alone, larger: the first look was to find it.
    let again = death::read(&text(&reader, &cut, 2.0));
    let (recap, hits_in) = match again {
        Some(again) if again.recap.sure || !found.recap.sure => (again, &cut),
        _ => (found, screen),
    };
    Ok((counted(&reader, hits_in, recap), cut))
}

/// `found`'s recap with the hits counted, from the picture it was read in.
#[cfg(windows)]
fn counted(reader: &windows::Media::Ocr::OcrEngine, picture: &Picture, found: Found) -> Recap {
    Recap {
        hits: found
            .hits
            .and_then(|areas| count_hits(reader, picture, areas)),
        ..found.recap
    }
}

/// The number under "Hits Taken:". Windows passes over a digit alone (it
/// did at every size tried), but reads one that ends a line of words: so
/// the words and the number are put side by side and read as one line.
#[cfg(windows)]
fn count_hits(
    reader: &windows::Media::Ocr::OcrEngine,
    picture: &Picture,
    [words, number]: [Area; 2],
) -> Option<u32> {
    let line = beside(&picture.cut(words)?, &picture.cut(number)?);
    // To about the height read best above.
    let by = (90.0 / line.height as f32).max(1.0);
    let read = text(reader, &line, by);
    tracing::debug!(?read, "the hits taken");
    let mut read = read;
    read.sort_by(|a, b| a.area.x.total_cmp(&b.area.x));
    let read: Vec<String> = read.into_iter().map(|t| t.text).collect();
    death::hits(&read.join(" "))
}

/// Windows' text reading, in English if it has it (the game's text is),
/// else in the user's own language: the digits are the same.
#[cfg(windows)]
fn reader() -> Option<windows::Media::Ocr::OcrEngine> {
    use windows::Globalization::Language;
    use windows::Media::Ocr::OcrEngine;
    Language::CreateLanguage(&windows::core::HSTRING::from("en-US"))
        .and_then(|english| OcrEngine::TryCreateFromLanguage(&english))
        .or_else(|_| OcrEngine::TryCreateFromUserProfileLanguages())
        .inspect_err(|e| tracing::warn!(error = %e, "Windows has no text reading"))
        .ok()
}

/// The lines of text in `picture`, read at `by` times its size, and where
/// they are in it as it is.
#[cfg(windows)]
fn text(reader: &windows::Media::Ocr::OcrEngine, picture: &Picture, by: f32) -> Vec<Text> {
    let larger = if by == 1.0 {
        picture.clone()
    } else {
        picture.scaled(by)
    };
    recognize(reader, &larger, by).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "Windows' text reading failed");
        Vec::new()
    })
}

#[cfg(windows)]
fn recognize(
    reader: &windows::Media::Ocr::OcrEngine,
    p: &Picture,
    by: f32,
) -> windows::core::Result<Vec<Text>> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Security::Cryptography::CryptographicBuffer;
    // It takes blue first.
    let mut bgra = p.rgba.clone();
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &CryptographicBuffer::CreateFromByteArray(&bgra)?,
        BitmapPixelFormat::Bgra8,
        p.width as i32,
        p.height as i32,
    )?;
    let result = reader.RecognizeAsync(&bitmap)?.join()?;
    let mut lines = Vec::new();
    for line in result.Lines()? {
        let mut area: Option<Area> = None;
        for word in line.Words()? {
            let r = word.BoundingRect()?;
            let (x, y, w, h) = (r.X / by, r.Y / by, r.Width / by, r.Height / by);
            area = Some(area.map_or(Area { x, y, w, h }, |a| {
                let right = (a.x + a.w).max(x + w);
                let bottom = (a.y + a.h).max(y + h);
                let (x, y) = (a.x.min(x), a.y.min(y));
                Area {
                    x,
                    y,
                    w: right - x,
                    h: bottom - y,
                }
            }));
        }
        if let Some(area) = area {
            lines.push(Text {
                text: line.Text()?.to_string_lossy(),
                area,
            });
        }
    }
    Ok(lines)
}

/// A picture of the screen from `left`, `top` (physical pixels).
#[cfg(windows)]
pub fn screen(left: i32, top: i32, width: i32, height: i32) -> Option<Picture> {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
    };
    if width <= 0 || height <= 0 {
        return None;
    }
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: the top row first.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: GDI objects made, used and let go here; `rgba` holds
    // `height` rows of `width` 4-byte pixels, as `info` says.
    let rows = unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(dc, bitmap.into());
        let copied = BitBlt(dc, 0, 0, width, height, Some(screen), left, top, SRCCOPY);
        // GetDIBits wants the bitmap out of the DC.
        SelectObject(dc, old);
        let rows = copied.map(|()| {
            GetDIBits(
                dc,
                bitmap,
                0,
                height as u32,
                Some(rgba.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            )
        });
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        rows
    };
    if rows.unwrap_or(0) != height {
        return None;
    }
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        // GDI leaves this at 0, which a picture takes for see-through.
        pixel[3] = 255;
    }
    Some(Picture {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `width` x `height`, each pixel from its place.
    fn picture(width: u32, height: u32, at: impl Fn(u32, u32) -> u8) -> Picture {
        Picture {
            width,
            height,
            rgba: (0..height)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .flat_map(|(x, y)| [at(x, y), 0, 0, 255])
                .collect(),
        }
    }

    fn reds(p: &Picture) -> Vec<u8> {
        p.rgba.as_chunks::<4>().0.iter().map(|p| p[0]).collect()
    }

    #[test]
    fn cut_keeps_to_the_picture() {
        let p = picture(4, 3, |x, y| (10 * y + x) as u8);
        let area = |x, y, w, h| Area { x, y, w, h };
        let c = p.cut(area(2.0, 1.0, 9.0, 9.0)).unwrap();
        assert_eq!((c.width, c.height), (2, 2));
        assert_eq!(reds(&c), [12, 13, 22, 23]);
        assert!(p.cut(area(5.0, 0.0, 2.0, 2.0)).is_none());
    }

    #[test]
    fn scaled_blends_and_keeps_the_picture_upright() {
        let p = picture(2, 1, |x, _| 100 * x as u8);
        let big = p.scaled(2.0);
        assert_eq!((big.width, big.height), (4, 2));
        assert_eq!(reds(&big)[..4], [0, 25, 75, 100]);
        assert!(big.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        let small = picture(4, 2, |x, _| if x < 2 { 0 } else { 200 }).scaled(0.5);
        assert_eq!((small.width, small.height), (2, 1));
        assert!(reds(&small)[0] < 50 && reds(&small)[1] > 150);
    }

    #[test]
    fn beside_joins_the_rows() {
        let a = picture(1, 2, |_, y| y as u8);
        let b = picture(2, 2, |x, y| (10 + 10 * y + x) as u8);
        assert_eq!(reds(&beside(&a, &b)), [0, 10, 11, 1, 20, 21]);
    }

    #[test]
    fn a_black_screen_is_blank() {
        assert!(picture(3, 3, |_, _| 0).is_blank());
        assert!(!picture(3, 3, |x, _| x as u8).is_blank());
    }

    /// The boss's bar and the notice in a drawn screen, at the sizes a 4K, a
    /// 1440p and a 1080p screen show them.
    #[cfg(windows)]
    #[test]
    fn a_boss_fights_end_is_read_at_every_size() {
        let png = include_bytes!("../../../fixtures/boss_watch/drawn-1440p.png");
        let ([width, height], rgba) = crate::gui::png_rgba(png).unwrap();
        let whole = Picture {
            width,
            height,
            rgba,
        };
        for by in [1.5, 1.0, 0.75] {
            let shown = whole.scaled(by);
            let (life, completed) = boss_fight(&shown);
            let life = life.unwrap_or_else(|| panic!("no bar at {by}"));
            assert!((life - 0.4).abs() < 0.03, "{life} at {by}");
            assert!(completed, "no notice at {by}");
        }
        // The Death Summary's words aren't the notice's.
        let png = include_bytes!("../../../fixtures/recap/summary-4k.png");
        let ([width, height], rgba) = crate::gui::png_rgba(png).unwrap();
        assert!(!map_completed(&Picture {
            width,
            height,
            rgba,
        }));
    }

    /// Windows' own reading of a real summary, at the sizes a 4K, a 1440p
    /// and a 1080p screen show it.
    #[cfg(windows)]
    #[test]
    fn windows_reads_a_real_summary_at_every_size() {
        let png = include_bytes!("../../../fixtures/recap/summary-4k.png");
        let ([width, height], rgba) = crate::gui::png_rgba(png).unwrap();
        let whole = Picture {
            width,
            height,
            rgba,
        };
        for by in [1.0, 0.667, 0.5] {
            let shown = if by == 1.0 {
                whole.clone()
            } else {
                whole.scaled(by)
            };
            let (recap, cut) =
                read(&shown).unwrap_or_else(|e| panic!("{by}: {e} ({:?})", reader().is_some()));
            assert_eq!(
                recap,
                Recap {
                    total: 7301,
                    seconds: Some(8.6),
                    damage: [846, 3381, 0, 3074, 0],
                    hits: Some(5),
                    attackers: Vec::new(),
                    sure: true,
                },
                "at {by}"
            );
            // Cut to the panel: the screen's right edge is gone.
            assert!(cut.width < shown.width && cut.height < shown.height);
        }
        // Without it: only the panel's lower half.
        let half = whole.cut(Area {
            x: 0.0,
            y: 500.0,
            w: 1483.0,
            h: 464.0,
        });
        assert_eq!(read(&half.unwrap()).err(), Some(Problem::NoSummary));
    }
}
