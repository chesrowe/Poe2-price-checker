//! When to tell the game to read the filter again.
//!
//! The game reads its item filter only at start, when it is picked in the
//! Options, or when the chat command `/reloaditemfilter` is typed. The
//! overlay rewrites the filter every few hours, so without a reload the
//! game keeps the old prices until the player picks the filter again.
//!
//! Ches chose (2026-12-19) to reload automatically, as MrW Overlay does
//! (`internal/app/filter_reload.go`), knowing it is input the game didn't
//! get from the player: the one exception to "one keypress, one game
//! action" (CLAUDE.md, rule 1). The line is typed only right after a
//! loading screen ends, as MrW does: the player is not typing in the chat
//! then, and the chat opens and closes before the area can be played. A
//! game started after the filter was written read it as it began, so
//! nothing is sent then.
//!
//! This is the decision alone (no I/O): the overlay feeds it the log's
//! lines and does the typing.

use crate::client_log::{self, Event};

/// The chat line that makes the game read its selected filter again.
pub const COMMAND: &str = "/reloaditemfilter";

/// Whether a written filter still waits for the game to read it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Reload {
    pending: bool,
}

/// What a log line means for the reload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Nothing to do.
    Wait,
    /// A loading screen just ended with a reload pending: type the
    /// command (if the game is in front), then call [`Reload::sent`].
    Send,
}

impl Reload {
    /// A new filter was written (with the setting on).
    pub fn written(&mut self) {
        self.pending = true;
    }

    /// The setting was switched off: nothing is sent.
    pub fn cancel(&mut self) {
        self.pending = false;
    }

    pub fn pending(&self) -> bool {
        self.pending
    }

    /// The command was typed: done until the next filter.
    pub fn sent(&mut self) {
        self.pending = false;
    }

    /// One new line of the game's `Client.txt`.
    ///
    /// A pending reload stays pending when the game was in the background
    /// at the loading screen (the caller doesn't call [`Self::sent`]): the
    /// next loading screen tries again, as MrW's does.
    pub fn line(&mut self, line: &str) -> Step {
        if !self.pending {
            return Step::Wait;
        }
        if client_log::loading_screen_ended(line) {
            return Step::Send;
        }
        // The game started after the filter was written: it read the new
        // file as it began.
        if client_log::parse_line(line).is_some_and(|l| l.event == Event::GameStarted) {
            self.pending = false;
        }
        Step::Wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOADED: &str = "2026/12/12 18:36:04 348804000 2caa1679 [INFO Client 26404] [LOADING SCREEN] (Clearfell Encampment) Duration = 4.1637 seconds";
    const OPENING: &str = "2026/12/12 18:30:00 ***** LOG FILE OPENING *****";
    const CHAT: &str = "2026/12/12 18:36:05 348805000 2caa1679 [INFO Client 26404] @From Someone: [LOADING SCREEN] (x) Duration";

    #[test]
    fn a_written_filter_is_reloaded_after_the_next_loading_screen() {
        let mut r = Reload::default();
        assert_eq!(r.line(LOADED), Step::Wait, "nothing written yet");
        r.written();
        assert_eq!(r.line(CHAT), Step::Wait, "a whisper isn't a loading screen");
        assert_eq!(r.line(LOADED), Step::Send);
        r.sent();
        assert_eq!(r.line(LOADED), Step::Wait, "once per filter");
    }

    #[test]
    fn a_game_in_the_background_is_tried_again_at_the_next_loading_screen() {
        let mut r = Reload::default();
        r.written();
        assert_eq!(r.line(LOADED), Step::Send);
        // Not sent (the game wasn't in front).
        assert_eq!(r.line(LOADED), Step::Send);
    }

    #[test]
    fn a_game_started_after_the_write_needs_no_reload() {
        let mut r = Reload::default();
        r.written();
        assert_eq!(r.line(OPENING), Step::Wait);
        assert!(!r.pending());
        assert_eq!(r.line(LOADED), Step::Wait);
    }

    #[test]
    fn switching_the_setting_off_cancels() {
        let mut r = Reload::default();
        r.written();
        r.cancel();
        assert_eq!(r.line(LOADED), Step::Wait);
    }
}
