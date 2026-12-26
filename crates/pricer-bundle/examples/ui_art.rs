//! Takes many of the game's pictures out at once, to look through them (the
//! app's `game-files --extract` takes one, opening the index each time). For
//! whoever designs a window; the app itself never runs this, so it is an
//! example and not a command.
//!
//! ```sh
//! cargo run --release -p pricer-bundle --example ui_art -- <game folder> <out folder> <patterns file>
//! ```
//!
//! Each line of the patterns file is words a path must all hold; `-word` is
//! one it mustn't. A path that fits any line is taken. The out folder gets:
//! - `files/<path>`: a `.dds` as PNG, whole (untrimmed), anything else as is;
//! - `index.tsv`: path, width, height, and the part that isn't fully clear
//!   (x, y, width, height), since the game pads its pictures.
//!
//! What comes out is GGG's art: keep it out of the repository, which is
//! public. `docs/ui-art.md` names pieces by their path only.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use pricer_bundle::{GameFiles, dds};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [game, out, patterns] = args.as_slice() else {
        return Err("usage: ui_art <game folder> <out folder> <patterns file>".into());
    };
    let (game, out) = (PathBuf::from(game), PathBuf::from(out));
    let patterns = std::fs::read_to_string(patterns)?;
    let patterns: Vec<&str> = patterns.lines().filter(|l| !l.trim().is_empty()).collect();

    let paths: Vec<String> = GameFiles::all_paths(&game)?
        .into_iter()
        .filter(|path| patterns.iter().any(|p| fits(&path.to_lowercase(), p)))
        .collect();
    println!("{} files fit", paths.len());
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let files = GameFiles::open_for(&game, &paths)?;

    let mut index = String::from("path\twidth\theight\tx\ty\tw\th\n");
    let (mut taken, mut failed) = (0, 0);
    files.read_each(&paths, |path, bytes| {
        let done = bytes
            .map_err(|e| e.to_string())
            .and_then(|bytes| save(&out, path, &bytes));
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

/// Whether `path` (lowercase) holds every word of `pattern` and none of its
/// `-words`.
fn fits(path: &str, pattern: &str) -> bool {
    pattern
        .split_whitespace()
        .all(|word| match word.strip_prefix('-') {
            Some(not) => !path.contains(&not.to_lowercase()),
            None => path.contains(&word.to_lowercase()),
        })
}

/// Writes one file under `out`, and gives its line of the index (none for
/// what isn't a picture).
fn save(out: &Path, path: &str, bytes: &[u8]) -> Result<String, String> {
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
    let png = dds::to_png(&image).map_err(|e| e.to_string())?;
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
