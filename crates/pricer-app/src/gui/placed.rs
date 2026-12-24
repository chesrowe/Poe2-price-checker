//! Where a window of the app's own is: its place and size kept between
//! openings, its folding to a title bar, and its drags.

use super::*;

/// Points (`[w, h]`) as whole pixels at the UI's scale.
pub(super) fn points_to_pixels(ctx: &egui::Context, size: [f32; 2]) -> (i32, i32) {
    in_pixels(size, ctx.pixels_per_point())
}

/// `size` points in pixels, at `ppp` pixels a point.
pub(super) fn in_pixels([w, h]: [f32; 2], ppp: f32) -> (i32, i32) {
    ((w * ppp).round() as i32, (h * ppp).round() as i32)
}

/// A size in pixels on a monitor of `was` pixels a point, on one of `now`:
/// as many points (as Windows does for a window dragged between them).
pub(super) fn rescaled((w, h): (i32, i32), was: f32, now: f32) -> (i32, i32) {
    if was <= 0.0 || now <= 0.0 {
        return (w, h);
    }
    in_pixels([w as f32 / was, h as f32 / was], now)
}

/// A window of its own that opens where it was last left, at the size it
/// was last given, and (for one the app moves itself, which never takes
/// the keyboard) follows a drag on its bar or edges.
#[derive(Default)]
pub(super) struct Placed {
    pub(super) window: Option<Window>,
    pub(super) grab: Option<win::Grab>,
    /// Folded up to its title bar: its size whole, to open out to, and
    /// the pixels a point it had then.
    pub(super) whole: Option<((i32, i32), f32)>,
    /// Whether it is folded, as its title bar has it.
    pub(super) fold: title_bar::Fold,
    /// Just put at its saved place: that place and size, held until then.
    pub(super) settling: Option<([i32; 4], Instant)>,
}

/// How long a window just opened is held to its saved size. Opened on a
/// monitor of another scale than the main one, it is resized a moment
/// later, by winit, to as many points as it had where it was made: on
/// Ches's PC (150% and 125%) one saved at 1000x900 on the side monitor
/// came up at 833x750, which was then saved, so that it shrank at each
/// opening.
const SETTLE: Duration = Duration::from_millis(500);

impl Placed {
    /// Folds the window (titled `title`) to its bar, or opens it out to
    /// what it was, where its bar's arrow changed that. Called each frame
    /// after the window is drawn, and before [`Placed::keep`], which goes
    /// on saving the size it has whole. (A window whose place isn't kept
    /// calls this alone, so it is found by its title here too.)
    pub(super) fn follow_fold(&mut self, title: &str) {
        let (size, ppp) = (self.fold.size(), self.fold.ppp());
        if size.is_some() == self.whole.is_some() {
            return;
        }
        let Some(window) = self.window.or_else(|| win::find(title)) else {
            return;
        };
        let (Some(at), Some(now)) = (win::window_at(window), win::window_size(window)) else {
            return;
        };
        let to = match (size, self.whole) {
            (Some(bar), None) => {
                self.whole = Some((now, ppp));
                in_pixels(bar, ppp)
            }
            (None, Some((whole, was))) => {
                self.whole = None;
                rescaled(whole, was, ppp)
            }
            _ => return,
        };
        self.settling = None;
        // A bar left at the screen's bottom opens out up the screen, and
        // one taken to a smaller monitor no bigger than that: it would
        // spill onto the next one, the game's perhaps.
        let (to, (x, y)) = match win::work_area_of(window) {
            Some(area) => {
                let to = (
                    to.0.min(area.right - area.left),
                    to.1.min(area.bottom - area.top),
                );
                (to, win::keep_inside(at, to, area))
            }
            None => (to, at),
        };
        win::place(window, x, y, to.0, to.1);
    }

    /// Each frame, after the window is drawn: placed where it was left
    /// (kept on the screen nearest it) when it is first found, a drag the
    /// bar or an edge began (`hold`) followed, and where it is and how big,
    /// to save, once the mouse button is let go (so a drag is saved once,
    /// and not while it is minimized or maximized). `saved` is x, y,
    /// width, height in pixels; a width or height of 0 keeps the window's
    /// own size. `min` is the least size a resize leaves, in pixels.
    pub(super) fn keep(
        &mut self,
        open: bool,
        title: &str,
        saved: [i32; 4],
        hold: Option<title_bar::Hold>,
        min: (i32, i32),
    ) -> Option<[i32; 4]> {
        if !open {
            *self = Self::default();
            return None;
        }
        let Some(window) = self.window else {
            let window = win::find(title)?;
            self.window = Some(window);
            let [x, y, w, h] = saved;
            let mut size = if w > 0 && h > 0 {
                (w, h)
            } else {
                win::window_size(window).unwrap_or((540, 620))
            };
            // A size saved before the window's least size grew.
            size = (size.0.max(min.0), size.1.max(min.1));
            let area = win::work_area_at(x, y).or_else(|| win::work_area_of(window));
            let at = match area {
                Some(area) => {
                    size.0 = size.0.min(area.right - area.left);
                    size.1 = size.1.min(area.bottom - area.top);
                    win::keep_inside((x, y), size, area)
                }
                None => (x, y),
            };
            win::place(window, at.0, at.1, size.0, size.1);
            self.settling = Some(([at.0, at.1, size.0, size.1], Instant::now() + SETTLE));
            return None;
        };
        if let Some(([x, y, w, h], until)) = self.settling {
            // A drag begun ends it: the window is the user's to size.
            if hold.is_none() && Instant::now() < until && win::is_restored(window) {
                if win::window_size(window) != Some((w, h)) {
                    win::place(window, x, y, w, h);
                }
                return None;
            }
            self.settling = None;
        }
        match hold {
            Some(title_bar::Hold::Move) => self.grab = win::Grab::start(window, title),
            Some(title_bar::Hold::Resize(edges)) => {
                self.grab = win::Grab::start_resize(window, edges, min, title);
            }
            None => {}
        }
        if let Some(grab) = &self.grab
            && let win::Grabbed::Dropped(_) = grab.follow()
        {
            self.grab = None;
        }
        let size = match self.whole {
            Some((whole, _)) => Some(whole),
            None => win::window_size(window),
        };
        if let (Some((x, y)), Some((w, h))) = (win::window_at(window), size)
            && [x, y, w, h] != saved
            && win::is_restored(window)
            && !win::primary_button_down()
        {
            return Some([x, y, w, h]);
        }
        None
    }

    /// A drag is being followed, or the window just opened settles: the
    /// app should draw again soon.
    pub(super) fn busy(&self) -> bool {
        self.grab.is_some() || self.settling.is_some()
    }
}
