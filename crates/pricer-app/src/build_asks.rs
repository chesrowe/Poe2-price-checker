//! What a window about the build asks PoB, and which answers it takes.
//!
//! Every such window (Character, Calcs, Items, Skills, the passive tree...)
//! asks PoB in the background and shows the answer later. By then the build
//! may be another one: it was saved, planned on, or the player switched
//! characters. Each window used to keep track of that by hand, in the same
//! dozen lines copied from window to window, and the 2026-12-24 audit found
//! the copies that had missed a line: a passive's or an item's tooltip of
//! the build before was kept as the new build's. So the rule is here once:
//!
//! - [`Queue`]: what the window has to ask, each ask with its own number.
//! - [`About`]: the one thing the window is about (the slots, the groups,
//!   the sidebar). Asked once at a time; an answer from before a change is
//!   dropped and asked again, and the old one stays shown meanwhile.
//! - [`Hovers`]: what is asked as it's hovered (tooltips, breakdowns), one
//!   at a time. All of it, answers on their way too, goes with the build.
//! - [`Seen`]: which build the window last saw, so that a change is noticed.
//!
//! Outside `gui/` so that its tests run on every system.

use std::collections::HashMap;
use std::hash::Hash;
use std::path::{Path, PathBuf};

use crate::pob_calc::{TRADER, TraderAnswer, TraderAsk};

/// What PoB said to an ask.
pub type Reply = Result<TraderAnswer, String>;

/// The answer of the kind asked for, out of a [`Reply`]: PoB's own error,
/// or that it answered something else, in words if not.
macro_rules! answer_of {
    ($reply:expr, $kind:ident) => {
        match $reply {
            Ok($crate::pob_calc::TraderAnswer::$kind(answer)) => Ok(answer),
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        }
    };
}
pub(crate) use answer_of;

/// The asks a window has for PoB, until the app sends them.
pub struct Queue {
    /// The window's id bits, so that an answer finds its way back to it.
    window: u64,
    last: u64,
    waiting: Vec<(u64, TraderAsk)>,
}

impl Queue {
    pub fn new(window: u64) -> Queue {
        Queue {
            window,
            last: 0,
            waiting: Vec::new(),
        }
    }

    /// Adds an ask; its number, which the answer comes with.
    pub fn ask(&mut self, ask: TraderAsk) -> u64 {
        self.last += 1;
        let id = TRADER | self.window | self.last;
        self.waiting.push((id, ask));
        id
    }

    /// What there is to send.
    pub fn take(&mut self) -> Vec<(u64, TraderAsk)> {
        std::mem::take(&mut self.waiting)
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }
}

/// Whose answer came ([`About::came`]).
#[derive(Debug, PartialEq, Eq)]
pub enum Came {
    /// Not this ask's.
    Another,
    /// This one's, but of the build before a change: to be asked again,
    /// not shown.
    Old,
    /// This one's, of the build as it is.
    Now,
}

/// What a window is about: PoB's answer on the build in use.
pub struct About<T> {
    /// The last answer. The window may empty it to have it asked again
    /// ("Try again").
    pub info: Option<Result<T, String>>,
    asking: Option<u64>,
    /// The build changed since that ask was sent.
    stale: bool,
}

impl<T> About<T> {
    pub fn new() -> About<T> {
        About {
            info: None,
            asking: None,
            stale: false,
        }
    }

    /// Asked, unless it is being worked out already.
    pub fn ask(&mut self, queue: &mut Queue, ask: TraderAsk) {
        if self.asking.is_none() {
            self.asking = Some(queue.ask(ask));
        }
    }

    pub fn asking(&self) -> bool {
        self.asking.is_some()
    }

    /// Nothing to show, and nothing coming.
    pub fn missing(&self) -> bool {
        self.info.is_none() && self.asking.is_none()
    }

    /// The one being worked out is old already: asked again once it's here
    /// (PoB can't be told to stop).
    pub fn outdate(&mut self) {
        self.stale = self.asking.is_some();
    }

    /// The one being worked out is known to be old.
    pub fn outdated(&self) -> bool {
        self.stale
    }

    /// The build changed. Whether it's to be asked again now: `shown`, the
    /// old answer stays until the new one comes; not shown, it is forgotten
    /// and asked when the window next opens.
    pub fn build_changed(&mut self, shown: bool) -> bool {
        self.outdate();
        if !shown {
            self.info = None;
        }
        shown
    }

    /// An answer came, numbered `id`: whether it's to be shown.
    pub fn came(&mut self, id: u64) -> Came {
        if self.asking != Some(id) {
            return Came::Another;
        }
        self.asking = None;
        if std::mem::take(&mut self.stale) {
            Came::Old
        } else {
            Came::Now
        }
    }
}

/// What a window asks as it's hovered, by what was hovered (`K`).
pub struct Hovers<K, V> {
    known: HashMap<K, Result<V, String>>,
    asking: Option<(u64, K)>,
    /// The last one hovered and not known: asked next.
    wanted: Option<K>,
}

impl<K: Eq + Hash, V> Hovers<K, V> {
    pub fn new() -> Hovers<K, V> {
        Hovers {
            known: HashMap::new(),
            asking: None,
            wanted: None,
        }
    }

    pub fn get(&self, key: &K) -> Option<&Result<V, String>> {
        self.known.get(key)
    }

    pub fn known(&self) -> &HashMap<K, Result<V, String>> {
        &self.known
    }

    /// `key` is hovered: asked next, unless it's known. Only the last one
    /// hovered is kept: the pointer has left the others.
    pub fn hovered(&mut self, key: K) {
        if !self.known.contains_key(&key) {
            self.wanted = Some(key);
        }
    }

    /// Asks for the one hovered last, unless one is being worked out.
    pub fn ask(&mut self, queue: &mut Queue, ask: impl FnOnce(&K) -> TraderAsk) {
        if self.asking.is_some() {
            return;
        }
        let Some(key) = self.wanted.take() else {
            return;
        };
        if !self.known.contains_key(&key) {
            self.asking = Some((queue.ask(ask(&key)), key));
        }
    }

    /// The build changed: all of it was the old one's. So is one still
    /// being worked out: things are numbered alike in every build (an item
    /// 3, a passive 7), so its answer would be shown for the new build's.
    pub fn forget(&mut self) {
        self.known.clear();
        self.asking = None;
    }

    /// Whether the answer numbered `id` is the one waited for here.
    pub fn waits_for(&self, id: u64) -> bool {
        self.asking.as_ref().is_some_and(|(asked, _)| *asked == id)
    }

    /// The answer waited for ([`Hovers::waits_for`]), kept.
    pub fn came(&mut self, answer: Result<V, String>) {
        if let Some((_, key)) = self.asking.take() {
            self.known.insert(key, answer);
        }
    }

    /// Nothing being worked out.
    pub fn idle(&self) -> bool {
        self.asking.is_none()
    }

    /// Nothing being worked out, nor about to be (a harness's "ready").
    pub fn settled(&self) -> bool {
        self.idle()
            && self
                .wanted
                .as_ref()
                .is_none_or(|k| self.known.contains_key(k))
    }
}

/// How the build a window looks at changed ([`Seen::look`]).
#[derive(Debug, PartialEq, Eq)]
pub enum Changed {
    /// The same file, saved again.
    Saved,
    /// Another build: what was typed for the old one goes too.
    Other,
}

/// The build a window last saw: its file, and a mark that changes when the
/// file does (when it was saved, or what it says).
pub struct Seen<M>(Option<(PathBuf, M)>);

impl<M: PartialEq> Seen<M> {
    pub fn new() -> Seen<M> {
        Seen(None)
    }

    pub fn path(&self) -> Option<&Path> {
        self.0.as_ref().map(|(path, _)| path.as_path())
    }

    /// Looks at the build in use. The first one seen is no change: the
    /// window has asked nothing yet.
    pub fn look(&mut self, path: PathBuf, mark: M) -> Option<Changed> {
        let changed = match &self.0 {
            None => None,
            Some((was, _)) if *was != path => Some(Changed::Other),
            Some((_, was)) if *was != mark => Some(Changed::Saved),
            Some(_) => return None,
        };
        self.0 = Some((path, mark));
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window's asks carry its own bits and never the same number twice:
    /// an answer goes to the window, and the ask, it is for.
    #[test]
    fn each_ask_has_its_own_number() {
        let mut q = Queue::new(1 << 40);
        let a = q.ask(TraderAsk::Sheet);
        let b = q.ask(TraderAsk::Sheet);
        assert_ne!(a, b);
        assert!(
            [a, b]
                .iter()
                .all(|id| id & (TRADER | 1 << 40) == TRADER | 1 << 40)
        );
        assert_eq!(q.take().len(), 2);
        assert!(q.is_empty());
        assert_ne!(q.ask(TraderAsk::Sheet), b, "after sending too");
    }

    /// The answer to what was asked before the build changed isn't shown;
    /// the one before it stays until the new build's comes.
    #[test]
    fn an_answer_from_before_a_change_is_not_shown() {
        let mut q = Queue::new(1 << 40);
        let mut about: About<&str> = About::new();
        assert!(about.missing());
        about.ask(&mut q, TraderAsk::Sheet);
        about.ask(&mut q, TraderAsk::Sheet);
        let asks = q.take();
        assert_eq!(asks.len(), 1, "once at a time");
        assert_eq!(about.came(asks[0].0 + 1), Came::Another);
        assert_eq!(about.came(asks[0].0), Came::Now);
        about.info = Some(Ok("build A"));

        about.ask(&mut q, TraderAsk::Sheet);
        assert!(about.build_changed(true), "shown: asked again");
        assert_eq!(about.info, Some(Ok("build A")), "the old one meanwhile");
        let id = q.take()[0].0;
        assert_eq!(about.came(id), Came::Old);
        // The next one is asked of the build as it is.
        about.ask(&mut q, TraderAsk::Sheet);
        let id = q.take()[0].0;
        assert_eq!(about.came(id), Came::Now);
    }

    /// Changed while the window is closed: forgotten, so opening it asks.
    #[test]
    fn a_closed_windows_answer_is_forgotten() {
        let mut about: About<&str> = About::new();
        about.info = Some(Ok("build A"));
        assert!(!about.build_changed(false));
        assert!(about.missing());
    }

    /// The audit's bug (2026-12-24): a tooltip asked for before a change
    /// was kept as the new build's.
    #[test]
    fn what_was_hovered_goes_with_the_build() {
        let mut q = Queue::new(1 << 40);
        let ask = |id: &u32| TraderAsk::ItemTooltip {
            id: *id,
            slot: None,
        };
        let mut tips: Hovers<u32, &str> = Hovers::new();
        tips.hovered(3);
        assert!(!tips.settled(), "about to be asked");
        tips.ask(&mut q, ask);
        let id = q.take()[0].0;
        // Another is hovered meanwhile: one at a time, the last one next.
        tips.hovered(4);
        tips.hovered(5);
        tips.ask(&mut q, ask);
        assert!(q.is_empty());
        assert!(tips.waits_for(id));
        tips.came(Ok("old helmet"));
        assert_eq!(tips.get(&3), Some(&Ok("old helmet")));
        tips.ask(&mut q, ask);
        let id = q.take()[0].0;

        tips.forget();
        assert!(tips.known().is_empty());
        assert!(!tips.waits_for(id), "its answer is the old build's");
        tips.hovered(3);
        tips.ask(&mut q, ask);
        assert_eq!(q.take().len(), 1, "asked of the new build");
    }

    /// A build is another one by its file; the same file saved again keeps
    /// what is typed in the window.
    #[test]
    fn a_change_says_whether_it_is_another_build() {
        let mut seen = Seen::new();
        assert_eq!(seen.look("a.xml".into(), 1), None, "the first is no change");
        assert_eq!(seen.look("a.xml".into(), 1), None);
        assert_eq!(seen.look("a.xml".into(), 2), Some(Changed::Saved));
        assert_eq!(seen.look("b.xml".into(), 2), Some(Changed::Other));
        assert_eq!(seen.path(), Some(Path::new("b.xml")));
        assert_eq!(seen.look("b.xml".into(), 2), None);
    }
}
