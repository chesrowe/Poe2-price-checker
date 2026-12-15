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
    /// Its notes, in Markdown (`scripts/release_notes.py` writes them).
    #[serde(default)]
    pub body: Option<String>,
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

/// What one release changed, as a user would care: the bullets under its
/// notes' "What's changed" heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notes {
    /// Its tag (`v0.1.16`).
    pub version: String,
    /// One entry per bullet, in plain text.
    pub items: Vec<String>,
}

/// The entries under `body`'s "What's changed" heading (any level, any
/// case, with or without the apostrophe), up to the next heading of its
/// level or higher: one per bullet, its wrapped lines joined, Markdown's
/// emphasis, code marks and links taken out. A section saying there's
/// nothing a user would notice gives none.
pub fn whats_changed(body: &str) -> Vec<String> {
    let mut level = None;
    let mut items: Vec<String> = Vec::new();
    // Whether the last line continues the item before it.
    let mut open = false;
    for line in body.lines() {
        let trimmed = line.trim();
        let heading = trimmed.chars().take_while(|&c| c == '#').count();
        let is_heading =
            (1..=6).contains(&heading) && trimmed[heading..].starts_with(char::is_whitespace);
        match level {
            None => {
                if is_heading && is_whats_changed(&trimmed[heading..]) {
                    level = Some(heading);
                }
                continue;
            }
            Some(l) if is_heading && heading <= l => break,
            Some(_) => {}
        }
        // A deeper heading (`### Crafting`) only groups the bullets.
        if is_heading || trimmed.is_empty() || trimmed.starts_with("<!--") {
            open = false;
            continue;
        }
        let bullet = ["- ", "* ", "+ "]
            .iter()
            .find_map(|b| trimmed.strip_prefix(b));
        match bullet {
            Some(text) => items.push(plain(text)),
            None if open => {
                let last = items.last_mut().expect("an open item");
                last.push(' ');
                last.push_str(&plain(trimmed));
            }
            None => items.push(plain(trimmed)),
        }
        open = true;
    }
    items.retain(|i| !i.is_empty() && !says_nothing(i));
    items
}

fn is_whats_changed(heading: &str) -> bool {
    let words: String = heading
        .trim()
        .trim_end_matches('#')
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect();
    let words: Vec<&str> = words.split_whitespace().collect();
    matches!(words.as_slice(), [w, c] if w.eq_ignore_ascii_case("whats") && c.eq_ignore_ascii_case("changed"))
}

/// Whether an entry only says nothing changed ("None", or the notes'
/// "Nothing you'd notice: ...").
fn says_nothing(item: &str) -> bool {
    let lower = item.to_lowercase();
    let word = lower.trim_end_matches(['.', '!']).trim();
    matches!(word, "none" | "nothing" | "n/a" | "na") || lower.starts_with("nothing you")
}

/// Markdown's marks taken out of a line: `**`, `__`, backticks, and links
/// (`[text](url)` is `text`).
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('[') {
        let after = &rest[start + 1..];
        let link = after.find(']').and_then(|close| {
            let target = after[close + 1..].strip_prefix('(')?;
            target.find(')').map(|end| (close, close + 2 + end))
        });
        match link {
            Some((close, end)) => {
                out.push_str(&rest[..start]);
                out.push_str(&after[..close]);
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[..=start]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "")
        .replace("__", "")
        .replace('`', "")
        .trim()
        .to_owned()
}

/// The most releases [`notes_since`] gives: older ones are on GitHub.
pub const MOST_NOTES: usize = 5;

/// The notes of the releases an update brought, newest first (at most
/// [`MOST_NOTES`]): those newer
/// than `from` and not newer than `to` (the running version). Without
/// `from` (the version updated from isn't known), only `to`'s own. A
/// release with nothing for a user is left out.
pub fn notes_since(releases: &[Release], from: Option<&str>, to: &str) -> Vec<Notes> {
    let mut picked: Vec<&Release> = releases
        .iter()
        .filter(|r| !is_newer(&r.tag_name, to))
        .filter(|r| match from {
            Some(from) => is_newer(&r.tag_name, from),
            None => !is_newer(to, &r.tag_name),
        })
        .collect();
    picked.sort_by(|a, b| {
        if is_newer(&a.tag_name, &b.tag_name) {
            std::cmp::Ordering::Less
        } else if is_newer(&b.tag_name, &a.tag_name) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    picked
        .into_iter()
        .map(|r| Notes {
            version: r.tag_name.trim().to_owned(),
            items: whats_changed(r.body.as_deref().unwrap_or_default()),
        })
        .filter(|n| !n.items.is_empty())
        .take(MOST_NOTES)
        .collect()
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

    fn release(tag: &str, body: &str) -> Release {
        Release {
            tag_name: tag.into(),
            html_url: format!("https://example.com/{tag}"),
            assets: Vec::new(),
            body: Some(body.into()),
        }
    }

    #[test]
    fn whats_changed_is_the_bullets_under_its_heading() {
        let body = "## What's changed\n\n\
            - The **crafting simulator** shows `PoB`'s numbers.\n\
            - A long one\n  that wraps onto a second line.\n\
            * See [the wiki](https://example.com) for more.\n\n\
            ## Technical changes\n\n\
            - Crafting simulator: PoB (#22)\n";
        assert_eq!(
            whats_changed(body),
            [
                "The crafting simulator shows PoB's numbers.",
                "A long one that wraps onto a second line.",
                "See the wiki for more.",
            ]
        );
    }

    #[test]
    fn a_release_with_nothing_for_users_has_no_entries() {
        let generated = "## What's changed\n\nNothing you'd notice: only behind-the-scenes changes.\n\n## Technical changes\n\n- Version bump only.\n";
        assert!(whats_changed(generated).is_empty());
        assert!(whats_changed("### whats changed\n\n- None\n").is_empty());
        assert!(whats_changed("- A bullet, but no heading\n").is_empty());
        assert!(whats_changed("").is_empty());
    }

    #[test]
    fn a_deeper_heading_stays_in_the_section() {
        let body = "# What’s Changed\n\n### Crafting\n\n- Omens.\n\n# Technical changes\n- x\n";
        assert_eq!(whats_changed(body), ["Omens."]);
    }

    #[test]
    fn plain_keeps_brackets_that_arent_links() {
        assert_eq!(plain("[Tier: 1] and [a](b) c"), "[Tier: 1] and a c");
        assert_eq!(plain("x [y"), "x [y");
    }

    #[test]
    fn an_update_shows_every_release_it_brought_newest_first() {
        let releases = [
            release("v0.1.17", "## What's changed\n- Seventeen.\n"),
            release("v0.1.14", "## What's changed\n- Fourteen.\n"),
            release("v0.1.16", "## What's changed\n- Sixteen.\n"),
            release("v0.1.15", "## What's changed\nNothing you'd notice.\n"),
            release("v0.1.13", "## What's changed\n- Thirteen.\n"),
        ];
        let notes = notes_since(&releases, Some("0.1.13"), "0.1.16");
        let versions: Vec<&str> = notes.iter().map(|n| n.version.as_str()).collect();
        assert_eq!(
            versions,
            ["v0.1.16", "v0.1.14"],
            "not 0.1.17 (newer than running), nor 0.1.15 (nothing to say), nor 0.1.13 (had it)"
        );
        assert_eq!(notes[0].items, ["Sixteen."]);

        let only = notes_since(&releases, None, "0.1.16");
        assert_eq!(only.len(), 1, "without where it came from: only its own");
        assert_eq!(only[0].version, "v0.1.16");
        assert!(notes_since(&releases, None, "0.2.0").is_empty());

        let many: Vec<Release> = (1..=9)
            .map(|n| release(&format!("v0.2.{n}"), "## What's changed\n- Something.\n"))
            .collect();
        let shown = notes_since(&many, Some("0.1.0"), "0.2.9");
        assert_eq!(shown.len(), MOST_NOTES, "a long gap shows the newest few");
        assert_eq!(shown[0].version, "v0.2.9");
    }
}
