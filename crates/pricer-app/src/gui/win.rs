//! The few Windows calls the overlay needs: the foreground window and the
//! cursor, the monitor's work area, and the panel's styles and placement.
//! Coordinates are physical pixels throughout.

use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GWL_EXSTYLE, GetClientRect, GetCursorPos, GetForegroundWindow, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, HWND_TOPMOST,
    ICON_BIG, ICON_SMALL, IMAGE_ICON, IsIconic, IsZoomed, LR_DEFAULTCOLOR, LR_SHARED, LoadImageW,
    MONITORINFOF_PRIMARY, SM_CXICON, SM_CXSMICON, SM_CXVIRTUALSCREEN, SM_CYICON, SM_CYSMICON,
    SM_CYVIRTUALSCREEN, SM_SWAPBUTTON, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, WM_SETICON, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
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

/// The exe's icon (resource 1) at `w` x `h`, shared: Windows keeps one
/// copy per size and hands it back each time, so asking again (each time
/// the Market opens) holds no more handles. Not one to destroy.
fn exe_icon(w: i32, h: i32) -> Option<HANDLE> {
    // SAFETY: the module of this process.
    let module = unsafe { GetModuleHandleW(None) }.ok()?;
    // SAFETY: resource 1 is build.rs's icon (MAKEINTRESOURCE), at a size
    // Windows draws icons at (LR_SHARED is for those).
    unsafe {
        LoadImageW(
            Some(HINSTANCE(module.0)),
            windows::core::PCWSTR(std::ptr::without_provenance(1)),
            IMAGE_ICON,
            w,
            h,
            LR_DEFAULTCOLOR | LR_SHARED,
        )
    }
    .ok()
}

/// Gives `window` the exe's own icon (resource 1, drawn at every size) at
/// the sizes Windows draws window icons at on this screen, instead of the
/// one 32 px picture eframe gives every window, which Windows stretches.
/// Gives whether it was set.
pub fn use_exe_icon(window: Window) -> bool {
    let mut set = false;
    for (which, cx, cy) in [
        (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
        (ICON_BIG, SM_CXICON, SM_CYICON),
    ] {
        // SAFETY: plain calls; resource 1 is build.rs's icon (MAKEINTRESOURCE).
        let (w, h) = unsafe { (GetSystemMetrics(cx), GetSystemMetrics(cy)) };
        if let Some(icon) = exe_icon(w, h) {
            tracing::debug!(?which, w, h, "the exe's icon set");
            // SAFETY: a window of ours and an icon handle that stays loaded.
            unsafe {
                SendMessageW(
                    window.hwnd(),
                    WM_SETICON,
                    Some(WPARAM(which as usize)),
                    Some(LPARAM(icon.0 as isize)),
                )
            };
            set = true;
        } else {
            tracing::warn!(
                ?which,
                "the exe's icon wasn't found; the window keeps its own"
            );
        }
    }
    set
}

/// This program's own top-level window with this exact title. Only its
/// own: another copy of the app running beside it (a test build beside the
/// user's overlay, 2026-12-23) has windows titled the same, and would have
/// them moved, sized and folded by this one.
pub fn find(title: &str) -> Option<Window> {
    let wide: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let mut last = None;
    loop {
        // SAFETY: a valid, nul-terminated title; `last` is a window this
        // very loop found (gone meanwhile, the call fails and the loop ends).
        let hwnd = unsafe { FindWindowExW(None, last, None, windows::core::PCWSTR(wide.as_ptr())) }
            .ok()?;
        if hwnd.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        // SAFETY: a plain query with a valid out pointer.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == std::process::id() {
            return Some(Window(hwnd.0 as isize));
        }
        last = Some(hwnd);
    }
}

/// Whether any program has a top-level window with this exact title (the
/// game, behind other windows or not). [`find`] is for this program's own.
pub fn is_open(title: &str) -> bool {
    let wide: Vec<u16> = title.encode_utf16().chain([0]).collect();
    // SAFETY: `wide` ends in a NUL and outlives the call; a window is only
    // looked for, nothing is sent to it.
    unsafe { FindWindowExW(None, None, None, windows::core::PCWSTR(wide.as_ptr())) }
        .is_ok_and(|hwnd| !hwnd.is_invalid())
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

/// A window's own rectangle.
pub fn area_of(window: Window) -> Option<Area> {
    let mut r = RECT::default();
    // SAFETY: a valid out pointer.
    unsafe { GetWindowRect(window.hwnd(), &mut r) }.ok()?;
    Some(r.into())
}

/// The inside of a window, on the screen: what the game draws in. Not
/// [`area_of`]: in a window with a title bar, everything the game shows
/// would be looked for that much too high.
pub fn inside_of(window: Window) -> Option<Area> {
    let mut r = RECT::default();
    let mut corner = POINT::default();
    // SAFETY: valid out pointers.
    unsafe {
        GetClientRect(window.hwnd(), &mut r).ok()?;
        ClientToScreen(window.hwnd(), &mut corner).ok().ok()?;
    }
    // Minimized, it has none.
    (r.right > 0 && r.bottom > 0).then_some(Area {
        left: corner.x,
        top: corner.y,
        right: corner.x + r.right,
        bottom: corner.y + r.bottom,
    })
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

/// How far a scripted run moves the panel's window from the main monitor
/// to land on `screen` (see `crate::screen`).
pub fn stage_offset(screen: crate::screen::Screen) -> (i32, i32) {
    use crate::screen::Rect;
    let rect = |a: Area| Rect {
        left: a.left,
        top: a.top,
        right: a.right,
        bottom: a.bottom,
    };
    let mut monitors: Vec<(Area, bool)> = Vec::new();
    unsafe extern "system" fn each(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> windows::core::BOOL {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `data` is the `monitors` vector below, alive for the call;
        // `info` is a valid MONITORINFO with its size set.
        unsafe {
            let monitors = &mut *(data.0 as *mut Vec<(Area, bool)>);
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                monitors.push((info.rcWork.into(), info.dwFlags & MONITORINFOF_PRIMARY != 0));
            }
        }
        true.into()
    }
    // SAFETY: the callback only runs during this call, while `monitors` lives.
    let _ =
        unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut monitors as isize)) };
    let main = monitors
        .iter()
        .find(|(_, primary)| *primary)
        .map(|(a, _)| *a)
        .or_else(|| work_area_at(0, 0))
        .unwrap_or(Area {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        });
    let others: Vec<Rect> = monitors
        .iter()
        .filter(|(_, primary)| !primary)
        .map(|(a, _)| rect(*a))
        .collect();
    // SAFETY: plain metric queries.
    let desktop = unsafe {
        let (x, y) = (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
        );
        Rect {
            left: x,
            top: y,
            right: x + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: y + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    };
    crate::screen::offset(screen, rect(main), &others, desktop)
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

/// A window's top left corner.
pub fn window_at(window: Window) -> Option<(i32, i32)> {
    let mut r = RECT::default();
    // SAFETY: a valid out-pointer.
    unsafe { GetWindowRect(window.hwnd(), &mut r) }.ok()?;
    Some((r.left, r.top))
}

/// Whether a window is neither minimized nor maximized (where it is then
/// is where it is left).
pub fn is_restored(window: Window) -> bool {
    // SAFETY: plain Win32 queries on a window handle.
    unsafe { !IsIconic(window.hwnd()).as_bool() && !IsZoomed(window.hwnd()).as_bool() }
}

/// A window's width and height.
pub fn window_size(window: Window) -> Option<(i32, i32)> {
    let mut r = RECT::default();
    // SAFETY: a valid out-pointer.
    unsafe { GetWindowRect(window.hwnd(), &mut r) }.ok()?;
    Some((r.right - r.left, r.bottom - r.top))
}

/// Moves a window, keeping its size and place in the z-order.
pub fn move_to(window: Window, (x, y): (i32, i32)) {
    // SAFETY: a window this process owns.
    let _ = unsafe {
        SetWindowPos(
            window.hwnd(),
            None,
            x,
            y,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
        )
    };
}

/// Whether the primary mouse button (the left, unless swapped) is down.
pub fn primary_button_down() -> bool {
    // SAFETY: plain Win32 queries.
    unsafe {
        let vk = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        GetAsyncKeyState(i32::from(vk.0)) < 0
    }
}

/// A window moved by hand: it follows the cursor while the primary button
/// is held. The app moves it itself rather than asking Windows to
/// (egui's `StartDrag`): for these windows, which never take the keyboard,
/// Windows' move never began, and winit then ignored every later drag.
pub struct Grab {
    window: Window,
    /// The cursor and the window's corner when the drag began.
    cursor: (i32, i32),
    origin: (i32, i32),
    /// Resizing by these edges (with the size it began at and the least
    /// it may be), rather than moving.
    resize: Option<Resize>,
}

/// A resize under way: the edges dragged, the size it began at, and the
/// least it may be.
struct Resize {
    edges: crate::screen::Edges,
    size: (i32, i32),
    min: (i32, i32),
}

/// Where a grabbed window is after a [`Grab::follow`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grabbed {
    /// Still held: here for now.
    Moving((i32, i32)),
    /// Let go here.
    Dropped((i32, i32)),
}

impl Grab {
    /// Starts moving `window` with the cursor (None if it can't be read).
    /// `what` names it in the log.
    pub fn start(window: Window, what: &str) -> Option<Self> {
        let grab = Self {
            window,
            cursor: cursor(),
            origin: window_at(window)?,
            resize: None,
        };
        tracing::info!(what, at = ?grab.origin, "dragging");
        Some(grab)
    }

    /// Starts resizing `window` by `edges` with the cursor, never under
    /// `min` (pixels).
    pub fn start_resize(
        window: Window,
        edges: crate::screen::Edges,
        min: (i32, i32),
        what: &str,
    ) -> Option<Self> {
        let grab = Self {
            window,
            cursor: cursor(),
            origin: window_at(window)?,
            resize: Some(Resize {
                edges,
                size: window_size(window)?,
                min,
            }),
        };
        tracing::info!(what, ?edges, "resizing");
        Some(grab)
    }

    /// Moves the window by as much as the cursor has moved since the start,
    /// and says whether the button is still held.
    pub fn follow(&self) -> Grabbed {
        let now = cursor();
        let at = match &self.resize {
            None => {
                let at = dragged_to(self.origin, self.cursor, now);
                move_to(self.window, at);
                at
            }
            Some(r) => {
                let delta = (now.0 - self.cursor.0, now.1 - self.cursor.1);
                let (at, (w, h)) =
                    crate::screen::resized(self.origin, r.size, r.edges, delta, r.min);
                place(self.window, at.0, at.1, w, h);
                at
            }
        };
        if primary_button_down() {
            Grabbed::Moving(at)
        } else {
            tracing::info!(?at, "dropped");
            Grabbed::Dropped(at)
        }
    }
}

/// Where a window that was at `origin` goes when the cursor moves from
/// `from` to `to`.
fn dragged_to(origin: (i32, i32), from: (i32, i32), to: (i32, i32)) -> (i32, i32) {
    (origin.0 + to.0 - from.0, origin.1 + to.1 - from.1)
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

/// Waits up to `limit` for process `pid` to end (at once if it already
/// has, or can't be looked at).
pub fn wait_for_exit(pid: u32, limit: std::time::Duration) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    let Ok(process) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
        return;
    };
    let ms = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
    unsafe {
        WaitForSingleObject(process, ms);
        let _ = CloseHandle(process);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// USER handles this process holds now.
    fn user_handles() -> u32 {
        use windows::Win32::System::Threading::{
            GR_USEROBJECTS, GetCurrentProcess, GetGuiResources,
        };
        // SAFETY: plain queries of this process.
        unsafe { GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS) }
    }

    #[test]
    fn the_exe_icon_is_loaded_once_however_often_it_is_asked_for() {
        let before = user_handles();
        let first = exe_icon(32, 32);
        assert!(first.is_some(), "the test exe has the icon too");
        for _ in 0..50 {
            assert_eq!(exe_icon(32, 32), first, "the same shared icon");
        }
        assert!(
            user_handles() <= before + 1,
            "{before} -> {} USER handles",
            user_handles()
        );
    }

    #[test]
    fn a_grabbed_window_moves_as_far_as_the_cursor() {
        assert_eq!(dragged_to((16, 240), (40, 250), (340, 650)), (316, 640));
        assert_eq!(dragged_to((16, 240), (40, 250), (40, 250)), (16, 240));
        // Onto a screen left of the main one.
        assert_eq!(dragged_to((16, 240), (40, 250), (-1500, 100)), (-1524, 90));
    }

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
