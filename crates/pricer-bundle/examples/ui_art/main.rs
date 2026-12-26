//! Takes many of the game's pictures out at once, to look through them (the
//! app's `game-files --extract` takes one, opening the index each time). For
//! whoever designs a window; the app itself never runs this, so it is an
//! example and not a command.
//!
//! ```sh
//! cargo run --release -p pricer-bundle --example ui_art -- <game folder> <out folder> <patterns file> [largest side]
//! ```
//!
//! Each line of the patterns file is words a path must all hold; `-word` is
//! one it mustn't, and `=folder` is what the path's own folder must end with
//! (so not a folder below it). A path that fits any line is taken. The out folder gets:
//! - `files/<path>`: a `.dds` as PNG, whole (untrimmed), anything else as is.
//!   One longer than `largest side` is shrunk to fit it, for looking at only;
//! - `index.tsv`: path, width, height, and the part that isn't fully clear
//!   (x, y, width, height), since the game pads its pictures. Always the
//!   sizes in the game, shrunk or not.
//!
//! Most pictures come twice, `<folder>/4k/<name>` at twice the size of
//! `<folder>/<name>`: only the 4K one is taken.
//!
//! `core.txt` and `rest.txt` beside this file are the patterns the app's list
//! (`ui_art.txt`, `docs/ui-art.md`) was made with: the art for windows, and everything else
//! (old leagues, the shop's banners) worth no more than a small look.
//!
//! What comes out is GGG's art: keep it out of the repository, which is
//! public. The app's list names pieces by their path only.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use pricer_bundle::{GameFiles, dds};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (game, out, patterns, largest) = match args.as_slice() {
        [game, out, patterns] => (game, out, patterns, usize::MAX),
        [game, out, patterns, largest] => (game, out, patterns, largest.parse()?),
        _ => {
            return Err(
                "usage: ui_art <game folder> <out folder> <patterns file> [largest side]".into(),
            );
        }
    };
    let (game, out) = (PathBuf::from(game), PathBuf::from(out));
    let patterns = std::fs::read_to_string(patterns)?;
    let patterns: Vec<&str> = patterns.lines().filter(|l| !l.trim().is_empty()).collect();

    let paths: Vec<String> = GameFiles::all_paths(&game)?
        .into_iter()
        .filter(|path| patterns.iter().any(|p| fits(&path.to_lowercase(), p)))
        .collect();
    let in_4k: HashSet<String> = paths
        .iter()
        .filter(|path| path.contains("/4k/"))
        .map(|path| path.replace("/4k/", "/"))
        .collect();
    let paths: Vec<String> = paths
        .into_iter()
        .filter(|path| !in_4k.contains(path))
        .collect();
    println!("{} files fit", paths.len());
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let files = GameFiles::open_for(&game, &paths)?;

    let mut index = String::from("path\twidth\theight\tx\ty\tw\th\n");
    let (mut taken, mut failed) = (0, 0);
    files.read_each(&paths, |path, bytes| {
        let done = bytes
            .map_err(|e| e.to_string())
            .and_then(|bytes| save(&out, path, &bytes, largest));
        match done {
            Ok(line) => {
                taken += 1;
                index.push_str(&line);
            }
            // Some hold a format the app has no use for: said, and passed.
            Err(e) => {
                failed += 1;
                eprintln!("{path}: {e}");
            }
        }
    });
    std::fs::write(out.join("index.tsv"), index)?;
    println!("{taken} taken, {failed} failed");
    Ok(())
}

/// Whether `path` (lowercase) holds every word of `pattern`, none of its
/// `-words`, and sits right in its `=folder`.
fn fits(path: &str, pattern: &str) -> bool {
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    pattern.split_whitespace().all(|word| {
        let word = word.to_lowercase();
        if let Some(not) = word.strip_prefix('-') {
            !path.contains(not)
        } else if let Some(end) = word.strip_prefix('=') {
            folder.ends_with(end)
        } else {
            path.contains(&word)
        }
    })
}

/// Writes one file under `out`, and gives its line of the index (none for
/// what isn't a picture).
fn save(out: &Path, path: &str, bytes: &[u8], largest: usize) -> Result<String, String> {
    // A path out of the game's index is still only data: never let one
    // climb out of the folder asked for.
    if path
        .split('/')
        .any(|part| part == ".." || part.contains(':'))
        || path.starts_with('/')
    {
        return Err("not a path to write".into());
    }
    let mut file = out.join("files").join(path);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    if !path.to_lowercase().ends_with(".dds") {
        std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
        return Ok(String::new());
    }
    let image = dds::decode(bytes).map_err(|e| e.to_string())?;
    let png = dds::to_png(&shrunk(&image, largest)).map_err(|e| e.to_string())?;
    file.set_extension("png");
    std::fs::write(&file, png).map_err(|e| e.to_string())?;
    let [x, y, w, h] = drawn(&image);
    let mut line = String::new();
    let _ = writeln!(
        line,
        "{path}\t{}\t{}\t{x}\t{y}\t{w}\t{h}",
        image.width, image.height
    );
    Ok(line)
}

/// The part of `image` that isn't fully clear: x, y, width, height (zeros
/// for a blank one).
fn drawn(image: &dds::Image) -> [usize; 4] {
    let w = image.width as usize;
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for (i, px) in image.rgba.as_chunks::<4>().0.iter().enumerate() {
        if px[3] > 0 {
            let (x, y) = (i % w, i / w);
            (x0, y0) = (x0.min(x), y0.min(y));
            (x1, y1) = (x1.max(x + 1), y1.max(y + 1));
        }
    }
    if x1 == 0 {
        return [0; 4];
    }
    [x0, y0, x1 - x0, y1 - y0]
}

/// `image` with neither side longer than `largest`: every square of pixels
/// averaged into one, a whole number of pixels a side, which is plenty for
/// looking at. Colours are weighed by how solid they are, or the black the
/// game leaves under clear pixels would darken every edge.
fn shrunk(image: &dds::Image, largest: usize) -> dds::Image {
    let (w, h) = (image.width as usize, image.height as usize);
    let by = w.max(h).div_ceil(largest.max(1));
    if by <= 1 {
        return image.clone();
    }
    let (sw, sh) = (w.div_ceil(by), h.div_ceil(by));
    let mut rgba = Vec::with_capacity(sw * sh * 4);
    for sy in 0..sh {
        for sx in 0..sw {
            let (mut sums, mut alpha, mut count) = ([0u64; 3], 0u64, 0u64);
            for y in sy * by..((sy + 1) * by).min(h) {
                for x in sx * by..((sx + 1) * by).min(w) {
                    let px = &image.rgba[(y * w + x) * 4..][..4];
                    let a = u64::from(px[3]);
                    for (sum, &colour) in sums.iter_mut().zip(px) {
                        *sum += u64::from(colour) * a;
                    }
                    alpha += a;
                    count += 1;
                }
            }
            rgba.extend(sums.map(|sum| (sum / alpha.max(1)) as u8));
            rgba.push((alpha / count) as u8);
        }
    }
    dds::Image {
        width: sw as u32,
        height: sh as u32,
        rgba,
    }
}
