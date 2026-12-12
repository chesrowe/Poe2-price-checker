//! The update check: whether a release's tag (`v0.2.0`) is newer than the
//! running version. Pure: no I/O.

use serde::Deserialize;

/// A GitHub release, as its API describes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Release {
    pub tag_name: String,
    /// The release's page.
    pub html_url: String,
}

/// A version's numbers: `v1.2.3` and `1.2.3-beta` are `[1, 2, 3]`.
fn numbers(version: &str) -> Option<Vec<u64>> {
    let core = version.trim().trim_start_matches(['v', 'V']);
    let core = core.split(['-', '+']).next()?;
    core.split('.').map(|n| n.parse().ok()).collect()
}

/// Whether `tag` names a newer version than `current`; `false` when either
/// can't be read.
pub fn is_newer(tag: &str, current: &str) -> bool {
    match (numbers(tag), numbers(current)) {
        (Some(mut a), Some(mut b)) => {
            let len = a.len().max(b.len());
            a.resize(len, 0);
            b.resize(len, 0);
            a > b
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_their_numbers() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("v0.10.0", "0.9.9"), "numbers, not text");
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.1.0-beta", "0.1.0"));
        assert!(!is_newer("nightly", "0.1.0"));
    }

    #[test]
    fn tags_in_other_forms_still_compare() {
        assert!(is_newer("V0.2.0", "0.1.0"), "a capital V");
        assert!(is_newer(" v0.1.1 ", "0.1.0"), "spaces");
        assert!(!is_newer("v0.1", "0.1.0"), "0.1 is 0.1.0");
        assert!(is_newer("v0.1.0.1", "0.1.0"), "a fourth number");
        assert!(!is_newer("v0.2.0+build.5", "0.2.0"), "build metadata");
        assert!(!is_newer("", "0.1.0"));
        assert!(!is_newer("v1.x", "0.1.0"), "not a number");
        assert!(!is_newer("v0.2.0", "not-a-version"));
    }
}
