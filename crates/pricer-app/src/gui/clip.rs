//! What the clipboard held before a copy, saved and put back afterwards in
//! every format kept in memory: text, images (DIB), copied files, rich
//! text. arboard only does text here, so an image or files on the
//! clipboard were lost when an item was copied.

use std::thread::sleep;
use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};

/// The most kept: a bigger clipboard (a huge image) isn't copied in memory.
const MAX_BYTES: usize = 64 << 20;

/// The clipboard as it was: each format and its bytes.
#[derive(Debug, Default)]
pub struct Saved {
    formats: Vec<(u32, Vec<u8>)>,
    /// Something was there that couldn't be kept (a GDI format, or too big).
    pub incomplete: bool,
}

/// Formats whose data isn't global memory (bitmaps, metafiles, palettes,
/// owner-drawn and private GDI formats): Windows makes a bitmap from a DIB
/// again by itself.
fn in_memory(format: u32) -> bool {
    !matches!(format, 2 | 3 | 9 | 14 | 0x80..=0x8E | 0x0300..=0x03FF)
}

/// How long saving waits for the clipboard while another program has it
/// (before the copy: the keys wait on it, so it's kept short).
const SAVE_WAIT: Duration = Duration::from_millis(200);
/// How long putting it back waits. Right after the game's copy, clipboard
/// history and clipboard managers open the clipboard to read what came:
/// the 50 ms tried before often wasn't enough, and the user's clipboard
/// was then lost, with only a line in the log (audit, 2026-12-18). A
/// second here is better than losing what they had copied.
const RESTORE_WAIT: Duration = Duration::from_millis(1000);
const OPEN_POLL: Duration = Duration::from_millis(5);

/// Opens the clipboard, trying again while another program has it, for
/// up to `wait`.
fn open(wait: Duration) -> bool {
    // SAFETY: no owner window; closed by the caller.
    keep_trying(wait, OPEN_POLL, || unsafe { OpenClipboard(None) }.is_ok())
}

/// `attempt` tried every `poll` until it works or `wait` has passed.
fn keep_trying(wait: Duration, poll: Duration, mut attempt: impl FnMut() -> bool) -> bool {
    let started = std::time::Instant::now();
    loop {
        if attempt() {
            return true;
        }
        if started.elapsed() >= wait {
            return false;
        }
        sleep(poll);
    }
}

/// What the clipboard holds now, or `None` if it couldn't be opened.
pub fn save() -> Option<Saved> {
    if !open(SAVE_WAIT) {
        return None;
    }
    let mut saved = Saved::default();
    let mut total = 0;
    let mut format = 0;
    loop {
        // SAFETY: the clipboard is open.
        format = unsafe { EnumClipboardFormats(format) };
        if format == 0 {
            break;
        }
        if !in_memory(format) {
            saved.incomplete = true;
            continue;
        }
        // SAFETY: the clipboard is open; the handle is read, not kept.
        let Ok(handle) = (unsafe { GetClipboardData(format) }) else {
            continue;
        };
        let memory = HGLOBAL(handle.0);
        // SAFETY: a global memory handle from the clipboard.
        let size = unsafe { GlobalSize(memory) };
        if size == 0 {
            continue;
        }
        if total + size > MAX_BYTES {
            saved.incomplete = true;
            continue;
        }
        // SAFETY: locked for the copy, then unlocked; `size` is its size.
        unsafe {
            let at = GlobalLock(memory);
            if at.is_null() {
                continue;
            }
            let bytes = std::slice::from_raw_parts(at.cast::<u8>(), size).to_vec();
            let _ = GlobalUnlock(memory);
            saved.formats.push((format, bytes));
        }
        total += size;
    }
    // SAFETY: opened above.
    let _ = unsafe { CloseClipboard() };
    Some(saved)
}

/// Puts `saved` back: the clipboard holds what it did before (nothing, if
/// it was empty).
pub fn restore(saved: &Saved) -> Result<(), String> {
    if !open(RESTORE_WAIT) {
        return Err("the clipboard is in use by another program".into());
    }
    // SAFETY: the clipboard is open; each block is handed to it, or freed
    // if it isn't taken.
    let result = unsafe {
        EmptyClipboard().map_err(|e| e.to_string()).map(|()| {
            for (format, bytes) in &saved.formats {
                let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else {
                    continue;
                };
                let at = GlobalLock(memory);
                if at.is_null() {
                    let _ = GlobalFree(Some(memory));
                    continue;
                }
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast::<u8>(), bytes.len());
                let _ = GlobalUnlock(memory);
                if SetClipboardData(*format, Some(HANDLE(memory.0))).is_err() {
                    let _ = GlobalFree(Some(memory));
                }
            }
        })
    };
    // SAFETY: opened above.
    let _ = unsafe { CloseClipboard() };
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    // Audit: the clipboard held for 100 ms by another program (clipboard
    // history reading the game's copy) made the restore give up after
    // 50 ms, and the user's clipboard was lost.
    #[test]
    fn a_clipboard_held_a_while_is_still_put_back() {
        let freed = std::time::Instant::now() + Duration::from_millis(100);
        assert!(keep_trying(
            RESTORE_WAIT,
            OPEN_POLL,
            || std::time::Instant::now() >= freed
        ));
        assert!(!keep_trying(Duration::from_millis(20), OPEN_POLL, || false));
    }

    /// Uses this machine's clipboard (put back after): run by hand.
    #[test]
    #[ignore = "uses the real clipboard"]
    fn text_and_binary_formats_come_back() {
        use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
        let original = save().expect("the clipboard opens");
        // SAFETY: a static, NUL-terminated name.
        let custom = unsafe { RegisterClipboardFormatW(windows::core::w!("poe2-pricer-test")) };
        assert_ne!(custom, 0);
        let text: Vec<u8> = "hello\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let made = Saved {
            formats: vec![(13, text.clone()), (custom, vec![1, 2, 3, 250])],
            incomplete: false,
        };
        restore(&made).unwrap();
        let back = save().unwrap();
        restore(&original).unwrap();
        let get = |f: u32| {
            back.formats
                .iter()
                .find(|(g, _)| *g == f)
                .map(|(_, b)| b.clone())
        };
        assert_eq!(get(custom).as_deref(), Some(&[1u8, 2, 3, 250][..]));
        assert!(
            get(13).is_some_and(|b| b.starts_with(&text)),
            "{:?}",
            get(13)
        );
    }

    #[test]
    fn gdi_formats_are_not_read_as_memory() {
        for gdi in [2, 3, 9, 14, 0x80, 0x82, 0x300, 0x3FF] {
            assert!(!in_memory(gdi), "{gdi:#x}");
        }
        // Text, Unicode text, a DIB, copied files, a registered format.
        for kept in [1, 13, 8, 17, 15, 0xC0FE] {
            assert!(in_memory(kept), "{kept:#x}");
        }
    }
}
