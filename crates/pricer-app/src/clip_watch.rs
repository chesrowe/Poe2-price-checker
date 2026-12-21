//! Which clipboard changes are the app's own.
//!
//! The overlay prices an item the game puts on the clipboard by itself. It
//! notices one by the clipboard's sequence number, which moves on *every*
//! write, whoever made it. The app writes the clipboard too: a hotkey copy
//! puts back what was there before, and the loot filter's reload pastes a
//! chat line and then puts back what was there. An item put back is not a
//! new copy. Priced as one, the price window opened again by itself.
//!
//! That is what happened after loading screens (Ches, 2026-12-21): only the
//! hotkey told the watcher about its writes, the reload didn't. So the rule
//! lives here, in one place, and everything that writes the clipboard while
//! the game may be in front holds an [`OwnWrites`] while it does.
//!
//! Comparing the text with the last item priced was the other way to do it,
//! but copying the same item twice is a fair way to ask for its price again.
//!
//! No Windows calls: the sequence number is handed in, so this is tested on
//! any system.
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::Mutex;

/// The clipboard's changes, less the app's own.
pub struct ClipWatch {
    /// Reads the clipboard's sequence number now.
    sequence: Box<dyn Fn() -> u32 + Send + Sync>,
    state: Mutex<State>,
}

struct State {
    /// How many of the app's own writes are under way. A count, not a flag:
    /// a hotkey copy and a filter reload are on threads of their own, and
    /// the first to finish mustn't uncover the other's writes.
    writing: u32,
    /// The sequence number last looked at, or left by the app's own writes.
    seen: u32,
}

impl ClipWatch {
    /// What is on the clipboard already counts as seen.
    pub fn new(sequence: impl Fn() -> u32 + Send + Sync + 'static) -> Self {
        let seen = sequence();
        Self {
            sequence: Box::new(sequence),
            state: Mutex::new(State { writing: 0, seen }),
        }
    }

    /// Whether something other than the app wrote the clipboard since the
    /// last look. Never while the app's own writes are under way.
    pub fn changed(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.writing > 0 {
            return false;
        }
        // Read under the lock: read before it, an own write could start and
        // finish in between, and the old number would count as a change now
        // and the new one as another at the next look.
        let now = (self.sequence)();
        std::mem::replace(&mut state.seen, now) != now
    }

    /// Hold this while the app writes the clipboard and puts it back: every
    /// change until it is dropped is the app's own.
    ///
    /// Something the player copies in that moment isn't priced either (the
    /// sequence number doesn't say whose a change was). It is held under a
    /// second, so that is better than a window opening unasked.
    #[must_use = "the writes count as the app's own only while this is held"]
    pub fn own_writes(&self) -> OwnWrites<'_> {
        self.state.lock().unwrap().writing += 1;
        OwnWrites(self)
    }
}

/// The app is writing the clipboard (see [`ClipWatch::own_writes`]). A guard,
/// so an early return on an error can't leave the watcher off for good.
pub struct OwnWrites<'a>(&'a ClipWatch);

impl Drop for OwnWrites<'_> {
    fn drop(&mut self) {
        // Not `unwrap`: a panic while dropping would end the program.
        let Ok(mut state) = self.0.state.lock() else {
            return;
        };
        state.seen = (self.0.sequence)();
        state.writing -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A watcher on a stand-in clipboard, and how to write to it.
    fn watch() -> (ClipWatch, impl Fn()) {
        let sequence = Arc::new(AtomicU32::new(7));
        let read = Arc::clone(&sequence);
        (
            ClipWatch::new(move || read.load(Ordering::SeqCst)),
            move || {
                sequence.fetch_add(1, Ordering::SeqCst);
            },
        )
    }

    #[test]
    fn a_copy_is_noticed_once() {
        let (watch, write) = watch();
        assert!(!watch.changed(), "what was there at the start isn't new");
        write();
        assert!(watch.changed());
        assert!(!watch.changed());
    }

    #[test]
    fn what_the_app_writes_and_puts_back_is_not_a_copy() {
        let (watch, write) = watch();
        let own = watch.own_writes();
        write(); // the chat line
        assert!(!watch.changed(), "a look in the middle");
        write(); // the item put back
        drop(own);
        assert!(!watch.changed(), "the item put back isn't a new copy");
        write();
        assert!(watch.changed(), "a copy after it is");
    }

    #[test]
    fn the_first_of_two_writers_done_does_not_uncover_the_other() {
        let (watch, write) = watch();
        let (first, second) = (watch.own_writes(), watch.own_writes());
        write();
        drop(first);
        write();
        assert!(!watch.changed());
        drop(second);
        assert!(!watch.changed());
    }
}
