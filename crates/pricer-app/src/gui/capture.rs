//! Copying the item under the cursor, the one way the game allows: when Path
//! of Exile 2 is the foreground window, send Ctrl+Alt+C once, wait for the
//! clipboard to change, read it, and put back what was there.

use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_A, VK_C, VK_CONTROL, VK_LWIN, VK_MENU, VK_RETURN,
    VK_RWIN, VK_SHIFT, VK_V,
};

use super::win::{self, Window};
use crate::clip_watch::ClipWatch;

/// How long to wait for the hotkey's keys to be let go before copying.
const RELEASE_WAIT: Duration = Duration::from_millis(300);
/// How long the game has to put the item on the clipboard.
const COPY_WAIT: Duration = Duration::from_millis(500);
const POLL: Duration = Duration::from_millis(10);
/// How long Ctrl and Alt stay down after C, before they're let go.
const RELEASE_DELAY: Duration = Duration::from_millis(10);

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

/// How long the game has to read the pasted chat line before the
/// clipboard is put back (MrW waits the same).
const PASTE_WAIT: Duration = Duration::from_millis(400);

/// Types one chat line into the game: Enter (opens the chat), Ctrl+A and
/// Ctrl+V (replaces anything typed there with the line, from the
/// clipboard), Enter (sends it). MrW Overlay's way (`PasteChatLine`):
/// pasting is one input however long the line, and doesn't depend on the
/// keyboard layout as typed characters would.
///
/// Used only for the loot filter's `/reloaditemfilter` after a loading
/// screen, the one input besides the price check's copy that the user
/// allowed (2026-12-19, rule 1). Like the copy, it is sent only while the
/// game is the foreground window by its exact title (rule 3), and not
/// while the user holds a modifier (the keys would become other
/// combinations). The clipboard is put back afterwards, unless something
/// else was copied meanwhile.
///
/// `clip` is told these writes are the app's own. Without that, an item put
/// back looked like one just copied in the game, and its price window opened
/// again after the loading screen (Ches, 2026-12-21).
pub fn send_chat_line(
    window_title: &str,
    line: &str,
    clip: &ClipWatch,
) -> Result<(), CaptureError> {
    let in_front = || match win::foreground() {
        Some((_, title)) if title == window_title => Ok(()),
        Some((_, title)) => Err(CaptureError::NotTheGame(title)),
        None => Err(CaptureError::NotTheGame(String::new())),
    };
    in_front()?;
    // Ctrl, Alt, Shift or Win held would turn Enter or the paste into
    // something else: give them a moment, then give up (the next loading
    // screen tries again).
    let started = Instant::now();
    while key_down(VK_CONTROL) || key_down(VK_MENU) || other_modifier_held() {
        if started.elapsed() >= RELEASE_WAIT {
            return Err(CaptureError::KeysHeld);
        }
        sleep(POLL);
    }
    // From here, not from the top: nothing is written while waiting for the
    // keys, and an item the player copies then should still be priced.
    // Dropped on every way out, after the clipboard is put back.
    let _own = clip.own_writes();
    let previous = super::clip::save();
    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| CaptureError::Clipboard(e.to_string()))?;
    clipboard
        .set_text(line)
        .map_err(|e| CaptureError::Clipboard(e.to_string()))?;
    // Checked again just before the keys: the clipboard took a moment.
    if let Err(e) = in_front() {
        restore_unless_changed(&mut clipboard, line, previous.as_ref());
        return Err(e);
    }
    let sent = send_keys(&[
        (VK_RETURN, false),
        (VK_RETURN, true),
        (VK_CONTROL, false),
        (VK_A, false),
        (VK_A, true),
        (VK_V, false),
        (VK_V, true),
        (VK_CONTROL, true),
        (VK_RETURN, false),
        (VK_RETURN, true),
    ]);
    sleep(PASTE_WAIT);
    restore_unless_changed(&mut clipboard, line, previous.as_ref());
    if sent {
        Ok(())
    } else {
        Err(CaptureError::Keystroke)
    }
}

/// Puts the user's clipboard back, if it still holds our line (something
/// they copied meanwhile is left alone).
fn restore_unless_changed(
    clipboard: &mut arboard::Clipboard,
    line: &str,
    previous: Option<&super::clip::Saved>,
) {
    let Some(previous) = previous else { return };
    if clipboard.get_text().ok().as_deref() == Some(line)
        && let Err(e) = super::clip::restore(previous)
    {
        tracing::warn!(error = %e, "could not restore the clipboard after the filter reload");
    }
}

/// The clipboard's sequence number: it moves each time anything is put on it.
pub fn clipboard_sequence() -> u32 {
    // SAFETY: a plain query.
    unsafe { GetClipboardSequenceNumber() }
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

/// Ctrl+Alt+C in two parts: the presses (Ctrl and Alt down, C down and up)
/// and, sent [`RELEASE_DELAY`] later, the releases (Alt and Ctrl up). A
/// modifier the user already holds is left out of both.
#[derive(Debug, PartialEq, Eq)]
struct CopyKeys {
    press: Vec<(VIRTUAL_KEY, bool)>,
    release: Vec<(VIRTUAL_KEY, bool)>,
}

fn copy_keys(ctrl_held: bool, alt_held: bool) -> CopyKeys {
    let mut down = Vec::new();
    if !ctrl_held {
        down.push(VK_CONTROL);
    }
    if !alt_held {
        down.push(VK_MENU);
    }
    let mut press: Vec<(VIRTUAL_KEY, bool)> = down.iter().map(|&vk| (vk, false)).collect();
    press.push((VK_C, false));
    press.push((VK_C, true));
    let release = down.iter().rev().map(|&vk| (vk, true)).collect();
    CopyKeys { press, release }
}

/// Ctrl+Alt+C, once: Ctrl and Alt down, C down and up, then, a moment
/// later, Alt and Ctrl up. Sent in one go, the game sometimes dropped the
/// releases (the spec and EE2 both wait about 10 ms): it then saw Alt still
/// held, and Alt over an item locks its tooltip, so the tooltip stayed
/// pinned on screen until the item was picked up.
///
/// A Ctrl or Alt the user still holds (from a hotkey like Ctrl+D) isn't
/// pressed and let go again: that would leave it up for the game while the
/// user holds it, and the next press of D would reach the game as d.
fn send_copy(ctrl_held: bool, alt_held: bool) -> Result<(), CaptureError> {
    let keys = copy_keys(ctrl_held, alt_held);
    let pressed = send_keys(&keys.press);
    sleep(RELEASE_DELAY);
    // Always let go, even if the presses failed part-way: a modifier left
    // down is what pins the tooltip.
    let released = send_keys(&keys.release);
    if pressed && released {
        Ok(())
    } else {
        Err(CaptureError::Keystroke)
    }
}

/// Sends key events as one input; true if every one went.
fn send_keys(keys: &[(VIRTUAL_KEY, bool)]) -> bool {
    if keys.is_empty() {
        return true;
    }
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
    let inputs = keys.iter().map(|&(vk, up)| key(vk, up)).collect::<Vec<_>>();
    // SAFETY: a valid array of keyboard inputs and its element size.
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    sent as usize == inputs.len()
}

/// The virtual key of a hotkey's main key ("Ctrl+D" -> D), read by
/// global-hotkey's own parser, so every spelling it registers (`KeyD`,
/// `Digit1`, `Numpad1`, `Space`...) is waited on. `None` for a key with no
/// one virtual key here (a hotkey that doesn't parse, or Pause).
pub fn main_key_vk(hotkey: &str) -> Option<u16> {
    let key = hotkey.parse::<global_hotkey::hotkey::HotKey>().ok()?.key;
    code_vk(key)
}

/// A key's Windows virtual-key code, as global-hotkey (0.11) registers it.
fn code_vk(code: global_hotkey::hotkey::Code) -> Option<u16> {
    use global_hotkey::hotkey::Code;
    let letters = [
        Code::KeyA,
        Code::KeyB,
        Code::KeyC,
        Code::KeyD,
        Code::KeyE,
        Code::KeyF,
        Code::KeyG,
        Code::KeyH,
        Code::KeyI,
        Code::KeyJ,
        Code::KeyK,
        Code::KeyL,
        Code::KeyM,
        Code::KeyN,
        Code::KeyO,
        Code::KeyP,
        Code::KeyQ,
        Code::KeyR,
        Code::KeyS,
        Code::KeyT,
        Code::KeyU,
        Code::KeyV,
        Code::KeyW,
        Code::KeyX,
        Code::KeyY,
        Code::KeyZ,
    ];
    let digits = [
        Code::Digit0,
        Code::Digit1,
        Code::Digit2,
        Code::Digit3,
        Code::Digit4,
        Code::Digit5,
        Code::Digit6,
        Code::Digit7,
        Code::Digit8,
        Code::Digit9,
    ];
    let numpad = [
        Code::Numpad0,
        Code::Numpad1,
        Code::Numpad2,
        Code::Numpad3,
        Code::Numpad4,
        Code::Numpad5,
        Code::Numpad6,
        Code::Numpad7,
        Code::Numpad8,
        Code::Numpad9,
    ];
    let f_keys = [
        Code::F1,
        Code::F2,
        Code::F3,
        Code::F4,
        Code::F5,
        Code::F6,
        Code::F7,
        Code::F8,
        Code::F9,
        Code::F10,
        Code::F11,
        Code::F12,
        Code::F13,
        Code::F14,
        Code::F15,
        Code::F16,
        Code::F17,
        Code::F18,
        Code::F19,
        Code::F20,
        Code::F21,
        Code::F22,
        Code::F23,
        Code::F24,
    ];
    // Runs of codes with consecutive virtual keys: A-Z, 0-9, numpad 0-9, F1-F24.
    for (run, first) in [
        (&letters[..], 0x41),
        (&digits[..], 0x30),
        (&numpad[..], 0x60),
        (&f_keys[..], 0x70),
    ] {
        if let Some(i) = run.iter().position(|c| *c == code) {
            return Some(first + i as u16);
        }
    }
    Some(match code {
        Code::Equal => 0xBB,
        Code::Comma => 0xBC,
        Code::Minus => 0xBD,
        Code::Period => 0xBE,
        Code::Semicolon => 0xBA,
        Code::Slash => 0xBF,
        Code::Backquote => 0xC0,
        Code::BracketLeft => 0xDB,
        Code::Backslash | Code::IntlYen => 0xDC,
        Code::BracketRight => 0xDD,
        Code::Quote => 0xDE,
        Code::IntlBackslash | Code::IntlRo => 0xE2,
        Code::Backspace => 0x08,
        Code::Tab => 0x09,
        Code::Space => 0x20,
        Code::Enter | Code::NumpadEnter => 0x0D,
        Code::CapsLock => 0x14,
        Code::Escape => 0x1B,
        Code::PageUp => 0x21,
        Code::PageDown => 0x22,
        Code::End => 0x23,
        Code::Home => 0x24,
        Code::ArrowLeft => 0x25,
        Code::ArrowUp => 0x26,
        Code::ArrowRight => 0x27,
        Code::ArrowDown => 0x28,
        Code::PrintScreen => 0x2C,
        Code::Insert => 0x2D,
        Code::Delete => 0x2E,
        Code::NumpadMultiply => 0x6A,
        Code::NumpadAdd => 0x6B,
        Code::NumpadComma => 0x6C,
        Code::NumpadSubtract => 0x6D,
        Code::NumpadDecimal => 0x6E,
        Code::NumpadDivide => 0x6F,
        Code::NumLock => 0x90,
        Code::ScrollLock => 0x91,
        _ => return None,
    })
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
        let both = |ctrl, alt| {
            let keys = copy_keys(ctrl, alt);
            (names(keys.press), names(keys.release))
        };
        // The releases are sent apart from the presses, after a pause: sent
        // together, the game dropped Alt's release and pinned the tooltip.
        assert_eq!(
            both(false, false),
            (
                vec!["ctrlv".to_owned(), "altv".into(), "cv".into(), "c^".into()],
                vec!["alt^".to_owned(), "ctrl^".into()]
            )
        );
        // Ctrl still held from Ctrl+D: the game sees it held throughout.
        assert_eq!(
            both(true, false),
            (
                vec!["altv".to_owned(), "cv".into(), "c^".into()],
                vec!["alt^".to_owned()]
            )
        );
        assert_eq!(
            both(true, true),
            (vec!["cv".to_owned(), "c^".into()], vec![])
        );
    }

    /// Every spelling global-hotkey reads gives its main key, so the capture
    /// waits for that key to be let go. Sixth audit, finding 3.
    #[test]
    fn the_main_key_is_found_in_every_spelling_global_hotkey_reads() {
        for (hotkey, vk) in [
            ("Ctrl+D", 0x44),
            ("ctrl + d", 0x44),
            ("Ctrl+KeyD", 0x44),
            ("Ctrl+1", 0x31),
            ("Ctrl+Digit1", 0x31),
            ("Ctrl+Numpad1", 0x61),
            ("Ctrl+Num1", 0x61),
            ("Ctrl+Space", 0x20),
            ("Alt+F5", 0x74),
            ("Shift+F24", 0x87),
            ("Ctrl+Shift+Backquote", 0xC0),
            ("Ctrl+Enter", 0x0D),
        ] {
            assert_eq!(main_key_vk(hotkey), Some(vk), "{hotkey}");
        }
        assert_eq!(main_key_vk("Ctrl+NoSuchKey"), None);
        assert_eq!(main_key_vk(""), None);
    }
}
