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
