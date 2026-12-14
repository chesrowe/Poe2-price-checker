//! The few Windows calls the overlay needs: the foreground window and the
//! cursor, the monitor's work area, and the panel's styles and placement.
//! Coordinates are physical pixels throughout.

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowTextW,
    GetWindowThreadProcessId, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

/// A rectangle on the screen, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl From<RECT> for Area {
    fn from(r: RECT) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

/// A window, kept as a number so it can cross threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window(pub isize);

impl Window {
    fn hwnd(self) -> HWND {
        HWND(self.0 as *mut _)
    }
}

/// The top-level window with this exact title (one of ours: the Market button).
pub fn find(title: &str) -> Option<Window> {
    let wide: Vec<u16> = title.encode_utf16().chain([0]).collect();
    // SAFETY: a valid, nul-terminated title.
    let hwnd = unsafe { FindWindowW(None, windows::core::PCWSTR(wide.as_ptr())) }.ok()?;
    (!hwnd.is_invalid()).then_some(Window(hwnd.0 as isize))
}

/// The foreground window and its title.
pub fn foreground() -> Option<(Window, String)> {
    // SAFETY: plain Win32 queries with valid buffers.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() {
            return None;
        }
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(hwnd, &mut buf);
        let title = String::from_utf16_lossy(&buf[..usize::try_from(n).unwrap_or(0)]);
        Some((Window(hwnd.0 as isize), title))
    }
}

/// Whether the foreground window is the game (titled exactly `game_title`)
/// or one of this program's own (the panel, the market window, Settings).
pub fn game_or_ours_in_front(game_title: &str) -> bool {
    // SAFETY: plain Win32 queries with a valid out pointer.
    let ours = unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid == std::process::id()
    };
    ours || foreground().is_some_and(|(_, title)| title == game_title)
}

pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: a valid out pointer.
    if unsafe { GetCursorPos(&mut p) }.is_err() {
        return (0, 0);
    }
    (p.x, p.y)
}

/// The work area (the screen less the taskbar) of the monitor showing `window`.
pub fn work_area_of(window: Window) -> Option<Area> {
    // SAFETY: plain Win32 queries with a valid out struct.
    unsafe { monitor_area(MonitorFromWindow(window.hwnd(), MONITOR_DEFAULTTONEAREST)) }
}

/// The work area of the monitor under a point.
pub fn work_area_at(x: i32, y: i32) -> Option<Area> {
    // SAFETY: as above.
    unsafe { monitor_area(MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST)) }
}

unsafe fn monitor_area(monitor: windows::Win32::Graphics::Gdi::HMONITOR) -> Option<Area> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a valid MONITORINFO with its size set.
    unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then(|| info.rcWork.into())
}

/// Keeps the panel out of the taskbar and Alt+Tab, on top, and (while
/// `no_activate`) from taking the keyboard when it appears or is clicked.
/// Applied every frame: the window library may rewrite the styles.
pub fn set_styles(window: Window, no_activate: bool) {
    let hwnd = window.hwnd();
    // SAFETY: reading and writing a window's extended style.
    unsafe {
        let old = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let mut new = old | (WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0) as isize;
        if no_activate {
            new |= WS_EX_NOACTIVATE.0 as isize;
        } else {
            new &= !(WS_EX_NOACTIVATE.0 as isize);
        }
        if new != old {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new);
        }
    }
}

/// Moves and sizes the panel without activating it.
pub fn place(window: Window, x: i32, y: i32, width: i32, height: i32) {
    // SAFETY: a window this process owns.
    let placed = unsafe {
        SetWindowPos(
            window.hwnd(),
            Some(HWND_TOPMOST),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    };
    if let Err(e) = placed {
        tracing::warn!(error = %e, "could not place the panel");
    }
}

/// Gives a window the keyboard (the panel once clicked, the game after).
pub fn activate(window: Window) {
    // SAFETY: plain Win32 call; failure only means the focus stays.
    let _ = unsafe { SetForegroundWindow(window.hwnd()) };
}

/// `at` moved as little as it takes for a `size` window to fit in `area`.
pub fn keep_inside(at: (i32, i32), size: (i32, i32), area: Area) -> (i32, i32) {
    let (w, h) = size;
    let x = at.0.clamp(area.left, (area.right - w).max(area.left));
    let y = at.1.clamp(area.top, (area.bottom - h).max(area.top));
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_place_is_kept_on_the_screen() {
        let area = Area {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        assert_eq!(keep_inside((1300, 120), (480, 600), area), (1300, 120));
        assert_eq!(keep_inside((1700, 900), (480, 600), area), (1440, 440));
        assert_eq!(keep_inside((-50, -20), (480, 600), area), (0, 0));
        // Bigger than the screen: its top left stays on it.
        assert_eq!(keep_inside((300, 300), (2000, 1200), area), (0, 0));
    }
}
