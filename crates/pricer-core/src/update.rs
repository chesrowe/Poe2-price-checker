//! The update check: whether a release's tag (`v0.2.0`) is newer than the
//! running version, and which of its files is the program to install.
//! Pure: no I/O.

use serde::Deserialize;

/// A GitHub release, as its API describes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Release {
    pub tag_name: String,
    /// The release's page.
    pub html_url: String,
    /// The files published with it.
    #[serde(default)]
    pub assets: Vec<Asset>,
}

/// A file published with a release.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    /// In bytes.
    pub size: u64,
    /// GitHub's checksum of the file, `sha256:<hex>`.
    #[serde(default)]
    pub digest: Option<String>,
}

impl Asset {
    /// The file's SHA-256 from its digest, as 64 lowercase hex digits;
    /// `None` without one, or with another kind.
    pub fn sha256(&self) -> Option<String> {
        let hex = self.digest.as_deref()?.trim().strip_prefix("sha256:")?;
        (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hex.to_ascii_lowercase())
    }
}

/// The ending of the program's own file among a release's assets (beside
/// the zip): `poe2-pricer-<version>-windows-x64.exe`.
pub const EXE_SUFFIX: &str = "-windows-x64.exe";

/// The program a release publishes for the updater: its Windows exe, with
/// a checksum to check the download against. `None` for a release without
/// one (those before the updater only had the zip).
pub fn exe_asset(release: &Release) -> Option<&Asset> {
    release
        .assets
        .iter()
        .find(|a| a.name.ends_with(EXE_SUFFIX) && a.sha256().is_some())
}

/// A version's numbers: `v1.2.3` and `1.2.3-beta` are `[1, 2, 3]`.
fn numbers(version: &str) -> Option<Vec<u64>> {
    let core = version.trim().trim_start_matches(['v', 'V']);
    let core = core.split(['-', '+']).next()?;
    core.split('.').map(|n| n.parse().ok()).collect()
}

/// Whether a version is a pre-release (`0.2.0-beta`; build metadata after
/// `+` isn't one).
fn pre_release(version: &str) -> bool {
    version.split('+').next().is_some_and(|v| v.contains('-'))
}

/// Whether `tag` names a newer version than `current`; `false` when either
/// can't be read. Of the same numbers, the final release is newer than its
/// pre-release.
pub fn is_newer(tag: &str, current: &str) -> bool {
    match (numbers(tag), numbers(current)) {
        (Some(mut a), Some(mut b)) => {
            let len = a.len().max(b.len());
            a.resize(len, 0);
            b.resize(len, 0);
            a > b || (a == b && pre_release(current) && !pre_release(tag))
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
        assert!(
            is_newer("v0.1.0", "0.1.0-beta"),
            "the final over its pre-release"
        );
        assert!(
            !is_newer("v0.1.0-rc2", "0.1.0-rc1"),
            "pre-releases aren't ranked"
        );
        assert!(!is_newer("nightly", "0.1.0"));
    }

    fn asset(name: &str, digest: Option<&str>) -> Asset {
        Asset {
            name: name.into(),
            browser_download_url: format!("https://example.com/{name}"),
            size: 10,
            digest: digest.map(Into::into),
        }
    }

    const HEX: &str = "74441dd2b19175b4e270d1b9ac7034146e9cc96e38d2ef79adb991fa0374eef4";

    #[test]
    fn the_exe_with_a_checksum_is_the_one_installed() {
        let mut release: Release =
            serde_json::from_str(r#"{"tag_name": "v0.1.3", "html_url": "https://example.com/r"}"#)
                .unwrap();
        assert!(release.assets.is_empty(), "a release read without assets");
        assert_eq!(exe_asset(&release), None);
        release.assets = vec![
            asset(
                "poe2-pricer-0.2.0-windows-x64.zip",
                Some(&format!("sha256:{HEX}")),
            ),
            asset("poe2-pricer-0.2.0-windows-x64.exe", None),
        ];
        assert_eq!(exe_asset(&release), None, "no checksum, no install");
        release.assets.push(asset(
            "poe2-pricer-0.2.0-windows-x64.exe",
            Some(&format!("sha256:{}", HEX.to_uppercase())),
        ));
        let exe = exe_asset(&release).unwrap();
        assert_eq!(exe.sha256().as_deref(), Some(HEX));
    }

    #[test]
    fn only_a_whole_sha256_digest_is_read() {
        assert_eq!(asset("a", Some("sha256:abc")).sha256(), None);
        assert_eq!(asset("a", Some(&format!("sha512:{HEX}"))).sha256(), None);
        assert_eq!(
            asset("a", Some(&format!("sha256:{}", HEX.replace('7', "g")))).sha256(),
            None
        );
        assert_eq!(asset("a", None).sha256(), None);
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
