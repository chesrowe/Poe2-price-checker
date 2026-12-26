//! When a background watch's note over the game is up: what it has still to
//! tell, and how long it stays. The upgrade watch and the flip finder each
//! have one and draw their own words in it; these are the manners they
//! share.
//!
//! **It keeps out of the way.** News waits until the caller says the way is
//! `free` (a town or a hideout, and nothing else on screen), since buying
//! means travelling to the seller: in a map a note could only distract from
//! the fight. It goes by itself, is told once, and never too late. What it
//! told stays listed in the watch's own window, and counted on the menu.

use std::time::{Duration, Instant};

use eframe::egui::{self, Ui};

use super::win::Area;

/// How long a note stays when nobody points at it.
const NOTE_FOR: Duration = Duration::from_secs(45);
/// A find held back this long (seconds: a long map) isn't put on screen any
/// more, as it has likely sold.
pub const NOTE_WITHIN: u64 = 30 * 60;

/// The note on screen.
struct Up {
    /// The finds it tells of (listing ids), best first.
    ids: Vec<String>,
    until: Instant,
}

/// One watch's note; `P` is what its buttons ask for.
pub struct NewsNote<P> {
    /// Finds not told of on screen yet, best first.
    waiting: Vec<String>,
    up: Option<Up>,
    /// The screen the note is on (see `placed::top_note`).
    pub on: Option<Area>,
    press: Option<P>,
}

impl<P> Default for NewsNote<P> {
    fn default() -> Self {
        NewsNote {
            waiting: Vec::new(),
            up: None,
            on: None,
            press: None,
        }
    }
}

impl<P: Copy> NewsNote<P> {
    /// These are news, ahead of what waits already.
    pub fn tell(&mut self, ids: impl IntoIterator<Item = String>) {
        self.waiting.splice(0..0, ids);
    }

    /// Nothing waits any more: the player sees the finds listed.
    pub fn told(&mut self) {
        self.waiting.clear();
    }

    /// Nothing waits, and no note is up.
    pub fn clear(&mut self) {
        self.waiting.clear();
        self.close();
    }

    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Whether the note is on screen, bringing it up when there is news and
    /// the way is `free`. `fresh`: whether a find is still worth telling of;
    /// `listed`: whether it is still among the finds at all.
    pub fn noting(
        &mut self,
        free: bool,
        fresh: impl Fn(&str) -> bool,
        listed: impl Fn(&str) -> bool,
    ) -> bool {
        self.waiting.retain(|id| fresh(id));
        let gone = |up: &Up| up.until <= Instant::now() || !up.ids.iter().any(|id| listed(id));
        if self.up.as_ref().is_some_and(gone) {
            self.close();
        }
        // Once up it stays: walking out of town doesn't snatch it away.
        if self.up.is_none() && free && !self.waiting.is_empty() {
            self.up = Some(Up {
                ids: std::mem::take(&mut self.waiting),
                until: Instant::now() + NOTE_FOR,
            });
        }
        self.up.is_some()
    }

    pub fn is_up(&self) -> bool {
        self.up.is_some()
    }

    /// The finds the note tells of; none while it is down.
    pub fn ids(&self) -> &[String] {
        self.up.as_ref().map_or(&[], |up| &up.ids)
    }

    pub fn close(&mut self) {
        self.up = None;
        // The next note finds the game's screen anew.
        self.on = None;
    }

    pub fn pressed(&mut self, press: Option<P>) {
        self.press = press.or(self.press);
    }

    pub fn take_press(&mut self) -> Option<P> {
        self.press.take()
    }

    /// Called where the note is drawn: it doesn't go away under the pointer,
    /// and egui is woken when it is due to.
    pub fn stay(&mut self, ui: &Ui) {
        let ctx: &egui::Context = ui.ctx();
        let pointed = ctx.input(|i| i.pointer.has_pointer());
        if let Some(up) = &mut self.up {
            if pointed {
                up.until = up.until.max(Instant::now() + Duration::from_secs(5));
            }
            ctx.request_repaint_after(up.until.saturating_duration_since(Instant::now()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_waits_for_a_free_way_and_is_told_once() {
        let mut n: NewsNote<()> = NewsNote::default();
        let yes = |_: &str| true;
        n.tell(["a".to_owned()]);
        assert!(!n.noting(false, yes, yes));
        assert!(n.noting(true, yes, yes));
        assert!(n.noting(false, yes, yes), "up, it stays");
        assert_eq!(n.ids(), ["a"]);
        n.close();
        assert!(!n.noting(true, yes, yes), "told once");
        // Too old by the time the way is free.
        n.tell(["b".to_owned()]);
        assert!(!n.noting(true, |_| false, yes));
        assert_eq!(n.waiting(), 0);
        // Its find put away while it is up.
        n.tell(["c".to_owned()]);
        assert!(n.noting(true, yes, yes));
        assert!(!n.noting(true, yes, |_| false));
    }
}
