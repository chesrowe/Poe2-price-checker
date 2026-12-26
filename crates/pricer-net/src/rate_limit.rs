//! GGG's header-driven rate limits.
//!
//! Every trade response says which limits apply and how much of each is used:
//!
//! ```text
//! X-Rate-Limit-Policy: trade-search-request-limit
//! X-Rate-Limit-Rules: Ip
//! X-Rate-Limit-Ip: 8:10:60,15:60:120          max hits : period s : penalty s
//! X-Rate-Limit-Ip-State: 1:10:0,1:60:0        hits     : period s : penalty left s
//! ```
//!
//! A [`Limiter`] keeps one policy's rules and the times of its recent and
//! reserved requests. Before a request it says how long to wait until every
//! window has room; after a response it takes the server's rules and catches
//! up with the server's counts, never down (EE2's `adjustRateLimits`). An
//! active penalty or a 429 blocks the policy until it ends. Times are tokio's,
//! so tests run under `tokio::time::pause`.

use std::collections::VecDeque;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::time::Instant;

/// One limit: at most `max_hits` requests in any `period`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub max_hits: u32,
    pub period: Duration,
    /// How long the server blocks a client that breaks the rule.
    pub penalty: Duration,
}

impl Rule {
    /// The hits this program allows itself in a window: a tenth (at least
    /// one) under the server's limit, so a hit counted differently (a clock,
    /// the trade website opened in a browser) can't earn a penalty, which
    /// lasts minutes. A rule of one or two hits is kept as it is.
    pub fn usable_hits(&self) -> u32 {
        if self.max_hits <= 2 {
            self.max_hits
        } else {
            self.max_hits - (self.max_hits / 10).max(1)
        }
    }
}

/// A rule's use as the server counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleState {
    pub hits: u32,
    pub period: Duration,
    /// The penalty still running, zero if none.
    pub penalty_left: Duration,
}

/// What one response's headers say: each rule with its current state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerLimits {
    pub policy: Option<String>,
    pub rules: Vec<(Rule, Option<RuleState>)>,
}

/// Reads the rate-limit headers through `header` (a case-insensitive lookup).
/// `None` when the response carries no rules.
pub fn read_headers(header: impl Fn(&str) -> Option<String>) -> Option<ServerLimits> {
    let names = header("x-rate-limit-rules")?;
    let mut rules = Vec::new();
    for name in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let name = name.to_ascii_lowercase();
        // A rule without (or with a garbled) header is left out alone: the
        // others, and their penalties, still count.
        let Some(limits) = header(&format!("x-rate-limit-{name}")).and_then(|h| parse_triples(&h))
        else {
            tracing::warn!(rule = %name, "a rate-limit rule without its limits");
            continue;
        };
        let states = header(&format!("x-rate-limit-{name}-state")).and_then(|s| parse_triples(&s));
        for (i, (max_hits, period, penalty)) in limits.into_iter().enumerate() {
            let rule = Rule {
                max_hits,
                period: secs(period),
                penalty: secs(penalty),
            };
            let state = states
                .as_ref()
                .and_then(|s| s.get(i))
                .map(|&(hits, period, left)| RuleState {
                    hits,
                    period: secs(period),
                    penalty_left: secs(left),
                });
            rules.push((rule, state));
        }
    }
    (!rules.is_empty()).then(|| ServerLimits {
        policy: header("x-rate-limit-policy"),
        rules,
    })
}

/// `8:10:60,15:60:120` -> `[(8, 10, 60), (15, 60, 120)]`.
fn parse_triples(text: &str) -> Option<Vec<(u32, u32, u32)>> {
    text.split(',')
        .map(|part| {
            let mut n = part.trim().split(':').map(|v| v.trim().parse::<u32>());
            let triple = (n.next()?.ok()?, n.next()?.ok()?, n.next()?.ok()?);
            n.next().is_none().then_some(triple)
        })
        .collect()
}

fn secs(s: u32) -> Duration {
    Duration::from_secs(u64::from(s))
}

fn secs_u64(s: u64) -> Duration {
    Duration::from_secs(s)
}

/// `wall` in unix milliseconds.
fn unix_ms(wall: SystemTime) -> u64 {
    wall.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// `wall` since the epoch, to the nanosecond.
fn since_epoch(wall: SystemTime) -> Duration {
    wall.duration_since(UNIX_EPOCH).unwrap_or_default()
}

/// A kept time (unix ms) as an [`Instant`], given that `now` is `wall`:
/// to the nanosecond, so that kept again ([`Limiter::snapshot`] rounds to
/// the nearest millisecond) it is the same number, whichever program
/// reads and keeps it.
fn to_instant(ms: u64, now: Instant, wall: Duration) -> Option<Instant> {
    to_instant_with(ms, wall, |d| now.checked_sub(d), |d| now.checked_add(d))
}

/// [`to_instant`] with the clock's own steps: `back(d)` is `now - d` and
/// `ahead(d)` is `now + d`, `None` where the clock can't tell such a time.
///
/// A time further back than the clock can tell (on Windows an `Instant`
/// starts at the boot, so a hit kept before a reboot) is taken as the
/// earliest time it can tell: later than it was, so the hit counts a
/// little longer, never less. Dropping it (as until the 2026-12-18 audit)
/// started poe.ninja's hourly budget empty after every reboot (rule 6).
fn to_instant_with<T: Copy>(
    ms: u64,
    wall: Duration,
    back: impl Fn(Duration) -> Option<T>,
    ahead: impl Fn(Duration) -> Option<T>,
) -> Option<T> {
    let at = Duration::from_millis(ms);
    if at >= wall {
        return ahead(at - wall);
    }
    let want = wall - at;
    if let Some(t) = back(want) {
        return Some(t);
    }
    // The furthest back the clock goes, to the millisecond: a binary
    // search between nothing back (always told) and `want` (not).
    let (mut lo, mut hi) = (Duration::ZERO, want);
    while hi - lo > Duration::from_millis(1) {
        let mid = lo + (hi - lo) / 2;
        if back(mid).is_some() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    back(lo)
}

/// A [`Limiter`] as kept on disk, in wall-clock time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub rules: Vec<SavedRule>,
    pub blocked_until_unix_ms: Option<u64>,
    /// How long the block had left when saved: a restored block is never
    /// longer, whatever the clock did between the runs.
    #[serde(default)]
    pub blocked_for_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRule {
    pub max_hits: u32,
    pub period_secs: u64,
    pub penalty_secs: u64,
    /// The hits counted against this rule.
    pub hits_unix_ms: Vec<u64>,
}

/// `Retry-After` in seconds, as GGG sends it (at most a day: a bigger one
/// is garbled, and mustn't overflow the clock).
pub fn parse_retry_after(value: &str) -> Option<Duration> {
    value
        .trim()
        .parse::<u64>()
        .ok()
        .map(|s| Duration::from_secs(s).min(LONGEST_WAIT))
}

/// The longest any wait the server asks for is kept.
pub const LONGEST_WAIT: Duration = Duration::from_secs(24 * 60 * 60);

/// Added to every period: the server's clock and ours, and the request's
/// time in flight, differ (EE2's `apiLatencySeconds`).
pub const SAFETY_MARGIN: Duration = Duration::from_secs(1);

/// The limit used until a policy's first response: one request per 5 s (EE2's default).
pub const INITIAL_RULE: Rule = Rule {
    max_hits: 1,
    period: Duration::from_secs(5),
    penalty: Duration::ZERO,
};

/// Why a request may not go now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limited {
    /// How long until it could.
    pub retry_in: Duration,
    /// The server blocked the policy (a 429 or a penalty it reported), as
    /// opposed to this program pacing itself under the rules.
    pub penalty: bool,
}

/// One policy's limits and the requests counted against them.
#[derive(Debug, Clone)]
pub struct Limiter {
    rules: Vec<Rule>,
    /// When requests went, or are reserved to go, in order. They count
    /// against every rule.
    hits: VecDeque<Instant>,
    /// Per rule (same index as `rules`): hits the server counted that we
    /// didn't send, in order. Each counts only against its own rule, so a
    /// long window's count never spills into a short window (EE2 keeps one
    /// stack per rule for the same reason).
    server_only: Vec<VecDeque<Instant>>,
    blocked_until: Option<Instant>,
    /// Keep a spare tenth under each rule ([`Rule::usable_hits`]): for a
    /// server's rules, not a budget this program sets itself.
    spare: bool,
    /// The hits (unix ms) this limiter has kept on disk or read from it:
    /// what [`Self::merge`] finds there again is not counted twice.
    known: Vec<u64>,
}

impl Default for Limiter {
    fn default() -> Self {
        Self::new(vec![INITIAL_RULE])
    }
}

impl Limiter {
    pub fn new(rules: Vec<Rule>) -> Self {
        Self {
            server_only: vec![VecDeque::new(); rules.len()],
            rules,
            hits: VecDeque::new(),
            blocked_until: None,
            spare: true,
            known: Vec::new(),
        }
    }

    /// A budget this program sets itself (poe.ninja's hourly one): its
    /// rules are kept exactly, with nothing spare.
    pub fn exact(rules: Vec<Rule>) -> Self {
        Self {
            spare: false,
            ..Self::new(rules)
        }
    }

    /// This limiter kept exactly, with nothing spare (a restored [`Self::exact`]).
    pub fn into_exact(self) -> Self {
        Self {
            spare: false,
            ..self
        }
    }

    /// Hits counted against `rule` (an index into `rules`): ours and the
    /// server's extra ones.
    fn hits_for(&self, rule: usize) -> impl Iterator<Item = &Instant> {
        self.hits.iter().chain(&self.server_only[rule])
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// How long from `now` until a request breaks no rule.
    pub fn wait_needed(&self, now: Instant) -> Duration {
        let blocked = self.blocked_until.filter(|b| *b > now);
        let mut candidates: Vec<Instant> = std::iter::once(now).chain(blocked).collect();
        for (i, rule) in self.rules.iter().enumerate() {
            let window = rule.period + SAFETY_MARGIN;
            candidates.extend(self.hits_for(i).map(|h| *h + window));
        }
        candidates.sort();
        let earliest = blocked.unwrap_or(now);
        candidates
            .into_iter()
            .filter(|t| *t >= earliest)
            .find(|t| self.has_room_at(*t))
            // No time has room: a rule allows no hits at all (a garbled
            // `0:10:60`). That is nothing allowed, not everything: wait out
            // the longest window, and look again then (audit 2026-12-18;
            // falling back to `earliest` let every request through).
            .unwrap_or_else(|| {
                earliest
                    + self
                        .rules
                        .iter()
                        .map(|r| r.period + SAFETY_MARGIN)
                        .max()
                        .unwrap_or_default()
                        .max(Duration::from_secs(60))
            })
            - now
    }

    /// [`Self::has_room_at`] with the hit reserved for `reserved` left out.
    #[cfg(test)]
    fn has_room_at_without(&self, t: Instant, reserved: Instant) -> bool {
        let mut other = self.clone();
        other.cancel(reserved);
        other.has_room_at(t)
    }

    /// How long from `now` until a request nobody is waiting for (the
    /// upgrade watch's) may go: until every window would still have room for
    /// `keep` more after it, so that a price check pressed right then finds
    /// the limits as free as if the request had never been.
    ///
    /// `keep` is what one price check may need. A rule too small to spare
    /// that much has half its room kept instead, and one of a single hit
    /// (the one used until the site's first answer) just that hit's turn:
    /// asking more than a rule can ever give would mean never.
    pub fn spare_wait(&self, now: Instant, keep: u32) -> Duration {
        let blocked = self.blocked_until.filter(|b| *b > now);
        let earliest = blocked.unwrap_or(now);
        let fits = |t: Instant| {
            self.rules.iter().enumerate().all(|(i, rule)| {
                let window = rule.period + SAFETY_MARGIN;
                let used = self
                    .hits_for(i)
                    .filter(|h| {
                        h.saturating_duration_since(t) < window
                            && t.saturating_duration_since(**h) < window
                    })
                    .count() as u32;
                let usable = rule.usable_hits();
                let most = if usable > 2 * keep {
                    usable - keep
                } else {
                    (usable / 2).max(1)
                };
                used < most
            })
        };
        // Room only comes back when a hit leaves its window: those are the
        // only times worth asking about.
        let mut times = vec![earliest];
        for (i, rule) in self.rules.iter().enumerate() {
            let window = rule.period + SAFETY_MARGIN;
            times.extend(self.hits_for(i).map(|h| *h + window));
        }
        times.sort();
        times
            .into_iter()
            .filter(|t| *t >= earliest)
            .find(|t| fits(*t))
            // A rule of no hits at all (garbled): look again later.
            .unwrap_or(earliest + Duration::from_secs(60 * 10))
            - now
    }

    /// Whether a request at `t` keeps every window within its rule. A window
    /// is any span of one period, so hits on either side of `t` count.
    fn has_room_at(&self, t: Instant) -> bool {
        self.rules.iter().enumerate().all(|(i, rule)| {
            let window = rule.period + SAFETY_MARGIN;
            let near = self
                .hits_for(i)
                .filter(|h| {
                    h.saturating_duration_since(t) < window
                        && t.saturating_duration_since(**h) < window
                })
                .count();
            let usable = if self.spare {
                rule.usable_hits()
            } else {
                rule.max_hits
            };
            near < usable as usize
        })
    }

    /// Reserves the next request: the wait before sending it, or [`Limited`]
    /// when that wait is longer than `max_wait` (nothing is reserved then).
    pub fn reserve(&mut self, now: Instant, max_wait: Duration) -> Result<Duration, Limited> {
        let wait = self.wait_needed(now);
        if wait > max_wait {
            let penalty = self
                .blocked_until(now)
                .is_some_and(|b| b - now + max_wait >= wait);
            return Err(Limited {
                retry_in: wait,
                penalty,
            });
        }
        let at = now + wait;
        let pos = self.hits.partition_point(|h| *h <= at);
        self.hits.insert(pos, at);
        Ok(wait)
    }

    /// A request reserved for `reserved_at` is due (`now`): checked again,
    /// since others' slow answers ([`Self::settle`]) or a server's counts
    /// may have filled its window meanwhile. `Ok(ZERO)`: it goes now (its
    /// hit is counted from `now`); `Ok(wait)`: it is reserved again, that
    /// much later; `Err`: the wait is past `max_wait` (nothing reserved).
    pub fn recheck(
        &mut self,
        reserved_at: Instant,
        now: Instant,
        max_wait: Duration,
    ) -> Result<Duration, Limited> {
        self.cancel(reserved_at);
        self.reserve(now, max_wait)
    }

    /// A request reserved for `reserved_at` was answered at `now`: its hit is
    /// counted from `now` instead. The server counted it on arrival, at some
    /// time between the two, so its window there ends no later than ours; a
    /// slow request (a new connection, a busy site) can't make the next one
    /// early. Nothing changes if no hit was reserved for `reserved_at`.
    pub fn settle(&mut self, reserved_at: Instant, now: Instant) {
        if now <= reserved_at {
            return;
        }
        let Some(pos) = self.hits.iter().position(|h| *h == reserved_at) else {
            return;
        };
        self.hits.remove(pos);
        let pos = self.hits.partition_point(|h| *h <= now);
        self.hits.insert(pos, now);
    }

    /// A request reserved for `reserved_at` was never sent (its check was
    /// stopped while it waited, or a penalty came first): its hit goes.
    pub fn cancel(&mut self, reserved_at: Instant) {
        if let Some(pos) = self.hits.iter().position(|h| *h == reserved_at) {
            self.hits.remove(pos);
        }
    }

    /// Takes a response's limits: the server's rules replace ours, our counts
    /// catch up with the server's, and an active penalty blocks.
    pub fn update(&mut self, limits: &ServerLimits, now: Instant) {
        let rules: Vec<Rule> = limits.rules.iter().map(|(rule, _)| *rule).collect();
        if rules != self.rules {
            // The extra hits belong to rules that are gone; the server's
            // states below count them again.
            self.server_only = vec![VecDeque::new(); rules.len()];
            self.rules = rules;
        }
        self.forget_old(now);
        for (i, (rule, state)) in limits.rules.iter().enumerate() {
            let Some(state) = state else { continue };
            let window = rule.period + SAFETY_MARGIN;
            let counted = self
                .hits_for(i)
                .filter(|h| now.saturating_duration_since(**h) < window && **h <= now)
                .count() as u32;
            // The server saw more than we did (another program, or a restart):
            // count its hits as made just now, against this rule only.
            // (A count past the rule's limit adds nothing: it is spent.)
            for _ in counted..state.hits.min(rule.max_hits.saturating_add(1)) {
                self.server_only[i].push_back(now);
            }
            if !state.penalty_left.is_zero() {
                self.block_for(state.penalty_left, now);
            }
        }
    }

    /// Blocks the policy for `duration` (a 429's `Retry-After`).
    pub fn block_for(&mut self, duration: Duration, now: Instant) {
        let duration = duration.min(LONGEST_WAIT);
        self.block_until(now.checked_add(duration).unwrap_or(now));
    }

    /// Blocks the policy until `until`, or later if it already was (the
    /// same server policy's block, seen by another limiter).
    pub fn block_until(&mut self, until: Instant) {
        self.blocked_until = Some(self.blocked_until.map_or(until, |b| b.max(until)));
    }

    pub fn blocked_until(&self, now: Instant) -> Option<Instant> {
        self.blocked_until.filter(|b| *b > now)
    }

    /// A hit the server counts against this policy's rules though another
    /// limiter sent it (a fetch with the session and one without share the
    /// site's fetch policy): counted against every rule, which may count
    /// it where the server doesn't (an `Account` rule), never the reverse.
    pub fn count_hit(&mut self, at: Instant) {
        for extra in &mut self.server_only {
            let pos = extra.partition_point(|h| *h <= at);
            extra.insert(pos, at);
        }
    }

    /// Takes in what other programs on the same cache folder kept
    /// (`saved`, as read from disk): its block, if it ends later, and the
    /// hits it holds that this limiter hasn't kept or read before (by their
    /// millisecond, which reading and keeping again doesn't change; two
    /// programs' hits in one millisecond count once). So this limiter's own
    /// hits, kept there before, are not counted twice, even once settled
    /// or cancelled since. Each of
    /// this limiter's rules takes the hits of the saved rule of its period,
    /// else of the longest saved rule; this limiter's rules stay.
    pub fn merge(&mut self, saved: &Snapshot, now: Instant, wall: SystemTime) {
        let other = Self::restore(saved, now, wall);
        if let Some(until) = other.blocked_until {
            self.block_until(until);
        }
        let known = |ms: u64| self.known.contains(&ms);
        let mut added: Vec<Vec<u64>> = vec![Vec::new(); self.rules.len()];
        for (i, rule) in self.rules.iter().enumerate() {
            let same = saved
                .rules
                .iter()
                .position(|r| secs_u64(r.period_secs) == rule.period);
            let longest = (0..saved.rules.len()).max_by_key(|&j| saved.rules[j].period_secs);
            let Some(j) = same.or(longest) else { continue };
            added[i] = saved.rules[j]
                .hits_unix_ms
                .iter()
                .copied()
                .filter(|ms| !known(*ms))
                .collect();
        }
        for (extra, added) in self.server_only.iter_mut().zip(&added) {
            for at in added
                .iter()
                .filter_map(|ms| to_instant(*ms, now, since_epoch(wall)))
            {
                let pos = extra.partition_point(|h| *h <= at);
                extra.insert(pos, at);
            }
        }
        self.known.extend(added.into_iter().flatten());
        self.known.sort_unstable();
        self.known.dedup();
        self.forget_old(now);
        self.forget_known(unix_ms(wall));
    }

    /// [`Self::snapshot`], to be kept on disk: its hits are known after.
    pub fn snapshot_kept(&mut self, now: Instant, wall: SystemTime) -> Snapshot {
        let snapshot = self.snapshot(now, wall);
        self.known
            .extend(snapshot.rules.iter().flat_map(|r| &r.hits_unix_ms));
        self.known.sort_unstable();
        self.known.dedup();
        self.forget_known(unix_ms(wall));
        snapshot
    }

    /// Drops known hits too old to count against any rule.
    fn forget_known(&mut self, wall_ms: u64) {
        let longest = self
            .rules
            .iter()
            .map(|r| r.period + SAFETY_MARGIN)
            .max()
            .unwrap_or_default()
            .as_millis() as u64;
        self.known
            .retain(|ms| wall_ms.saturating_sub(*ms) < longest);
    }

    /// The limiter as wall-clock times, to be kept on disk: a program started
    /// next (another `check`) must not forget what this one used.
    pub fn snapshot(&self, now: Instant, wall: SystemTime) -> Snapshot {
        let to_wall = |t: Instant| -> u64 {
            let at = if t >= now {
                wall + (t - now)
            } else {
                wall - (now - t)
            };
            // Rounded, not cut: read back elsewhere a few microseconds off,
            // it keeps its number ([`to_instant`]).
            ((since_epoch(at).as_micros() + 500) / 1000) as u64
        };
        Snapshot {
            rules: self
                .rules
                .iter()
                .enumerate()
                .map(|(i, rule)| SavedRule {
                    max_hits: rule.max_hits,
                    period_secs: rule.period.as_secs(),
                    penalty_secs: rule.penalty.as_secs(),
                    hits_unix_ms: self.hits_for(i).map(|h| to_wall(*h)).collect(),
                })
                .collect(),
            blocked_until_unix_ms: self.blocked_until(now).map(to_wall),
            blocked_for_ms: self
                .blocked_until(now)
                .map(|b| (b - now).as_millis() as u64),
        }
    }

    /// A limiter from a [`Snapshot`]; hits too old to count are left out.
    pub fn restore(saved: &Snapshot, now: Instant, wall: SystemTime) -> Self {
        let wall_at = since_epoch(wall);
        let to_instant = |ms: u64| to_instant(ms, now, wall_at);
        let rules = saved
            .rules
            .iter()
            .map(|r| Rule {
                max_hits: r.max_hits,
                period: secs_u64(r.period_secs),
                penalty: secs_u64(r.penalty_secs),
            })
            .collect();
        let mut limiter = Self::new(rules);
        // Every saved hit counts against its own rule only, as the server's
        // extra hits do.
        for (i, rule) in saved.rules.iter().enumerate() {
            let mut hits: Vec<Instant> = rule
                .hits_unix_ms
                .iter()
                .filter_map(|&ms| to_instant(ms))
                .collect();
            hits.sort();
            limiter.server_only[i] = hits.into();
            limiter.known.extend(&rule.hits_unix_ms);
        }
        // Never longer than it had left when saved (the clock may have been
        // set back since), nor than the longest wait.
        let longest = saved
            .blocked_for_ms
            .map_or(LONGEST_WAIT, Duration::from_millis)
            .min(LONGEST_WAIT);
        limiter.blocked_until = saved
            .blocked_until_unix_ms
            .and_then(to_instant)
            .map(|b| b.min(now + longest))
            .filter(|b| *b > now);
        limiter.forget_old(now);
        limiter
    }

    /// Drops hits too old to count against any rule.
    fn forget_old(&mut self, now: Instant) {
        let longest = self
            .rules
            .iter()
            .map(|r| r.period + SAFETY_MARGIN)
            .max()
            .unwrap_or_default();
        while self
            .hits
            .front()
            .is_some_and(|h| now.saturating_duration_since(*h) >= longest)
        {
            self.hits.pop_front();
        }
        for (rule, extra) in self.rules.iter().zip(&mut self.server_only) {
            let window = rule.period + SAFETY_MARGIN;
            while extra
                .front()
                .is_some_and(|h| now.saturating_duration_since(*h) >= window)
            {
                extra.pop_front();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::advance;

    const MAX_WAIT: Duration = Duration::from_secs(10);

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn headers<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| (*v).to_owned())
        }
    }

    fn limits(rules: &str, state: &str) -> ServerLimits {
        let pairs = [
            ("X-Rate-Limit-Policy", "trade-search-request-limit"),
            ("X-Rate-Limit-Rules", "Ip"),
            ("X-Rate-Limit-Ip", rules),
            ("X-Rate-Limit-Ip-State", state),
        ];
        read_headers(headers(&pairs)).unwrap()
    }

    /// A request nobody waits for goes only while a whole price check would
    /// still fit after it.
    #[tokio::test(start_paused = true)]
    async fn a_request_nobody_waits_for_leaves_a_price_checks_room() {
        // 9 usable in 10 s: with 3 kept, 6 may be used.
        let mut l = Limiter::new(vec![]);
        l.update(&limits("10:10:60", "0:10:0"), Instant::now());
        for _ in 0..5 {
            l.reserve(Instant::now(), MAX_WAIT).unwrap();
        }
        assert_eq!(l.spare_wait(Instant::now(), 3), s(0));
        l.reserve(Instant::now(), MAX_WAIT).unwrap();
        // A price check still goes at once; this doesn't.
        assert_eq!(l.wait_needed(Instant::now()), s(0));
        assert_eq!(l.spare_wait(Instant::now(), 3), s(11));
        advance(s(11)).await;
        assert_eq!(l.spare_wait(Instant::now(), 3), s(0));

        // A rule too small to spare it all keeps half.
        let mut small = Limiter::new(vec![]);
        small.update(&limits("5:10:60", "0:10:0"), Instant::now());
        small.reserve(Instant::now(), MAX_WAIT).unwrap();
        assert_eq!(small.spare_wait(Instant::now(), 10), s(0));
        small.reserve(Instant::now(), MAX_WAIT).unwrap();
        assert_eq!(small.spare_wait(Instant::now(), 10), s(11));

        // Before the site's first answer: its turn, not never.
        let mut first = Limiter::default();
        assert_eq!(first.spare_wait(Instant::now(), 10), s(0));
        first.reserve(Instant::now(), MAX_WAIT).unwrap();
        assert_eq!(first.spare_wait(Instant::now(), 10), s(6));

        // A penalty is waited out.
        l.update(&limits("10:10:60", "11:10:60"), Instant::now());
        assert!(l.spare_wait(Instant::now(), 3) >= s(60));
    }

    #[test]
    fn headers_are_read_for_every_rule() {
        let pairs = [
            ("X-Rate-Limit-Policy", "trade-search-request-limit"),
            ("X-Rate-Limit-Rules", "Ip,Account"),
            ("X-Rate-Limit-Ip", "8:10:60,15:60:120"),
            ("X-Rate-Limit-Ip-State", "1:10:0,2:60:0"),
            ("X-Rate-Limit-Account", "3:5:60"),
        ];
        let l = read_headers(headers(&pairs)).unwrap();
        assert_eq!(l.policy.as_deref(), Some("trade-search-request-limit"));
        assert_eq!(l.rules.len(), 3);
        assert_eq!(
            l.rules[0].0,
            Rule {
                max_hits: 8,
                period: s(10),
                penalty: s(60)
            }
        );
        assert_eq!(
            l.rules[1].1,
            Some(RuleState {
                hits: 2,
                period: s(60),
                penalty_left: s(0)
            })
        );
        assert_eq!(l.rules[2].1, None, "no state header");
    }

    #[test]
    fn bad_or_missing_headers_read_as_nothing() {
        assert_eq!(read_headers(headers(&[])), None);
        assert_eq!(
            read_headers(headers(&[
                ("X-Rate-Limit-Rules", "Ip"),
                ("X-Rate-Limit-Ip", "8:ten:60")
            ])),
            None
        );
        assert_eq!(
            read_headers(headers(&[
                ("X-Rate-Limit-Rules", "Ip"),
                ("X-Rate-Limit-Ip", "8:10")
            ])),
            None
        );
        assert_eq!(parse_retry_after(" 42 "), Some(s(42)));
        assert_eq!(parse_retry_after("soon"), None);
    }

    #[test]
    fn one_garbled_rule_leaves_the_others() {
        let l = read_headers(headers(&[
            ("X-Rate-Limit-Rules", "Ip,Account"),
            ("X-Rate-Limit-Ip", "8:10:60"),
            ("X-Rate-Limit-Ip-State", "9:10:60"),
        ]))
        .unwrap();
        assert_eq!(l.rules.len(), 1, "Account has no header; Ip stays");
        let mut limiter = Limiter::default();
        let now = Instant::now();
        limiter.update(&l, now);
        assert_eq!(
            limiter.blocked_until(now),
            Some(now + s(60)),
            "its penalty too"
        );
    }

    #[test]
    fn a_huge_wait_is_capped_not_an_overflow() {
        assert_eq!(
            parse_retry_after("18446744073709551615"),
            Some(LONGEST_WAIT)
        );
        let mut l = Limiter::default();
        let now = Instant::now();
        l.block_for(Duration::MAX, now);
        assert_eq!(l.blocked_until(now), Some(now + LONGEST_WAIT));
        // A hit count far past the limit is the limit spent, not 4 billion hits.
        let huge = limits("8:10:0", "4000000000:10:0");
        l.update(&huge, now);
        assert!(l.server_only[0].len() <= 9);
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_request_goes_at_once_then_one_per_five_seconds() {
        let mut l = Limiter::default();
        assert_eq!(l.reserve(Instant::now(), MAX_WAIT), Ok(s(0)));
        assert_eq!(
            l.reserve(Instant::now(), MAX_WAIT),
            Ok(s(6)),
            "5 s + margin"
        );
        // a third would wait twice as long: still within 10 s? 12 > 10, refused.
        assert_eq!(
            l.reserve(Instant::now(), MAX_WAIT),
            Err(Limited {
                retry_in: s(12),
                penalty: false
            })
        );
        advance(s(6)).await;
        assert_eq!(l.wait_needed(Instant::now()), s(6));
    }

    #[tokio::test(start_paused = true)]
    async fn every_window_of_a_multi_window_rule_is_kept() {
        let mut l = Limiter::default();
        l.update(
            &limits("8:10:60,15:60:120", "0:10:0,0:60:0"),
            Instant::now(),
        );
        // 7 fit in the first 10 s window at once (8 less the spare one).
        for _ in 0..7 {
            assert_eq!(l.reserve(Instant::now(), MAX_WAIT), Ok(s(0)));
        }
        // The 8th waits for the 10 s window (+ margin) to pass.
        assert_eq!(l.wait_needed(Instant::now()), s(11));
        advance(s(11)).await;
        for _ in 0..7 {
            assert_eq!(l.reserve(Instant::now(), MAX_WAIT), Ok(s(0)));
        }
        // 14 sent within 60 s (15 less the spare one): now the 60 s window is
        // full, until the first hits age out.
        assert_eq!(
            l.wait_needed(Instant::now()),
            s(50),
            "61 s after the first 7, 11 s from start"
        );
        assert_eq!(
            l.reserve(Instant::now(), MAX_WAIT),
            Err(Limited {
                retry_in: s(50),
                penalty: false
            })
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_server_s_count_is_caught_up_with_never_down() {
        let mut l = Limiter::default();
        // Another program used 6 of 8 in the last 10 s: one more fits (one
        // is kept spare).
        l.update(&limits("8:10:60", "6:10:0"), Instant::now());
        assert_eq!(l.reserve(Instant::now(), MAX_WAIT), Ok(s(0)));
        assert_eq!(l.wait_needed(Instant::now()), s(11));
        // A response that counts fewer than we did changes nothing.
        l.update(&limits("8:10:60", "1:10:0"), Instant::now());
        assert_eq!(l.wait_needed(Instant::now()), s(11));
    }

    #[tokio::test(start_paused = true)]
    async fn a_long_window_s_count_does_not_fill_a_short_window() {
        // What the live search answered (December 2026): 1 hit in the last
        // 10 s, but 8 in the last 300 s.
        let rules = "5:10:60,15:60:300,30:300:1800,600:21600:3600";
        let mut l = Limiter::default();
        l.reserve(Instant::now(), MAX_WAIT).unwrap();
        l.update(
            &limits(rules, "1:10:0,1:60:0,8:300:0,8:21600:0"),
            Instant::now(),
        );
        // A second search (the retry without the lowest-tier mod) goes at once.
        assert_eq!(l.reserve(Instant::now(), MAX_WAIT), Ok(s(0)));
        assert_eq!(l.reserve(Instant::now(), MAX_WAIT), Ok(s(0)));
        assert_eq!(l.reserve(Instant::now(), MAX_WAIT), Ok(s(0)));
        // The 10 s window is full now (4 of ours: 5 less the spare one).
        assert_eq!(l.wait_needed(Instant::now()), s(11));

        // The 300 s window still counts the server's extra hits: 8 + 3 more
        // of ours = 11; 16 more fit before 27 (30 less three spare).
        let mut l = Limiter::default();
        l.update(
            &limits(rules, "0:10:0,0:60:0,26:300:0,26:21600:0"),
            Instant::now(),
        );
        assert_eq!(l.reserve(Instant::now(), MAX_WAIT), Ok(s(0)));
        assert_eq!(
            l.reserve(Instant::now(), MAX_WAIT),
            Err(Limited {
                retry_in: s(301),
                penalty: false
            }),
            "27 of 30 in the 300 s window: three kept spare"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_active_penalty_blocks_until_it_ends() {
        let mut l = Limiter::default();
        l.update(&limits("8:10:60", "9:10:60"), Instant::now());
        assert_eq!(
            l.reserve(Instant::now(), MAX_WAIT),
            Err(Limited {
                retry_in: s(60),
                penalty: true
            })
        );
        advance(s(59)).await;
        assert_eq!(l.wait_needed(Instant::now()), s(1));
        advance(s(1)).await;
        assert_eq!(l.reserve(Instant::now(), MAX_WAIT), Ok(s(0)));
    }

    #[tokio::test(start_paused = true)]
    async fn a_429_blocks_for_retry_after() {
        let mut l = Limiter::default();
        l.update(&limits("8:10:60", "0:10:0"), Instant::now());
        l.block_for(s(30), Instant::now());
        assert_eq!(
            l.reserve(Instant::now(), MAX_WAIT),
            Err(Limited {
                retry_in: s(30),
                penalty: true
            })
        );
        assert!(l.blocked_until(Instant::now()).is_some());
        advance(s(30)).await;
        assert_eq!(l.blocked_until(Instant::now()), None);
        assert_eq!(l.reserve(Instant::now(), MAX_WAIT), Ok(s(0)));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_reservation_reserves_nothing() {
        let mut l = Limiter::default();
        l.reserve(Instant::now(), MAX_WAIT).unwrap();
        l.reserve(Instant::now(), MAX_WAIT).unwrap();
        for _ in 0..5 {
            assert!(l.reserve(Instant::now(), MAX_WAIT).is_err());
        }
        advance(s(6)).await;
        assert_eq!(
            l.wait_needed(Instant::now()),
            s(6),
            "only the two reserved count"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_restored_limiter_remembers_hits_and_penalties() {
        let wall = SystemTime::UNIX_EPOCH + s(1_800_000_000);
        let mut l = Limiter::default();
        l.update(
            &limits("4:10:60,6:300:600", "0:10:0,0:300:0"),
            Instant::now(),
        );
        for _ in 0..3 {
            l.reserve(Instant::now(), MAX_WAIT).unwrap();
        }
        let saved = l.snapshot(Instant::now(), wall);
        let text = serde_json::to_string(&saved).unwrap();
        let saved: Snapshot = serde_json::from_str(&text).unwrap();

        // Another program, 4 s later.
        advance(s(4)).await;
        let later = wall + s(4);
        let mut next = Limiter::restore(&saved, Instant::now(), later);
        assert_eq!(next.rules(), l.rules());
        assert_eq!(
            next.wait_needed(Instant::now()),
            s(7),
            "the 10 s window is still full: 10 s + margin - 4 s"
        );
        advance(s(7)).await;
        next.reserve(Instant::now(), MAX_WAIT).unwrap();
        next.reserve(Instant::now(), MAX_WAIT).unwrap();
        assert!(
            next.reserve(Instant::now(), MAX_WAIT).is_err(),
            "5 in the 300 s window (6 less the spare one)"
        );

        // A 429's penalty outlives the program that got it.
        l.block_for(s(600), Instant::now());
        let saved = l.snapshot(Instant::now(), later + s(7));
        let restored = Limiter::restore(&saved, Instant::now(), later + s(7) + s(100));
        assert_eq!(
            restored.wait_needed(Instant::now()),
            s(500),
            "600 s penalty, 100 s later"
        );
        // An hour on, nothing is left.
        let restored = Limiter::restore(&saved, Instant::now(), later + s(3600));
        assert_eq!(restored.wait_needed(Instant::now()), s(0));
    }

    /// A saved penalty is never restored longer than it had left, whatever
    /// the clock did meanwhile (set back an hour), nor than the longest
    /// wait. Fifth audit, finding 16.
    #[tokio::test(start_paused = true)]
    async fn a_restored_penalty_is_no_longer_than_it_had_left() {
        let wall = SystemTime::UNIX_EPOCH + s(1_800_000_000);
        let mut l = Limiter::default();
        l.block_for(s(60), Instant::now());
        let saved = l.snapshot(Instant::now(), wall);
        let saved: Snapshot =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        // The clock set back an hour before the next run.
        let restored = Limiter::restore(&saved, Instant::now(), wall - s(3600));
        assert_eq!(restored.wait_needed(Instant::now()), s(60));
        // An older file without the length: at most the longest wait.
        let old = Snapshot {
            rules: Vec::new(),
            blocked_until_unix_ms: Some(u64::MAX / 2),
            blocked_for_ms: None,
        };
        let restored = Limiter::restore(&old, Instant::now(), wall);
        assert_eq!(restored.wait_needed(Instant::now()), LONGEST_WAIT);
    }

    /// Two slow answers move their hits later ([`Limiter::settle`]): a
    /// third request reserved before they came would make three in a window
    /// for two if sent at its time, so its turn checks again. Fifth audit,
    /// suspected list (a waiting request isn't checked for room again).
    #[tokio::test(start_paused = true)]
    async fn a_waiting_request_is_checked_again_when_its_turn_comes() {
        let mut l = Limiter::exact(vec![Rule {
            max_hits: 2,
            period: s(10),
            penalty: Duration::ZERO,
        }]);
        let t0 = Instant::now();
        assert_eq!(l.reserve(t0, s(20)), Ok(s(0)));
        assert_eq!(l.reserve(t0, s(20)), Ok(s(0)));
        let third = l.reserve(t0, s(20)).unwrap();
        assert_eq!(third, s(11));
        // Both first answers were slow: 5 s and 6 s.
        l.settle(t0, t0 + s(5));
        l.settle(t0, t0 + s(6));
        let due = t0 + third;
        assert!(
            !l.has_room_at_without(due, due),
            "sent at its time: three in a window"
        );
        // Its turn: 11 s more from the first slow answer (5 s + 11 s).
        assert_eq!(l.recheck(due, due, s(20)), Ok(s(5)));
        assert_eq!(l.recheck(due + s(5), due + s(5), s(20)), Ok(s(0)));
    }

    /// Audit (2026-12-18), rule 4: a rule allowing no hits (a garbled
    /// `0:10:60`) left no time with room, and the wait fell back to none at
    /// all: it allowed everything instead of nothing.
    #[tokio::test(start_paused = true)]
    async fn a_rule_of_no_hits_allows_nothing() {
        let mut l = Limiter::default();
        l.update(&limits("0:10:60", "0:10:0"), Instant::now());
        assert!(l.wait_needed(Instant::now()) > MAX_WAIT);
        assert!(l.reserve(Instant::now(), MAX_WAIT).is_err());
    }

    /// Audit (2026-12-18), rule 6: on Windows an `Instant` can't be earlier
    /// than the boot, so a kept hit from before it was dropped on restore
    /// and poe.ninja's hourly budget started empty after a reboot. A hit
    /// that far back is counted from as far back as can be told instead
    /// (later than it was: it counts a little longer, never less).
    #[test]
    fn a_hit_from_before_the_boot_still_counts() {
        let now = std::time::Instant::now();
        let uptime = Duration::from_secs(600);
        // A clock that can't go back further than 10 minutes.
        let back = |d: Duration| (d <= uptime).then(|| now - d);
        let wall = Duration::from_secs(1_000_000);
        // A hit 30 minutes ago.
        let ms = (wall - Duration::from_secs(1800)).as_millis() as u64;
        let at = to_instant_with(ms, wall, back, |d| now.checked_add(d)).unwrap();
        assert!(at <= now);
        assert!(now - at <= uptime);
        // A later hit is as it was.
        let ms = (wall - Duration::from_secs(60)).as_millis() as u64;
        let at = to_instant_with(ms, wall, back, |d| now.checked_add(d)).unwrap();
        assert_eq!(now - at, Duration::from_secs(60));
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_answer_counts_from_when_it_came() {
        let mut l = Limiter::default();
        l.update(&limits("2:10:60", "0:10:0"), Instant::now());
        let sent = Instant::now();
        assert_eq!(l.reserve(sent, MAX_WAIT), Ok(s(0)));
        // The answer takes 3 s: the server may have counted the request as
        // late as that, so its window is taken from then.
        advance(s(3)).await;
        l.settle(sent, Instant::now());
        assert_eq!(l.reserve(Instant::now(), MAX_WAIT), Ok(s(0)));
        assert_eq!(
            l.wait_needed(Instant::now()),
            s(11),
            "10 s + margin from the answer, not 8 s from the reservation"
        );
        // A time no hit was reserved for changes nothing.
        l.settle(sent + s(1), Instant::now() + s(5));
        assert_eq!(l.wait_needed(Instant::now()), s(11));
    }

    #[test]
    fn a_tenth_of_each_rule_is_kept_spare() {
        let usable = |max_hits| {
            Rule {
                max_hits,
                period: s(10),
                penalty: s(60),
            }
            .usable_hits()
        };
        // The trade site's own rules (December 2026).
        assert_eq!(usable(5), 4);
        assert_eq!(usable(15), 14);
        assert_eq!(usable(30), 27);
        assert_eq!(usable(50), 45);
        assert_eq!(usable(600), 540);
        // One or two hits are kept as they are (one a 5 s, before any answer).
        assert_eq!(usable(1), 1);
        assert_eq!(usable(2), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_penalty_is_told_from_pacing() {
        let mut l = Limiter::default();
        l.update(&limits("5:10:60", "4:10:0"), Instant::now());
        // 4 of 5 used, the fifth kept spare: pacing, not a penalty.
        assert_eq!(
            l.reserve(Instant::now(), MAX_WAIT),
            Err(Limited {
                retry_in: s(11),
                penalty: false
            })
        );
        l.block_for(s(600), Instant::now());
        assert_eq!(
            l.reserve(Instant::now(), MAX_WAIT),
            Err(Limited {
                retry_in: s(600),
                penalty: true
            })
        );
    }

    #[tokio::test(start_paused = true)]
    async fn old_hits_are_forgotten() {
        let mut l = Limiter::default();
        l.update(&limits("2:10:60", "0:10:0"), Instant::now());
        l.reserve(Instant::now(), MAX_WAIT).unwrap();
        l.reserve(Instant::now(), MAX_WAIT).unwrap();
        advance(s(3600)).await;
        l.update(&limits("2:10:60", "0:10:0"), Instant::now());
        assert!(l.hits.is_empty());
    }

    /// What this limiter kept on disk, read back (by itself or after
    /// another program rewrote it), counts once; another program's hits
    /// count, once however often they are read.
    #[tokio::test(start_paused = true)]
    async fn merging_counts_each_hit_once() {
        let rule = Rule {
            max_hits: 30,
            period: s(3600),
            penalty: s(0),
        };
        let wall = SystemTime::now();
        let hits = |l: &Limiter| l.snapshot(Instant::now(), wall).rules[0].hits_unix_ms.len();
        let mut ours = Limiter::exact(vec![rule]);
        let mut theirs = Limiter::exact(vec![rule]);
        let start = Instant::now();
        let reserved = start + ours.reserve(start, s(0)).unwrap();
        let kept = ours.snapshot_kept(start, wall);
        // Answered a second later: the hit moves; the disk still has it
        // where it was reserved.
        advance(s(1)).await;
        ours.settle(reserved, Instant::now());
        let wall = wall + s(1);
        ours.merge(&kept, Instant::now(), wall);
        assert_eq!(hits(&ours), 1, "its own hit, settled since, counted twice");
        // The other program reads it, sends one of its own, and keeps both.
        theirs.merge(&kept, Instant::now(), wall);
        theirs.reserve(Instant::now(), s(0)).unwrap();
        let both = theirs.snapshot_kept(Instant::now(), wall);
        ours.merge(&both, Instant::now(), wall);
        assert_eq!(hits(&ours), 2);
        ours.merge(&both, Instant::now(), wall);
        assert_eq!(hits(&ours), 2, "read twice, counted twice");
        // A hit reserved, kept, then given back isn't taken back from disk.
        let at = Instant::now() + ours.reserve(Instant::now(), s(0)).unwrap();
        let kept = ours.snapshot_kept(Instant::now(), wall);
        ours.cancel(at);
        ours.merge(&kept, Instant::now(), wall);
        assert_eq!(hits(&ours), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_merged_block_ending_later_is_taken() {
        let now = Instant::now();
        let wall = SystemTime::now();
        let mut ours = Limiter::default();
        ours.block_for(s(10), now);
        let mut theirs = Limiter::default();
        theirs.block_for(s(600), now);
        // Kept to the millisecond.
        let about = |l: &Limiter, d: Duration| {
            let until = l.blocked_until(now).unwrap();
            until.max(now + d) - until.min(now + d) <= Duration::from_millis(1)
        };
        ours.merge(&theirs.snapshot(now, wall), now, wall);
        assert!(about(&ours, s(600)), "{:?}", ours.blocked_until(now));
        let mut shorter = Limiter::default();
        shorter.block_for(s(5), now);
        ours.merge(&shorter.snapshot(now, wall), now, wall);
        assert!(about(&ours, s(600)), "{:?}", ours.blocked_until(now));
    }
}
