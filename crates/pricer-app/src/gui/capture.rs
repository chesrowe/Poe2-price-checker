//! Copying the item under the cursor, the one way the game allows: when Path
//! of Exile 2 is the foreground window, send Ctrl+Alt+C once, wait for the
//! clipboard to change, read it, and put back what was there.

use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_C, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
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
    /// Shift or Win was still held: with it the game would see another
    /// combination, so nothing was sent.
    KeysHeld,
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
            Self::KeysHeld => write!(
                f,
                "Shift or Win was still held, so nothing was sent: let go of them and press the hotkey again"
            ),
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
    wait_released(hotkey_vk)?;

    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| CaptureError::Clipboard(e.to_string()))?;
    // Every format, not just text: an image or copied files come back too.
    let previous = if restore { super::clip::save() } else { None };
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
    send_copy(key_down(VK_CONTROL), key_down(VK_MENU))?;

    let started = Instant::now();
    let mut text = None;
    let mut changed = false;
    while started.elapsed() < COPY_WAIT {
        sleep(POLL);
        // SAFETY: a plain query.
        changed = changed || unsafe { GetClipboardSequenceNumber() } != before;
        if changed {
            // The game may still have the clipboard open: tried until it
            // can be read, within the wait.
            text = clipboard.get_text().ok();
            if text.is_some() {
                break;
            }
        }
    }
    tracing::debug!(elapsed = ?started.elapsed(), copied = text.is_some(), "clipboard");
    // SAFETY: a plain query. (Read again: a copy may have come late.)
    let moved = changed || unsafe { GetClipboardSequenceNumber() } != before;
    match previous {
        // Nothing was copied: the clipboard is as it was, every format of
        // it, so it isn't emptied and written again (what couldn't be kept,
        // a GDI format or one over 64 MB, would be lost for nothing).
        Some(_) if !moved => {}
        Some(previous) => {
            if previous.incomplete {
                tracing::info!(
                    "part of the clipboard (a GDI format, or over 64 MB) couldn't be kept"
                );
            }
            if let Err(e) = super::clip::restore(&previous) {
                tracing::warn!(error = %e, "could not restore the clipboard");
            }
        }
        None if restore => tracing::warn!("the clipboard couldn't be read, so it isn't put back"),
        None => {}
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

/// Shift or Win held: either would make the copy another combination.
fn other_modifier_held() -> bool {
    key_down(VK_SHIFT) || key_down(VK_LWIN) || key_down(VK_RWIN)
}

/// Waits (briefly) until the hotkey's main key, Shift and Win are up, so the
/// game gets exactly Ctrl+Alt+C. Shift or Win still held then is an error:
/// nothing is sent rather than another combination.
fn wait_released(hotkey_vk: Option<u16>) -> Result<(), CaptureError> {
    let started = Instant::now();
    loop {
        let main = hotkey_vk.is_some_and(|vk| key_down(VIRTUAL_KEY(vk)));
        let other = other_modifier_held();
        if !main && !other {
            return Ok(());
        }
        if started.elapsed() >= RELEASE_WAIT {
            return if other {
                Err(CaptureError::KeysHeld)
            } else {
                Ok(())
            };
        }
        sleep(POLL);
    }
}

/// The key presses for Ctrl+Alt+C, leaving out the modifiers already held.
fn copy_keys(ctrl_held: bool, alt_held: bool) -> Vec<(VIRTUAL_KEY, bool)> {
    let mut down = Vec::new();
    if !ctrl_held {
        down.push(VK_CONTROL);
    }
    if !alt_held {
        down.push(VK_MENU);
    }
    let mut keys: Vec<(VIRTUAL_KEY, bool)> = down.iter().map(|&vk| (vk, false)).collect();
    keys.push((VK_C, false));
    keys.push((VK_C, true));
    keys.extend(down.iter().rev().map(|&vk| (vk, true)));
    keys
}

/// Ctrl+Alt+C, once, as one input: Ctrl and Alt down, C down and up, Alt and
/// Ctrl up. A Ctrl or Alt the user still holds (from a hotkey like Ctrl+D)
/// isn't pressed and let go again: that would leave it up for the game while
/// the user holds it, and the next press of D would reach the game as d.
fn send_copy(ctrl_held: bool, alt_held: bool) -> Result<(), CaptureError> {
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
    let inputs = copy_keys(ctrl_held, alt_held)
        .into_iter()
        .map(|(vk, up)| key(vk, up))
        .collect::<Vec<_>>();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_modifiers_are_neither_pressed_nor_let_go() {
        let names = |keys: Vec<(VIRTUAL_KEY, bool)>| -> Vec<String> {
            keys.into_iter()
                .map(|(vk, up)| {
                    let name = match vk {
                        VK_CONTROL => "ctrl",
                        VK_MENU => "alt",
                        VK_C => "c",
                        _ => "?",
                    };
                    format!("{name}{}", if up { "^" } else { "v" })
                })
                .collect()
        };
        assert_eq!(
            names(copy_keys(false, false)),
            ["ctrlv", "altv", "cv", "c^", "alt^", "ctrl^"]
        );
        // Ctrl still held from Ctrl+D: the game sees it held throughout.
        assert_eq!(names(copy_keys(true, false)), ["altv", "cv", "c^", "alt^"]);
        assert_eq!(names(copy_keys(true, true)), ["cv", "c^"]);
    }
}
