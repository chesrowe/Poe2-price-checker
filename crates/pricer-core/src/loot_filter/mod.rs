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
//! What changed from MrW's, and why:
//! - Its currency and unique prices come from MrW's own servers (poe.ninja,
//!   poe2scout and the Currency Exchange's trades, merged there). Ours come
//!   from poe.ninja, which the app already reads for its price checks and
//!   the Market.
//! - Its "exceptional base" scan (extra sockets, 21%+ quality) searches the
//!   trade site around the clock, which would spend the quota price checks
//!   need (rule 4). Ches chose (2026-12-19) to read the scan MrW's servers
//!   publish instead, with our own scan, once a week at one search a
//!   minute, as the backup (`exceptional.rs`).
//! - It types `/reloaditemfilter` into the game's chat after a loading
//!   screen: ported as it is, Ches's choice (2026-12-19), the one exception
//!   to rule 1 (`reload.rs`).
//! - Its colour themes, sound picker, Alt+H "hide this" list and editable
//!   Exotic group: later work. The rules here use MrW's built-in looks.
//!
//! Everything here is pure: the app downloads NeverSink's file and
//! poe.ninja's answers, and writes the result to the game's filter folder.

pub mod check;
pub mod class_gear;
pub mod exceptional;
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
    // NeverSink's file is read with LF line ends: a copy with CRLF (a git
    // checkout with autocrlf, an editor on Windows) would hide its first
    // section's header from `inject`, and our block would land above his
    // header. The game reads either; the written file is LF throughout.
    let base = &base.replace("\r\n", "\n");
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
    let (y, m, d, secs) = civil(at);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        secs / 3600,
        secs % 3600 / 60
    )
}

/// `at` as RFC 3339 in UTC ("2026-12-19T12:00:00Z"), the form MrW's scan
/// files use (`exceptional::Price::scanned_at`).
pub fn rfc3339(at: std::time::SystemTime) -> String {
    let (y, m, d, secs) = civil(at);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

/// The UTC date of `at` and the seconds into that day.
fn civil(at: std::time::SystemTime) -> (i64, i64, i64, u64) {
    let secs = at
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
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
    (year, month, day, secs % 86_400)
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
