//! Keeps the Market's Kalguuran gems priced: decides when the next gem is
//! looked up on the trade site, and keeps the prices found
//! (`pricer_core::kalguuran` says why they come from there).
//!
//! One gem at a time, each started by the app's own tick, instead of one
//! long-running sweep: a stopped app simply carries on with the next gem
//! due, a changed league or contact is used from the next gem on, and a
//! wait the server asks for only moves the next start (rule 4: nothing is
//! retried in a loop).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pricer_core::kalguuran::{self, GemPrice, Scan};
use pricer_net::NetError;

/// A gem whose look-up failed is left this long, so one the site refuses
/// doesn't hold up the others or get asked for every minute.
const FAILED_WAIT: Duration = Duration::from_secs(3600);
/// Failures in a row that mean the site (or the network) is down, and the
/// rest before trying again.
const MAX_FAILURES: u32 = 3;
const DOWN_WAIT: Duration = Duration::from_secs(15 * 60);

pub struct GemScan {
    scan: Scan,
    file: PathBuf,
    /// Whether look-ups may be sent: not from a harness or preview run on
    /// the real site (it would spend the user's quota).
    may_scan: bool,
    /// The pause before each request (none against a stand-in).
    pub pause: Duration,
    /// A gem is being looked up.
    asking: bool,
    not_before: Option<Instant>,
    failures: u32,
    /// Gems left alone until then: failed, or listed by poe.ninja.
    skip: HashMap<String, Instant>,
    /// A price came since the Market's tab was last made.
    changed: bool,
    /// When the tab was last on screen, this run: prices are looked up
    /// again sooner for a while after ([`kalguuran::IN_USE_FOR`]).
    seen: Option<Instant>,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl GemScan {
    pub fn new(cache_dir: &Path, scripted: bool) -> Self {
        let file = cache_dir.join(kalguuran::FILE);
        let stand_in = crate::check::trade_is_a_stand_in();
        Self {
            scan: std::fs::read_to_string(&file)
                .map(|json| Scan::from_json(&json))
                .unwrap_or_default(),
            file,
            may_scan: !scripted || stand_in,
            pause: if stand_in {
                Duration::ZERO
            } else {
                kalguuran::PAUSE
            },
            asking: false,
            not_before: None,
            failures: 0,
            skip: HashMap::new(),
            changed: false,
            seen: None,
        }
    }

    /// The gem to look up now, if any (marked as asked for). `on_screen`:
    /// the tab is open. `used`: it is, or one of its gems is a favourite.
    /// `setting`: the config's league.
    pub fn next(&mut self, on_screen: bool, used: bool, setting: &str) -> Option<String> {
        if !self.may_scan {
            return None;
        }
        let now = unix_now();
        // Written at most hourly while the tab stays open.
        if on_screen {
            self.seen = Some(Instant::now());
        }
        if used && self.scan.opened.is_none_or(|at| at + 3600 <= now) {
            self.scan.opened = Some(now);
            self.save();
        }
        let waiting = self.not_before.is_some_and(|at| Instant::now() < at);
        if self.asking || waiting || !self.scan.wanted(now) {
            return None;
        }
        let at = Instant::now();
        self.skip.retain(|_, until| *until > at);
        let in_use = self
            .seen
            .is_some_and(|t| t.elapsed() < kalguuran::IN_USE_FOR);
        let refresh = if in_use {
            kalguuran::REFRESH_IN_USE
        } else {
            kalguuran::REFRESH
        };
        let gem = self
            .scan
            .next(setting, refresh, now, |name| self.skip.contains_key(name))?;
        self.asking = true;
        Some(gem)
    }

    /// When to wake up for the next look-up (the overlay doesn't redraw by
    /// itself while idle); `None` while nobody uses the tab.
    pub fn wake(&self) -> Option<Duration> {
        if !self.may_scan || self.asking || !self.scan.wanted(unix_now()) {
            return None;
        }
        let left = self
            .not_before
            .map(|at| at.saturating_duration_since(Instant::now()))
            .filter(|d| !d.is_zero());
        // Nothing waiting: every gem is fresh, so a look now and then does.
        Some(left.unwrap_or(Duration::from_secs(600)))
    }

    /// A look-up's answer: the league and price, no price when poe.ninja
    /// lists the gem.
    pub fn answered(
        &mut self,
        name: &str,
        setting: &str,
        result: Result<(String, Option<GemPrice>), NetError>,
    ) {
        self.asking = false;
        let now = Instant::now();
        match result {
            Ok((league, Some(price))) => {
                self.failures = 0;
                self.scan.record(setting, &league, name, price);
                self.save();
                self.changed = true;
                self.not_before = Some(now + self.pause);
            }
            // No trade request was sent, so no pause either.
            Ok((_, None)) => {
                self.skip.insert(name.to_owned(), now + kalguuran::REFRESH);
            }
            Err(
                NetError::RateLimited { retry_in }
                | NetError::Penalized { retry_in, .. }
                | NetError::FailedRecently { retry_in, .. },
            ) => {
                self.not_before = Some(now + retry_in + self.pause);
            }
            Err(e) => {
                tracing::info!(error = %e, gem = name, "a Kalguuran gem couldn't be priced");
                self.failures += 1;
                self.skip.insert(name.to_owned(), now + FAILED_WAIT);
                let down = self.failures >= MAX_FAILURES;
                if down {
                    self.failures = 0;
                }
                self.not_before = Some(now + if down { DOWN_WAIT } else { self.pause });
            }
        }
    }

    /// Whether a price came since last asked.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// For the harness: how many gems were looked up.
    pub fn state(&self) -> serde_json::Value {
        serde_json::json!({
            "may_scan": self.may_scan,
            "asking": self.asking,
            "looked_up": self.scan.prices.len(),
        })
    }

    /// Kept whole or not at all: written beside, then put in place.
    fn save(&self) {
        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = self.file.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec(&self.scan)?)?;
            std::fs::rename(&tmp, &self.file)
        };
        if let Err(e) = write() {
            tracing::warn!(error = %e, "the Kalguuran gems' prices couldn't be kept");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(dir: &Path) -> GemScan {
        let mut s = GemScan::new(dir, false);
        s.pause = Duration::ZERO;
        s
    }

    fn found() -> Result<(String, Option<GemPrice>), NetError> {
        let price = GemPrice {
            exalted: Some(3.0),
            listings: 9,
            at: unix_now(),
            alone: false,
        };
        Ok(("L".into(), Some(price)))
    }

    #[test]
    fn gems_are_priced_one_at_a_time_and_kept_between_runs() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = scan(dir.path());
        assert_eq!(s.next(false, false, ""), None, "the tab was never open");
        let first = s.next(true, true, "").unwrap();
        assert_eq!(s.next(true, true, ""), None, "one at a time");
        s.answered(&first, "", found());
        assert!(s.take_changed() && !s.take_changed());
        // The next start carries on, with the tab closed.
        let second = scan(dir.path()).next(false, false, "").unwrap();
        assert_ne!(first, second);
    }

    /// Closing the tab doesn't stop the going over of old prices at once: a
    /// short look at it is enough.
    #[test]
    fn prices_hours_old_are_looked_up_again_once_the_tab_is_on_screen() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = scan(dir.path());
        s.scan.opened = Some(unix_now());
        for name in kalguuran::names() {
            let price = GemPrice {
                exalted: Some(3.0),
                listings: 9,
                at: unix_now() - 5 * 3600,
                alone: false,
            };
            s.scan.record("", "L", &name, price);
        }
        assert_eq!(s.next(false, true, ""), None, "only starred: once a day");
        let first = s.next(true, true, "").unwrap();
        s.answered(&first, "", found());
        assert!(s.next(false, false, "").is_some_and(|n| n != first));
    }

    #[test]
    fn a_rate_limit_waits_and_a_refused_gem_is_passed_over() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = scan(dir.path());
        let first = s.next(true, true, "").unwrap();
        s.answered(&first, "", Err(NetError::NotReady("no".into())));
        let second = s.next(true, true, "").unwrap();
        assert_ne!(first, second);
        let retry_in = Duration::from_secs(600);
        s.answered(&second, "", Err(NetError::RateLimited { retry_in }));
        assert_eq!(s.next(true, true, ""), None);
        assert!(s.wake().unwrap() > Duration::from_secs(590));
    }
}
