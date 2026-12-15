//! Reading the game's log, `logs/Client.txt` in the install, as it grows.
//! Read-only, like the rest of this crate: the file is opened for reading
//! each time (the game keeps writing it), and nothing is ever written.
//! What its lines mean is `pricer_core::client_log`.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::locate;

/// The most read in one go: a poll after a long pause, or the tail read at
/// start, never holds more than this (the log grows by megabytes a session).
pub const MAX_READ: u64 = 4 * 1024 * 1024;

/// The log of an install folder.
pub fn path(game_dir: &Path) -> PathBuf {
    game_dir.join("logs").join("Client.txt")
}

/// Where the standalone client installs by default (its log is beside it;
/// its game files aren't readable here, but its log is).
const STANDALONE: &[&str] = &[
    r"C:\Program Files (x86)\Grinding Gear Games\Path of Exile 2",
    r"C:\Program Files\Grinding Gear Games\Path of Exile 2",
];

/// The log to read: `configured`'s when a folder is given, else the most
/// recently written one of the installs found (an old install elsewhere
/// keeps its own, stale log).
pub fn find(configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = configured {
        let log = path(dir);
        return log.is_file().then_some(log);
    }
    locate::candidates()
        .into_iter()
        .chain(STANDALONE.iter().map(PathBuf::from))
        .map(|d| path(&d))
        .filter_map(|log| Some((modified(&log)?, log)))
        .max_by_key(|(time, _)| *time)
        .map(|(_, log)| log)
}

fn modified(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).ok()?.modified().ok()
}

/// The complete lines in the last `max` bytes of the log (at most
/// [`MAX_READ`]), oldest first: what happened lately, read at start.
pub fn last_lines(log: &Path, max: u64) -> io::Result<Vec<String>> {
    Ok(last_lines_to(log, max)?.0)
}

/// [`last_lines`], and the byte after the last complete line read: where a
/// [`Tail`] goes on from, so nothing written meanwhile (or a line still
/// being written) is lost.
pub fn last_lines_to(log: &Path, max: u64) -> io::Result<(Vec<String>, u64)> {
    let mut file = File::open(log)?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(max.min(MAX_READ));
    // The byte before the start is read too: it says whether the first
    // line is whole (it follows a newline) or cut.
    let read_from = start.saturating_sub(1);
    file.seek(SeekFrom::Start(read_from))?;
    let mut bytes = Vec::new();
    file.take(len - read_from).read_to_end(&mut bytes)?;
    let from = if start == 0 {
        0
    } else {
        after_first_newline(&bytes)
    };
    // A last line without its newline may still be being written: left
    // for the tail.
    let complete = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let lines = split(&bytes[from.min(complete)..complete]);
    Ok((lines, read_from + complete as u64))
}

/// Where the first whole line of `bytes` starts: after its first newline
/// (`bytes` starts one byte before the part wanted, so a part starting on a
/// line's first byte keeps that line).
fn after_first_newline(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .position(|&b| b == b'\n')
        .map_or(bytes.len(), |i| i + 1)
}

/// Follows the log from where it was opened: each [`Tail::poll`] gives the
/// lines written since the last.
#[derive(Debug)]
pub struct Tail {
    log: PathBuf,
    /// Where the next read starts.
    pos: u64,
    /// The start of a line whose newline isn't written yet.
    partial: Vec<u8>,
}

impl Tail {
    /// Follows `log` from its current end: only what is written next.
    pub fn from_end(log: &Path) -> io::Result<Tail> {
        let pos = std::fs::metadata(log)?.len();
        Ok(Tail::from(log, pos))
    }

    /// Follows `log` from byte `pos`.
    pub fn from(log: &Path, pos: u64) -> Tail {
        Tail {
            log: log.to_owned(),
            pos,
            partial: Vec::new(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.log
    }

    /// The complete lines written since the last poll, oldest first. When
    /// more than [`MAX_READ`] was written, the older part is skipped. When
    /// the file got shorter (deleted, or emptied by the user), it is read
    /// again from its start.
    pub fn poll(&mut self) -> io::Result<Vec<String>> {
        let mut file = File::open(&self.log)?;
        let len = file.metadata()?.len();
        if len < self.pos {
            self.pos = 0;
            self.partial.clear();
        }
        if len == self.pos {
            return Ok(Vec::new());
        }
        let mut start = self.pos;
        let mut skipped = false;
        if len - start > MAX_READ {
            // From the byte before the last MAX_READ: whether it is a
            // newline says if the first line read is whole.
            start = len - MAX_READ - 1;
            skipped = true;
            self.partial.clear();
        }
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.take(len - start).read_to_end(&mut bytes)?;
        self.pos = start + bytes.len() as u64;
        let mut from = 0;
        if skipped {
            // Skipped into the middle of a line: drop up to its end.
            from = after_first_newline(&bytes);
        }
        let mut chunk = std::mem::take(&mut self.partial);
        chunk.extend_from_slice(&bytes[from..]);
        let complete = chunk.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        self.partial = chunk.split_off(complete);
        Ok(split(&chunk))
    }
}

/// Lines of `bytes` (which end with a newline, or are empty), without their
/// `\r\n` or `\n`. Not UTF-8 in places becomes U+FFFD.
fn split(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|&b| b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| String::from_utf8_lossy(l.strip_suffix(b"\r").unwrap_or(l)).into_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn append(file: &Path, text: &str) {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(file)
            .unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }

    #[test]
    fn a_tail_gives_whole_lines_as_they_are_written() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("Client.txt");
        append(&log, "old line\r\n");
        let mut tail = Tail::from_end(&log).unwrap();
        assert!(tail.poll().unwrap().is_empty());

        append(&log, "first\r\nsecond, half");
        assert_eq!(tail.poll().unwrap(), ["first"]);
        append(&log, " done\r\nthird\r\n");
        assert_eq!(tail.poll().unwrap(), ["second, half done", "third"]);
        assert!(tail.poll().unwrap().is_empty());

        // Emptied (or replaced by a shorter file): read from the start.
        std::fs::write(&log, "new\r\n").unwrap();
        assert_eq!(tail.poll().unwrap(), ["new"]);

        // Bytes that aren't UTF-8 don't stop the reading.
        std::fs::OpenOptions::new()
            .append(true)
            .open(&log)
            .unwrap()
            .write_all(b"bad \xff byte\n")
            .unwrap();
        assert_eq!(tail.poll().unwrap(), ["bad \u{fffd} byte"]);
    }

    #[test]
    fn a_long_pause_skips_to_the_last_megabytes() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("Client.txt");
        std::fs::write(&log, "").unwrap();
        let mut tail = Tail::from_end(&log).unwrap();
        let line = "x".repeat(99) + "\n";
        let count = (MAX_READ as usize / line.len()) + 50;
        append(&log, &line.repeat(count));
        append(&log, "last\n");
        let lines = tail.poll().unwrap();
        assert_eq!(lines.last().map(String::as_str), Some("last"));
        assert!(lines.len() < count, "older lines skipped");
        assert!(
            lines[..lines.len() - 1].iter().all(|l| l.len() == 99),
            "no cut line"
        );
    }

    #[test]
    fn the_last_lines_leave_out_cut_ones() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("Client.txt");
        std::fs::write(&log, "aaaa\nbbbb\ncccc\ndd").unwrap();
        assert_eq!(last_lines(&log, 1000).unwrap(), ["aaaa", "bbbb", "cccc"]);
        // 10 bytes back starts inside "bbbb"; "dd" has no newline yet.
        assert_eq!(last_lines(&log, 10).unwrap(), ["cccc"]);
        assert_eq!(last_lines(&log, 0).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn the_last_lines_keep_a_line_the_read_starts_on() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("Client.txt");
        // 17 bytes; the last 7 are "cccc\ndd": "cccc" is whole.
        std::fs::write(&log, "aaaa\nbbbb\ncccc\ndd").unwrap();
        assert_eq!(last_lines(&log, 7).unwrap(), ["cccc"]);
        assert_eq!(last_lines_to(&log, 7).unwrap().1, 15);
        // 8 back starts on the newline before "cccc": still whole.
        assert_eq!(last_lines(&log, 8).unwrap(), ["cccc"]);
        // 6 back starts inside "cccc": left out.
        assert_eq!(last_lines(&log, 6).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn a_skip_landing_on_a_line_start_keeps_that_line() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("Client.txt");
        std::fs::write(&log, "").unwrap();
        let mut tail = Tail::from_end(&log).unwrap();
        // MAX_READ + 64 bytes of 64-byte lines: the skip lands on a line's
        // first byte, so every line in the last MAX_READ bytes is whole.
        let line = "y".repeat(63) + "\n";
        let count = MAX_READ as usize / line.len() + 1;
        append(&log, &line.repeat(count));
        let lines = tail.poll().unwrap();
        assert_eq!(lines.len(), count - 1);
        append(&log, "next\n");
        assert_eq!(tail.poll().unwrap(), ["next"]);
    }

    #[test]
    fn a_configured_folder_gives_its_log_only_if_there() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(find(Some(dir.path())), None);
        std::fs::create_dir(dir.path().join("logs")).unwrap();
        std::fs::write(path(dir.path()), "x\n").unwrap();
        assert_eq!(find(Some(dir.path())), Some(path(dir.path())));
    }
}
