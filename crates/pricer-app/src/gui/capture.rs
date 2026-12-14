//! Copying the item under the cursor, the one way the game allows: when Path
//! of Exile 2 is the foreground window, send Ctrl+Alt+C once, wait for the
//! clipboard to change, read it, and put back what was there.

use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_C, VK_CONTROL, VK_MENU, VK_SHIFT,
};

use super::win::{self, Window};

/// How long to wait for the hotkey's keys to be let go before copying.
const RELEASE_WAIT: Duration = Duration::from_millis(300);
/// How long the game has to put the item on the clipboard.
const COPY_WAIT: Duration = Duration::from_millis(500);
const POLL: Duration = Duration::from_millis(10);

#[derive(Debug)]
pub struct Captured {
    pub text: String,
    pub game: Window,
}

#[derive(Debug)]
pub enum CaptureError {
    /// Another window is in front: nothing was sent.
    NotTheGame(String),
    /// The game copied nothing (no item under the cursor).
    NothingCopied,
    Clipboard(String),
    Keystroke,
}

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotTheGame(title) => {
                write!(f, "the foreground window is {title:?}, not the game")
            }
            Self::NothingCopied => write!(f, "no item under the cursor"),
            Self::Clipboard(e) => write!(f, "clipboard: {e}"),
            Self::Keystroke => write!(f, "could not send the copy shortcut"),
        }
    }
}

/// Copies the item under the cursor. `hotkey_vk` is the hotkey's main key,
/// waited on so the game doesn't see it held during the copy.
pub fn capture(
    window_title: &str,
    hotkey_vk: Option<u16>,
    restore: bool,
) -> Result<Captured, CaptureError> {
    let (game, title) = win::foreground().ok_or_else(|| CaptureError::NotTheGame(String::new()))?;
    if title != window_title {
        return Err(CaptureError::NotTheGame(title));
    }
    wait_released(hotkey_vk);

    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| CaptureError::Clipboard(e.to_string()))?;
    let previous = clipboard.get_text().ok();
    // SAFETY: a plain query.
    let before = unsafe { GetClipboardSequenceNumber() };

    // Checked again just before the keys go: waiting for the hotkey's keys
    // and reading the clipboard take time, and an Alt-Tab or a window
    // that takes the focus meanwhile must not get the copy (rule 3).
    match win::foreground() {
        Some((now, title)) if now == game && title == window_title => {}
        Some((_, title)) => return Err(CaptureError::NotTheGame(title)),
        None => return Err(CaptureError::NotTheGame(String::new())),
    }
    send_copy()?;

    let started = Instant::now();
    let mut text = None;
    while started.elapsed() < COPY_WAIT {
        sleep(POLL);
        // SAFETY: a plain query.
        if unsafe { GetClipboardSequenceNumber() } != before {
            // The game may still be writing; give it a moment.
            sleep(POLL);
            text = clipboard.get_text().ok();
            break;
        }
    }
    tracing::debug!(elapsed = ?started.elapsed(), copied = text.is_some(), "clipboard");
    if restore
        && let Some(previous) = previous
        && let Err(e) = clipboard.set_text(previous)
    {
        tracing::warn!(error = %e, "could not restore the clipboard");
    }
    let text = text
        .filter(|t| !t.trim().is_empty())
        .ok_or(CaptureError::NothingCopied)?;
    Ok(Captured { text, game })
}

fn key_down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: a plain query.
    (unsafe { GetAsyncKeyState(i32::from(vk.0)) }) < 0
}

/// Waits (briefly) until the hotkey's main key and Shift are up, so the game
/// gets exactly Ctrl+Alt+C.
fn wait_released(hotkey_vk: Option<u16>) {
    let started = Instant::now();
    while started.elapsed() < RELEASE_WAIT {
        let held = hotkey_vk.is_some_and(|vk| key_down(VIRTUAL_KEY(vk))) || key_down(VK_SHIFT);
        if !held {
            return;
        }
        sleep(POLL);
    }
}

/// Ctrl+Alt+C, once, as one input: Ctrl and Alt down, C down and up, Alt and Ctrl up.
fn send_copy() -> Result<(), CaptureError> {
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [
        key(VK_CONTROL, false),
        key(VK_MENU, false),
        key(VK_C, false),
        key(VK_C, true),
        key(VK_MENU, true),
        key(VK_CONTROL, true),
    ];
    // SAFETY: a valid array of keyboard inputs and its element size.
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        Ok(())
    } else {
        Err(CaptureError::Keystroke)
    }
}

/// The virtual key of a hotkey's main key ("Ctrl+D" -> D), for letters,
/// digits and F1 to F24.
pub fn main_key_vk(hotkey: &str) -> Option<u16> {
    let key = hotkey.rsplit('+').next()?.trim().to_ascii_uppercase();
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => Some(c as u16),
        (Some('F'), Some(_)) => key[1..]
            .parse::<u16>()
            .ok()
            .filter(|n| (1..=24).contains(n))
            .map(|n| 0x6F + n),
        _ => None,
    }
}
