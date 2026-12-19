//! The loot filter: NeverSink's filter for PoE2 with price rules of ours
//! written on top, from poe.ninja's prices, so that drops worth more than
//! the player's threshold stand out and cheap ones are hidden or dimmed.
//!
//! Ported from MrW Overlay (github.com/kadircelebi/mrw-overlay-poe2, MIT,
//! Copyright (c) 2026 kadircelebi): its `internal/filter` (the rules and
//! their order, the styles, the self-check) and `internal/neversink` (what
//! is read from NeverSink's file). NeverSink's filter
//! (github.com/NeverSinkDev/NeverSink-Filter-for-PoE2) is MIT too,
//! Copyright (c) 2026 NeverSink; the app downloads it, it is not in the
//! repository (bar a recorded copy among the test fixtures).
//!
//! What was left out of MrW's, and why:
//! - Its prices come from MrW's own servers (poe.ninja, poe2scout and the
//!   Currency Exchange's trades, merged there). Ours come from poe.ninja,
//!   which the app already reads for its price checks and the Market.
//! - Its "exceptional base" scan (extra sockets, 21%+ quality) searches the
//!   trade site around the clock. That spends the trade quota the price
//!   checks need (CLAUDE.md rule 4), so it isn't ported; NeverSink's own
//!   exceptional tiers still show those items.
//! - It types `/reloaditemfilter` into the game's chat by itself after a
//!   loading screen. That is input the player didn't press (rule 1), so the
//!   app only writes the file; how the game picks it up is the player's.
//! - Its colour themes, sound picker, Alt+H "hide this" list and editable
//!   Exotic group: later work. The rules here use MrW's built-in looks.
//!
//! Everything here is pure: the app downloads NeverSink's file and
//! poe.ninja's answers, and writes the result to the game's filter folder.

pub mod check;
pub mod neversink;
pub mod prices;
pub mod reload;
pub mod rules;
pub mod settings;
pub mod styles;

pub use prices::Prices;
pub use rules::{Stats, generate};
pub use settings::Settings;

/// Builds the whole filter: our rules from `settings` and `prices`, checked
/// against what NeverSink's `base` (its file's text) names, then put in
/// ahead of NeverSink's first section. `written_at` is the time to name in
/// the header (the caller's clock: this crate reads none).
///
/// Returns the file's text and what the rules did.
pub fn build(
    settings: &Settings,
    prices: &Prices,
    base: &str,
    written_at: &str,
) -> (String, Stats) {
    let known = neversink::Known::read(base);
    let (block, mut stats) = rules::generate(settings, prices, &known, written_at);
    let (block, found) = check::self_check(&block, &known);
    stats.unknown_names = found.unknown;
    stats.dropped_rules = found.dropped;
    (neversink::inject(base, &block), stats)
}

/// `at` as "2026-12-19 12:00 UTC", for the filter's header and the window.
/// (UTC: this crate reads no time zone; the header is for the curious.)
pub fn utc_text(at: std::time::SystemTime) -> String {
    let secs = at
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rest = secs % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rest / 3600,
        rest % 3600 / 60
    )
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn times_are_written_in_utc() {
        assert_eq!(super::utc_text(UNIX_EPOCH), "1970-01-01 00:00 UTC");
        // 2026-12-19 12:49:45 UTC.
        let at = UNIX_EPOCH + Duration::from_secs(1_797_684_585);
        assert_eq!(super::utc_text(at), "2026-12-19 12:49 UTC");
        // A leap day.
        let leap = UNIX_EPOCH + Duration::from_secs(1_709_208_000);
        assert_eq!(super::utc_text(leap), "2024-02-29 12:00 UTC");
    }
}
