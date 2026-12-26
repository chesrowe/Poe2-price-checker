//! Which of a window's tabs are on screen: the state behind the windows
//! that hold several of the app's screens (`gui/shell.rs` draws them).
//!
//! The app grew to seventeen windows, one per feature. Ches (2026-12-26)
//! asked for as few as possible, with nothing lost, so related ones are
//! tabs of one window now. Two things would have been lost by plain tabs,
//! and both are kept here:
//!
//! - **Two at once.** Any tab can be lifted out into a window of its own
//!   (the passive tree beside the items), and goes back when that window
//!   is closed.
//! - **Each window's own hotkey.** A key goes to its tab, opening the
//!   window if needed, and closes the window when that tab is the one
//!   showing, as it did when it was a window.
//!
//! It holds no egui and no Windows calls, so its rules are tested on any
//! system. `E` names a tab: the menu's `Entry`.

/// One window's tabs. There is always at least one.
#[derive(Debug, Clone)]
pub struct Tabs<E> {
    all: Vec<E>,
    /// The tab in the window, while it is open. Never one that is `out`.
    shown: Option<E>,
    /// The tab it had last: what the menu's row opens it on.
    last: E,
    /// Lifted out, each in a window of its own.
    out: Vec<E>,
}

impl<E: Copy + PartialEq> Tabs<E> {
    /// A window with `all` tabs, closed; it first opens on the first.
    pub fn new(all: &[E]) -> Self {
        Self {
            all: all.to_vec(),
            shown: None,
            last: all[0],
            out: Vec::new(),
        }
    }

    pub fn has(&self, tab: E) -> bool {
        self.all.contains(&tab)
    }

    /// `tab` is drawn somewhere: in the window, or in one of its own.
    pub fn on_screen(&self, tab: E) -> bool {
        self.shown == Some(tab) || self.is_out(tab)
    }

    /// `tab` has a window of its own.
    pub fn is_out(&self, tab: E) -> bool {
        self.out.contains(&tab)
    }

    /// The tab in the window, while it is open.
    pub fn shown(&self) -> Option<E> {
        self.shown
    }

    /// The tab the window has, or had when it was last open.
    pub fn last(&self) -> E {
        self.last
    }

    /// Shows `tab`: in the window, or where it already is if lifted out.
    pub fn show(&mut self, tab: E) {
        if self.has(tab) && !self.is_out(tab) {
            self.shown = Some(tab);
            self.last = tab;
        }
    }

    /// `tab`'s hotkey: shows it, or puts it away when it is on screen.
    pub fn press(&mut self, tab: E) {
        if self.on_screen(tab) {
            self.close(tab);
        } else {
            self.show(tab);
        }
    }

    /// The window's own row in the menu: opens it as it was left, or
    /// closes it (what is lifted out of it stays).
    pub fn press_window(&mut self) {
        if self.shown.take().is_none() {
            if self.is_out(self.last) {
                match self.first_in() {
                    Some(tab) => self.last = tab,
                    // All of them are out: the window opens with the last
                    // one back in it, or its row would do nothing.
                    None => self.put_back(self.last),
                }
            }
            self.shown = Some(self.last);
        }
    }

    /// The close button of the window `tab` is drawn in. One of its own:
    /// the tab goes back in the window's row of tabs, not shown.
    pub fn close(&mut self, tab: E) {
        if self.is_out(tab) {
            self.out.retain(|t| *t != tab);
        } else if self.shown == Some(tab) {
            self.shown = None;
        }
    }

    /// Lifts `tab` out into a window of its own. The window goes on with
    /// its first tab still in it, or closes when none is left.
    pub fn lift(&mut self, tab: E) {
        if !self.has(tab) || self.is_out(tab) {
            return;
        }
        self.out.push(tab);
        if self.shown == Some(tab) {
            self.shown = self.first_in();
        }
        if let Some(next) = self.first_in().filter(|_| self.last == tab) {
            self.last = next;
        }
    }

    /// Puts a lifted `tab` back in the window, showing it.
    pub fn put_back(&mut self, tab: E) {
        self.out.retain(|t| *t != tab);
        self.show(tab);
    }

    /// The first tab that isn't lifted out.
    fn first_in(&self) -> Option<E> {
        self.all.iter().copied().find(|t| !self.is_out(*t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabs() -> Tabs<char> {
        Tabs::new(&['a', 'b', 'c'])
    }

    #[test]
    fn a_tabs_hotkey_opens_moves_and_closes_the_window() {
        let mut t = tabs();
        t.press('b');
        assert!(t.on_screen('b') && !t.on_screen('a'));
        // Another tab's key moves the open window to it.
        t.press('c');
        assert!(t.on_screen('c') && !t.on_screen('b'));
        t.press('c');
        assert!(!t.on_screen('c'));
        // The menu's row opens it as it was left.
        t.press_window();
        assert!(t.on_screen('c'));
        t.press_window();
        assert!(!t.on_screen('c'));
    }

    #[test]
    fn a_lifted_tab_shows_beside_the_window() {
        let mut t = tabs();
        t.show('b');
        t.lift('b');
        assert!(t.is_out('b') && t.on_screen('b'));
        assert!(t.on_screen('a'), "the window goes on with another tab");
        // Showing it leaves it where it is, and the window as it is.
        t.show('b');
        assert!(t.is_out('b') && t.on_screen('a'));
        // Closing the window leaves it; closing its own puts it back.
        t.press_window();
        assert!(t.on_screen('b') && !t.on_screen('a'));
        t.close('b');
        assert!(!t.is_out('b') && !t.on_screen('b'));
        t.press('b');
        assert!(t.on_screen('b') && !t.is_out('b'));
    }

    #[test]
    fn put_back_shows_it_in_the_window() {
        let mut t = tabs();
        t.show('a');
        t.lift('c');
        t.put_back('c');
        assert!(!t.is_out('c') && t.on_screen('c') && !t.on_screen('a'));
    }

    #[test]
    fn with_every_tab_out_the_window_closes_and_can_open_again() {
        let mut t = tabs();
        t.show('a');
        for tab in ['a', 'b', 'c'] {
            t.lift(tab);
        }
        assert!(['a', 'b', 'c'].iter().all(|c| t.is_out(*c)));
        assert_eq!(t.shown, None);
        t.press_window();
        assert_eq!(t.out.len(), 2, "the last one came back");
        assert!(t.shown.is_some_and(|s| !t.is_out(s)));
    }

    #[test]
    fn a_window_reopens_on_a_tab_still_in_it() {
        let mut t = tabs();
        t.show('b');
        t.press_window();
        t.lift('b');
        t.press_window();
        assert!(t.shown.is_some_and(|s| s != 'b'));
        assert!(t.on_screen('b'));
    }

    #[test]
    fn another_windows_tab_is_ignored() {
        let mut t = tabs();
        t.press('z');
        t.lift('z');
        assert!(!t.on_screen('z') && t.shown.is_none());
    }
}
