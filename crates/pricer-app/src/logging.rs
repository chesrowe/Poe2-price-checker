//! The program's log: standard error, and for the overlay also
//! `poe2-pricer.log` in the logs folder.

use std::path::Path;

use tracing_subscriber::Layer;
use tracing_subscriber::filter::FilterExt;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Logs warnings and up for commands, info for the overlay, unless the
/// variable `var` says otherwise.
pub fn init(var: &str, log_dir: Option<&Path>) {
    let spec = std::env::var(var).ok();
    subscriber(spec.as_deref(), log_dir).init();
}

/// Keeps the WebSocket library's trace lines out, whatever the level asked
/// for: at trace it logs each handshake whole, the live search's cookie
/// (the POESESSID) included (rule 7). Its debug lines carry no headers.
fn no_handshakes<S>() -> impl tracing_subscriber::layer::Filter<S> + use<S> {
    tracing_subscriber::filter::filter_fn(|meta| {
        let target = meta.target();
        let socket = ["tungstenite", "tokio_tungstenite"].iter().any(|t| {
            target
                .strip_prefix(t)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
        });
        !socket || *meta.level() <= tracing::Level::DEBUG
    })
}

const LOG_FILE: &str = "poe2-pricer.log";
/// The log's most before it's started afresh (at the next start). Audit:
/// it was only ever appended to, and grew without end over weeks of play.
const LOG_MAX: u64 = 10 << 20;

/// A log over `max` bytes is moved to `<name>.old` (the one before it
/// goes), so the newest lines are always in the log and the last run's
/// in the old one, and the two never hold more than about twice `max`.
fn set_aside_if_big(log: &Path, max: u64) {
    let big = std::fs::metadata(log).is_ok_and(|m| m.len() > max);
    if big {
        let mut old = log.as_os_str().to_owned();
        old.push(".old");
        // Rename replaces the old one on Windows too (MoveFileEx with
        // REPLACE_EXISTING, as std does); a failure just keeps appending.
        let _ = std::fs::rename(log, old);
    }
}

/// The subscriber `init` sets up, at the levels `spec` names (an
/// `EnvFilter` string; the default when it is missing or doesn't read).
fn subscriber(
    spec: Option<&str>,
    log_dir: Option<&Path>,
) -> impl tracing::Subscriber + Send + Sync + 'static {
    let default = if log_dir.is_some() { "info" } else { "warn" };
    fn levels<S: tracing::Subscriber>(
        spec: Option<&str>,
        default: &str,
    ) -> impl tracing_subscriber::layer::Filter<S> + use<S> {
        spec.and_then(|s| tracing_subscriber::EnvFilter::try_new(s).ok())
            .unwrap_or_else(|| tracing_subscriber::EnvFilter::new(default))
            .and(no_handshakes())
    }
    let stderr = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .without_time()
        .with_target(false)
        .with_filter(levels(spec, default));
    let file = log_dir.and_then(|dir| {
        std::fs::create_dir_all(dir).ok()?;
        set_aside_if_big(&dir.join(LOG_FILE), LOG_MAX);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(LOG_FILE))
            .ok()?;
        Some(
            tracing_subscriber::fmt::layer()
                .with_writer(std::sync::Mutex::new(file))
                .with_target(false)
                .with_filter(levels(spec, default)),
        )
    });
    // What a harness run checks: info and up, whatever the console shows
    // (kept only once a run starts).
    let capture =
        crate::log_capture::Capture.with_filter(tracing_subscriber::filter::LevelFilter::INFO);
    tracing_subscriber::registry()
        .with(stderr)
        .with(file)
        .with(capture)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pricer_core::config::Config;
    use pricer_net::live::Session;
    use pricer_net::{Endpoints, Pricer};
    use tokio::io::AsyncReadExt;

    const SESSION: &str = "5ecre75e5510n1dabcdef0123456789a";

    #[test]
    fn a_big_log_is_started_afresh_and_the_last_kept() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join(LOG_FILE);
        std::fs::write(&log, "small").unwrap();
        set_aside_if_big(&log, 10);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "small");
        std::fs::write(&log, "much more than ten bytes").unwrap();
        set_aside_if_big(&log, 10);
        assert!(!log.exists());
        let old = dir.path().join(format!("{LOG_FILE}.old"));
        assert_eq!(
            std::fs::read_to_string(&old).unwrap(),
            "much more than ten bytes"
        );
        // Again: the older one is replaced.
        std::fs::write(&log, "another run, also too long").unwrap();
        set_aside_if_big(&log, 10);
        assert_eq!(
            std::fs::read_to_string(&old).unwrap(),
            "another run, also too long"
        );
    }

    /// Opens a live alert against a stand-in socket with the log at
    /// `spec`, and returns what the log file holds afterwards.
    async fn log_of_a_live_alert(spec: &str) -> String {
        // The program forwards `log` records (tungstenite's) to tracing.
        let _ = tracing_log::LogTracer::init();
        let logs = tempfile::tempdir().unwrap();
        let _guard = tracing::subscriber::set_default(subscriber(Some(spec), Some(logs.path())));

        // A socket that reads the handshake and hangs up.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut tcp, _) = listener.accept().await.unwrap();
            let mut buf = vec![0; 4096];
            let _ = tcp.read(&mut buf).await;
        });
        let trade = wiremock::MockServer::start().await;
        let config = Config {
            contact_email: "tester@example.com".into(),
            ..Config::default()
        };
        let endpoints = Endpoints {
            trade: trade.uri(),
            ninja: trade.uri(),
        };
        let cache = tempfile::tempdir().unwrap();
        let pricer = Pricer::new(&config, cache.path(), &endpoints)
            .unwrap()
            .with_league("Standard")
            .with_live_base(base);
        let session = Session::new(SESSION).unwrap();
        tracing::trace!(target: "pricer_net", "opening");
        pricer.live("Q1", &session, |_| {}).await;
        server.await.unwrap();
        std::fs::read_to_string(logs.path().join("poe2-pricer.log")).unwrap()
    }

    #[tokio::test]
    async fn the_session_never_reaches_the_log_even_at_trace() {
        for spec in [
            "trace",
            "tungstenite=trace,tokio_tungstenite=trace",
            "debug",
        ] {
            let log = log_of_a_live_alert(spec).await;
            assert!(!log.contains(SESSION), "{spec}: {log}");
        }
        // The level still holds for everything else.
        let log = log_of_a_live_alert("trace").await;
        assert!(log.contains("opening"), "{log}");
    }
}
