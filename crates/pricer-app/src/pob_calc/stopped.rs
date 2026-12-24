//! Why Path of Building's helper stopped, in plain words. What PoB last
//! printed used to be shown as it was: a long search that ran out of
//! memory said "Failed to test Belt mod: Has 2 Charm Slot" and
//! "RUST_BACKTRACE" (Ches's card, 2026-12-24), none of it the reason.

use std::fmt;

/// The helper's program ended by itself. An error of its own type, so
/// whoever can start another (the long search) knows this from an answer
/// PoB gave, which would only be given again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperStopped {
    /// The PC had no memory left to give it.
    pub out_of_memory: bool,
    /// How it ended ("exit code: 0xc0000409").
    status: String,
    /// The line it printed that says why, if one does.
    said: Option<String>,
}

/// What the helper prints when memory is refused it: Rust's allocator (all
/// of LuaJIT's memory comes through it), and LuaJIT's own error. The exit
/// code can't tell: 0xC0000409 is any program ending itself at once.
const NO_MEMORY: [&str; 2] = ["memory allocation of", "not enough memory"];

/// The words of a line that tells why a program ended. Only such a line is
/// shown: PoB prints all along ("Uniques loaded", "Failed to test Belt mod:
/// ..."), so its last line is nearly always about something else.
const WHY: [&str; 3] = ["error", "stopped", "panicked"];

impl HelperStopped {
    /// `status`: how its process ended; `printed`: its last lines.
    pub fn new(status: String, printed: &[String]) -> HelperStopped {
        HelperStopped {
            out_of_memory: printed.iter().any(|l| no_memory(l)),
            status,
            said: printed
                .iter()
                .rfind(|l| {
                    let l = l.to_lowercase();
                    WHY.iter().any(|w| l.contains(w))
                })
                .map(|l| l.trim().trim_start_matches("Error: ").to_owned()),
        }
    }
}

impl fmt::Display for HelperStopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.out_of_memory {
            return f.write_str(OUT_OF_MEMORY);
        }
        f.write_str("Path of Building stopped unexpectedly")?;
        match (&self.said, self.status.is_empty()) {
            (Some(said), _) => write!(f, ": {said}"),
            (None, false) => write!(f, " ({})", self.status),
            (None, true) => Ok(()),
        }
    }
}

impl std::error::Error for HelperStopped {}

const OUT_OF_MEMORY: &str = "your PC ran out of free memory, so Path of Building had to stop";

fn no_memory(text: &str) -> bool {
    NO_MEMORY.iter().any(|m| text.contains(m))
}

/// Whether an error is the helper having ended by itself.
pub fn helper_stopped(e: &anyhow::Error) -> bool {
    e.downcast_ref::<HelperStopped>().is_some() || out_of_memory(e)
}

/// Whether it's for want of memory. (By its words too: LuaJIT can refuse
/// one big table and live on to answer with the error.)
pub fn out_of_memory(e: &anyhow::Error) -> bool {
    e.downcast_ref::<HelperStopped>()
        .is_some_and(|s| s.out_of_memory)
        || no_memory(&format!("{e:#}"))
}

/// An error kept on disk by a version that kept all PoB printed, as it
/// would be said now; any other as it is.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn in_plain_words(kept: &str) -> String {
    match kept.split_once("the helper stopped (") {
        Some((_, rest)) => {
            let (status, printed) = rest.split_once(')').unwrap_or((rest, ""));
            let lines: Vec<String> = printed
                .trim_start_matches(':')
                .lines()
                .map(str::to_owned)
                .collect();
            HelperStopped::new(status.to_owned(), &lines).to_string()
        }
        None => kept.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The error on Ches's card (2026-12-24), as his search kept it.
    const KEPT: &str = "the helper stopped (exit code: 0xc0000409): Failed to test Belt mod: \
        Runic Ward recovery can Overflow maximum Runic Ward\nFailed to test Belt mod: Has 2 Charm \
        Slot\nFailed to test Belt mod: This item gains bonuses from Socketed Items as though it was \
        Boots\nfilters: 32, budget: 4\nmemory allocation of 49152 bytes failed\nnote: run with \
        `RUST_BACKTRACE=1` environment variable to display a backtrace";

    #[test]
    fn running_out_of_memory_is_said_in_plain_words() {
        assert_eq!(in_plain_words(KEPT), OUT_OF_MEMORY);
        let printed: Vec<String> = KEPT.lines().skip(1).map(str::to_owned).collect();
        let e = anyhow::Error::from(HelperStopped::new("exit code: 0xc0000409".into(), &printed))
            .context("starting it again");
        assert!(out_of_memory(&e) && helper_stopped(&e));
    }

    /// Another end keeps the one line that says why, not what PoB printed
    /// last ("Uniques loaded", when the helper was killed in a test).
    #[test]
    fn another_stop_says_what_it_can() {
        let lines = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let s = HelperStopped::new(
            "exit code: 1".into(),
            &lines(&["Error: the driver stopped: no Launch.lua", "Uniques loaded"]),
        );
        assert!(!s.out_of_memory);
        assert_eq!(
            s.to_string(),
            "Path of Building stopped unexpectedly: the driver stopped: no Launch.lua"
        );
        let quiet = HelperStopped::new("exit code: 1".into(), &lines(&["Uniques loaded"]));
        assert_eq!(
            quiet.to_string(),
            "Path of Building stopped unexpectedly (exit code: 1)"
        );
        // PoB's own answer isn't a stop, and starting again won't help.
        assert!(!helper_stopped(&anyhow::anyhow!(
            "no skill rotation is kept"
        )));
        assert_eq!(in_plain_words("no goal"), "no goal");
    }
}
