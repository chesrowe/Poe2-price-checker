//! The program's log lines, kept in memory once a harness run starts (its
//! `expect_log`, `expect_no_log` and `log` steps): a tracing layer that
//! writes each event as `LEVEL target: message key=value...`.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use tracing::field::{Field, Visit};

static ON: AtomicBool = AtomicBool::new(false);
static LINES: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
/// Lines kept, the oldest dropped first.
const KEEP: usize = 5000;

/// Starts keeping lines (until the program ends).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn start() {
    ON.store(true, Ordering::Relaxed);
}

/// The lines kept so far, oldest first.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn lines() -> Vec<String> {
    LINES
        .lock()
        .map(|l| l.iter().cloned().collect())
        .unwrap_or_default()
}

/// The first line kept so far that holds `text`, in its case: `ERROR`
/// finds error-level lines, not a warning's `error=` field.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn line_holding(text: &str) -> Option<String> {
    first_holding(lines(), text)
}

/// The first of `lines` that holds `text`, in its case.
fn first_holding(lines: Vec<String>, text: &str) -> Option<String> {
    lines.into_iter().find(|l| l.contains(text))
}

/// The layer to add to the program's subscriber.
pub struct Capture;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Capture {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if !ON.load(Ordering::Relaxed) {
            return;
        }
        let meta = event.metadata();
        let mut fields = Fields(String::new());
        event.record(&mut fields);
        let line = format!("{} {}: {}", meta.level(), meta.target(), fields.0.trim());
        if let Ok(mut lines) = LINES.lock() {
            if lines.len() == KEEP {
                lines.pop_front();
            }
            lines.push_back(line);
        }
    }
}

/// An event's fields: the message first as it was written, the others as
/// `key=value`.
struct Fields(String);

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            let _ = write!(self.0, " {value}");
        } else {
            let _ = write!(self.0, " {}={value}", field.name());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.0, " {value:?}");
        } else {
            let _ = write!(self.0, " {}={value:?}", field.name());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn a_line_holds_a_text_in_its_case_only() {
        let lines = vec![
            "WARN poe2_pricer::game_ui: no game fonts error=not found".to_owned(),
            "INFO poe2_pricer::pob_calc: Path of Building's calculations are ready".to_owned(),
        ];
        // `expect_no_log: "ERROR"` looks for error-level lines, not a
        // warning's `error=` field.
        assert_eq!(first_holding(lines.clone(), "ERROR"), None);
        assert_eq!(
            first_holding(lines.clone(), "WARN").as_deref(),
            Some(lines[0].as_str())
        );
        assert_eq!(
            first_holding(lines.clone(), "calculations are ready").as_deref(),
            Some(lines[1].as_str())
        );
        assert_eq!(first_holding(lines, "Calculations Are Ready"), None);
    }

    #[test]
    fn events_are_kept_once_started() {
        let subscriber = tracing_subscriber::registry().with(Capture);
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!("before the start");
            start();
            tracing::info!(build = "b.xml", "read a build");
            tracing::warn!(error = %"no answer", "Path of Building's calculation");
        });
        let lines = lines();
        assert!(!lines.iter().any(|l| l.contains("before the start")));
        assert!(
            lines.contains(
                &"INFO poe2_pricer::log_capture::tests: read a build build=b.xml".to_owned()
            ),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("WARN") && l.contains("error=no answer")),
            "{lines:?}"
        );
    }
}
