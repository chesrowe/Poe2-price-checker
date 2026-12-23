//! The app's own copy of Path of Building: which of PoB's files it keeps,
//! read from PoB's `manifest.xml` (the list PoB's own updater works from:
//! every file, its part and its SHA-1), and what an update must fetch.
//!
//! A copy is laid out as an installed PoB is: the program's files (the
//! repository's `src/`) at its root, PoB's Lua libraries under `lua/`.
//! Kept: the program and its data, the newest passive tree (and the
//! timeless jewels' data); left out: the Windows runtime (the app has its
//! own LuaJIT), SimpleGraphic's fonts and older trees.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use quick_xml::Reader;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};

/// PoB for PoE2's repository.
pub const REPO: &str = "PathOfBuildingCommunity/PathOfBuilding-PoE2";
/// Where its files are fetched from: `<RAW>/<tag>/<path>`.
pub const RAW: &str = "https://raw.githubusercontent.com";
/// The branch PoB's releases are made from: its manifest names the
/// newest released version.
pub const RELEASED_BRANCH: &str = "master";
/// The PoB version this release of the app was made and tested with. The
/// newest one is taken first; this is what an app with no copy at all
/// falls back on when the newest fails its checks, since there is then no
/// older copy to stay on and nobody is expected to have PoB installed.
/// Raise it when a newer PoB has passed the PoB tests.
pub const KNOWN_GOOD: &str = "0.27.0";

/// One file of PoB's manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFile {
    /// Its name within its part (`Modules/Calcs.lua`, `lua/dkjson.lua`).
    pub name: String,
    /// `default`, `program`, `tree` or `runtime`.
    pub part: String,
    /// The platform a runtime file is for (`win32`), if any.
    #[serde(default)]
    pub runtime: Option<String>,
    pub sha1: String,
}

/// PoB's `manifest.xml`, read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// `0.26.0`.
    pub version: String,
    pub files: Vec<ManifestFile>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ManifestError {
    #[error("PoB's manifest isn't XML: {0}")]
    Xml(String),
    #[error("PoB's manifest names no version")]
    NoVersion,
    #[error("PoB's manifest lists no files")]
    NoFiles,
    #[error("PoB's manifest has an unsafe file name: {0}")]
    BadName(String),
    #[error("PoB's manifest has a version that can't name a folder: {0:?}")]
    BadVersion(String),
}

/// Reads PoB's `manifest.xml`.
pub fn parse(xml: &str) -> Result<Manifest, ManifestError> {
    let mut reader = Reader::from_str(xml);
    let mut version = None;
    let mut files = Vec::new();
    loop {
        let event = reader
            .read_event()
            .map_err(|e| ManifestError::Xml(e.to_string()))?;
        let e = match &event {
            Event::Start(e) | Event::Empty(e) => e,
            Event::Eof => break,
            _ => continue,
        };
        let mut attrs: BTreeMap<String, String> = BTreeMap::new();
        for a in e.attributes() {
            let a = a.map_err(|e| ManifestError::Xml(e.to_string()))?;
            let value = a
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map_err(|e| ManifestError::Xml(e.to_string()))?;
            attrs.insert(
                String::from_utf8_lossy(a.key.as_ref()).into_owned(),
                value.into_owned(),
            );
        }
        match e.name().as_ref() {
            b"Version" => version = attrs.remove("number"),
            b"File" => {
                let (Some(name), Some(part), Some(sha1)) = (
                    attrs.remove("name"),
                    attrs.remove("part"),
                    attrs.remove("sha1"),
                ) else {
                    continue;
                };
                if !safe_name(&name) {
                    return Err(ManifestError::BadName(name));
                }
                files.push(ManifestFile {
                    name,
                    part,
                    runtime: attrs.remove("runtime").or_else(|| attrs.remove("platform")),
                    sha1: sha1.to_ascii_lowercase(),
                });
            }
            _ => {}
        }
    }
    let version = version
        .filter(|v| !v.trim().is_empty())
        .ok_or(ManifestError::NoVersion)?;
    // The version names the copy's folder (`pob/<version>`), which is later
    // removed whole: only a plain name, digits, letters, `.`, `-`, `_`, and
    // not `.` or `..` (audit 2026-12-18: `../..` was taken as it came, and
    // a hostile manifest could have had a folder outside the cache
    // removed).
    let plain = version
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && !version.starts_with('.');
    if !plain {
        return Err(ManifestError::BadVersion(version));
    }
    if files.is_empty() {
        return Err(ManifestError::NoFiles);
    }
    Ok(Manifest { version, files })
}

/// A relative path that stays inside the copy: no root, no drive, no `..`,
/// nothing odd.
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['/', '\\'])
        && !name.contains(':')
        && !name.contains('\\')
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// A file the copy keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    /// Its path in PoB's repository (`src/Modules/Calcs.lua`).
    pub repo_path: String,
    /// Its path in the copy (`Modules/Calcs.lua`).
    pub local: String,
    pub sha1: String,
}

/// The newest passive tree in the manifest (`1_0` over `0_5`).
pub fn newest_tree(m: &Manifest) -> Option<String> {
    m.files
        .iter()
        .filter(|f| f.part == "tree")
        .filter_map(|f| f.name.strip_prefix("TreeData/")?.split('/').next())
        .filter(|v| {
            v.split('_')
                .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .max_by(|a, b| compare_versions(&a.replace('_', "."), &b.replace('_', ".")))
        .map(str::to_owned)
}

/// The files the copy keeps, by the rules in this module's notes.
pub fn wanted(m: &Manifest) -> Vec<Wanted> {
    let tree = newest_tree(m);
    let keep_tree = |name: &str| {
        let Some(rest) = name.strip_prefix("TreeData/") else {
            return true;
        };
        let dir = rest.split('/').next().unwrap_or("");
        dir == "legion" || tree.as_deref() == Some(dir)
    };
    m.files
        .iter()
        .filter_map(|f| {
            let (repo_path, local) = match f.part.as_str() {
                "program" if !f.name.starts_with("SimpleGraphic/") => {
                    (format!("src/{}", f.name), f.name.clone())
                }
                "tree" if keep_tree(&f.name) => (format!("src/{}", f.name), f.name.clone()),
                "runtime" if f.runtime.is_none() && f.name.starts_with("lua/") => {
                    (format!("runtime/{}", f.name), f.name.clone())
                }
                "default" => (f.name.clone(), f.name.clone()),
                _ => return None,
            };
            Some(Wanted {
                repo_path,
                local,
                sha1: f.sha1.clone(),
            })
        })
        .collect()
}

/// An update's work: the files to fetch, and those an older copy already
/// has (by the same SHA-1), to be copied from it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub fetch: Vec<Wanted>,
    pub reuse: Vec<Wanted>,
}

/// What getting `new` takes, given the files of the copy kept (`have`:
/// local path to SHA-1).
pub fn plan(new: &Manifest, have: &BTreeMap<String, String>) -> Plan {
    let mut out = Plan::default();
    for w in wanted(new) {
        if have.get(&w.local) == Some(&w.sha1) {
            out.reuse.push(w);
        } else {
            out.fetch.push(w);
        }
    }
    out
}

/// The URL of a repository file at a tag.
pub fn raw_url(base: &str, tag: &str, repo_path: &str) -> String {
    format!("{}/{REPO}/{tag}/{repo_path}", base.trim_end_matches('/'))
}

/// The release tag of a version (`0.26.0` -> `v0.26.0`).
pub fn tag(version: &str) -> String {
    format!("v{}", version.trim_start_matches('v'))
}

/// Versions compared part by part, as numbers where they are numbers
/// (`0.26.0` < `0.26.10`). A pre-release (`0.27.0-beta`) comes before its
/// release, as semver has it: compared as parts, "beta" against the
/// release's nothing made it newer (audit 2026-12-18).
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let split = |s: &str| -> (Vec<String>, Option<Vec<String>>) {
        let s = s.trim_start_matches('v');
        let (core, pre) = match s.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (s, None),
        };
        let parts = |t: &str| t.split(['.', '-']).map(str::to_owned).collect::<Vec<_>>();
        (parts(core), pre.map(parts))
    };
    let by_parts = |pa: &[String], pb: &[String], missing: &str| {
        for i in 0..pa.len().max(pb.len()) {
            let (x, y) = (
                pa.get(i).map_or(missing, String::as_str),
                pb.get(i).map_or(missing, String::as_str),
            );
            let o = match (x.parse::<u64>(), y.parse::<u64>()) {
                (Ok(x), Ok(y)) => x.cmp(&y),
                _ => x.cmp(y),
            };
            if o != Ordering::Equal {
                return o;
            }
        }
        Ordering::Equal
    };
    let ((ca, pa), (cb, pb)) = (split(a), split(b));
    by_parts(&ca, &cb, "0").then_with(|| match (pa, pb) {
        (None, None) => Ordering::Equal,
        // The release is newer than any of its pre-releases.
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        // `beta` < `beta.2`: a missing part sorts first.
        (Some(pa), Some(pb)) => by_parts(&pa, &pb, ""),
    })
}

/// What the app keeps about its copies (`pob/state.json` in the cache).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// The version the helper runs.
    #[serde(default)]
    pub in_use: Option<String>,
    /// The one used before it, kept to go back to.
    #[serde(default)]
    pub previous: Option<String>,
    /// A newer version that failed its checks, and why: not taken again
    /// until a newer one comes (or it's asked for by hand).
    #[serde(default)]
    pub held_back: Option<HeldBack>,
    /// The [`KNOWN_GOOD`] version tried as a fallback that failed too: not
    /// fetched again at every check (hundreds of files each time), only
    /// once a release of the app names another or the user asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_failed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldBack {
    pub version: String,
    pub reason: String,
}

impl State {
    /// Whether `newest` should be fetched and checked now.
    pub fn wants(&self, newest: &str) -> bool {
        let newer = self
            .in_use
            .as_deref()
            .is_none_or(|v| compare_versions(newest, v) == Ordering::Greater);
        let held = self.held_back.as_ref().is_some_and(|h| h.version == newest);
        newer && !held
    }

    /// The version to try when there is no copy and `newest` is held back:
    /// `known_good`, unless that is the one that failed.
    pub fn fallback(&self, newest: &str, known_good: &str) -> Option<String> {
        let held = self.held_back.as_ref().is_some_and(|h| h.version == newest);
        (self.in_use.is_none()
            && held
            && known_good != newest
            && self.fallback_failed.as_deref() != Some(known_good))
        .then(|| known_good.to_owned())
    }

    /// `version` passed its checks: it's used from now on.
    pub fn switch_to(&mut self, version: &str) {
        if self.in_use.as_deref() != Some(version) {
            self.previous = self.in_use.take();
            self.in_use = Some(version.to_owned());
        }
        if self
            .held_back
            .as_ref()
            .is_some_and(|h| h.version == version)
        {
            self.held_back = None;
        }
    }

    /// Back to the version used before; the one left is held back.
    pub fn go_back(&mut self) -> Option<String> {
        let previous = self.previous.take()?;
        if let Some(left) = self.in_use.replace(previous.clone()) {
            self.held_back = Some(HeldBack {
                version: left,
                reason: "gone back from by hand".to_owned(),
            });
        }
        Some(previous)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"<?xml version='1.0' encoding='UTF-8'?>
<PoBVersion>
	<Version number="0.26.0" />
	<Source part="default" url="https://raw.githubusercontent.com/x/{branch}/" />
	<File name="changelog.txt" part="default" sha1="AA" />
	<File name="Launch.lua" part="program" sha1="bb" />
	<File name="Modules/Calcs.lua" part="program" sha1="cc" />
	<File name="SimpleGraphic/Fonts/x.tga" part="program" sha1="dd" />
	<File name="TreeData/0_5/tree.lua" part="tree" sha1="ee" />
	<File name="TreeData/1_0/tree.lua" part="tree" sha1="ff" />
	<File name="TreeData/legion/x.zip" part="tree" sha1="11" />
	<File name="lua51.dll" part="runtime" runtime="win32" sha1="22" />
	<File name="lua/dkjson.lua" part="runtime" sha1="33" />
</PoBVersion>"#;

    #[test]
    fn the_manifest_is_read() {
        let m = parse(MANIFEST).unwrap();
        assert_eq!(m.version, "0.26.0");
        assert_eq!(m.files.len(), 9);
        assert_eq!(m.files[0].sha1, "aa", "lower case");
        assert_eq!(m.files[7].runtime.as_deref(), Some("win32"));
    }

    #[test]
    fn the_copy_keeps_the_program_the_newest_tree_and_lua_libraries() {
        let w = wanted(&parse(MANIFEST).unwrap());
        let got: Vec<(&str, &str)> = w
            .iter()
            .map(|w| (w.repo_path.as_str(), w.local.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("changelog.txt", "changelog.txt"),
                ("src/Launch.lua", "Launch.lua"),
                ("src/Modules/Calcs.lua", "Modules/Calcs.lua"),
                ("src/TreeData/1_0/tree.lua", "TreeData/1_0/tree.lua"),
                ("src/TreeData/legion/x.zip", "TreeData/legion/x.zip"),
                ("runtime/lua/dkjson.lua", "lua/dkjson.lua"),
            ]
        );
    }

    #[test]
    fn an_update_fetches_only_what_changed() {
        let m = parse(MANIFEST).unwrap();
        let have: BTreeMap<String, String> = [
            ("Launch.lua", "bb"),
            ("Modules/Calcs.lua", "old"),
            ("lua/dkjson.lua", "33"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
        let p = plan(&m, &have);
        let names = |v: &[Wanted]| v.iter().map(|w| w.local.clone()).collect::<Vec<_>>();
        assert_eq!(names(&p.reuse), ["Launch.lua", "lua/dkjson.lua"]);
        assert_eq!(
            names(&p.fetch),
            [
                "changelog.txt",
                "Modules/Calcs.lua",
                "TreeData/1_0/tree.lua",
                "TreeData/legion/x.zip"
            ]
        );
    }

    #[test]
    fn names_that_leave_the_copy_are_refused() {
        for bad in [
            "../x.lua",
            "/etc/x",
            "a/../../b",
            "C:/x",
            r"a\b",
            "a//b",
            "",
        ] {
            let xml = format!(
                r#"<PoBVersion><Version number="1"/><File name="{bad}" part="program" sha1="a"/></PoBVersion>"#
            );
            assert!(
                matches!(parse(&xml), Err(ManifestError::BadName(_))),
                "{bad}"
            );
        }
        assert_eq!(
            parse("<PoBVersion><File name=\"a\" part=\"program\" sha1=\"b\"/></PoBVersion>"),
            Err(ManifestError::NoVersion)
        );
    }

    /// Audit (2026-12-18): the manifest's version is the copy's folder name
    /// and is later removed whole: `../..` was taken as it came.
    #[test]
    fn a_version_that_isnt_a_plain_folder_name_is_refused() {
        let with = |v: &str| {
            parse(&format!(
                "<PoBVersion><Version number=\"{v}\"/><File name=\"a\" part=\"program\" sha1=\"b\"/></PoBVersion>"
            ))
        };
        for bad in [
            "../..", "..", ".", "a/b", "a\\b", "C:x", " 0.26.0", "0.26.0 ",
        ] {
            assert!(
                matches!(with(bad), Err(ManifestError::BadVersion(_))),
                "{bad:?}"
            );
        }
        assert_eq!(with("0.26.0").unwrap().version, "0.26.0");
        assert_eq!(with("0.27.0-beta").unwrap().version, "0.27.0-beta");
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert_eq!(compare_versions("0.26.0", "0.26.10"), Ordering::Less);
        assert_eq!(compare_versions("v0.27.0", "0.26.9"), Ordering::Greater);
        assert_eq!(compare_versions("0.26", "0.26.0"), Ordering::Equal);
        // Audit (2026-12-18): a pre-release came out newer than its release.
        assert_eq!(compare_versions("0.27.0-beta", "0.27.0"), Ordering::Less);
        assert_eq!(compare_versions("0.27.0-beta", "0.26.9"), Ordering::Greater);
        assert_eq!(
            compare_versions("0.27.0-beta.2", "0.27.0-beta.10"),
            Ordering::Less
        );
        assert_eq!(
            compare_versions("0.27.0-alpha", "0.27.0-beta"),
            Ordering::Less
        );
        assert_eq!(tag("0.26.0"), "v0.26.0");
        assert_eq!(
            raw_url(
                "https://raw.githubusercontent.com/",
                "v0.26.0",
                "src/Launch.lua"
            ),
            "https://raw.githubusercontent.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/v0.26.0/src/Launch.lua"
        );
    }

    #[test]
    fn a_failed_version_is_held_back_until_a_newer_one() {
        let mut s = State::default();
        assert!(s.wants("0.26.0"));
        s.switch_to("0.26.0");
        assert!(!s.wants("0.26.0"));
        assert!(s.wants("0.27.0"));
        s.held_back = Some(HeldBack {
            version: "0.27.0".into(),
            reason: "gems failed".into(),
        });
        assert!(!s.wants("0.27.0"));
        assert!(s.wants("0.27.1"));
        s.switch_to("0.27.1");
        assert_eq!(s.previous.as_deref(), Some("0.26.0"));
        assert_eq!(s.go_back().as_deref(), Some("0.26.0"));
        assert_eq!(s.in_use.as_deref(), Some("0.26.0"));
        assert!(!s.wants("0.27.1"), "held back after going back");
        assert_eq!(s.go_back(), None);
    }

    /// The real manifest of PoB 0.26.0 (recorded), read the same way.
    #[test]
    fn pobs_own_manifest_is_read() {
        let xml = include_str!("../../../fixtures/pob/manifest-0.26.0.xml");
        let m = parse(xml).unwrap();
        assert_eq!(m.version, "0.26.0");
        assert_eq!(newest_tree(&m).as_deref(), Some("1_0"));
        let w = wanted(&m);
        assert!(w.iter().any(|w| w.local == "Launch.lua"));
        assert!(w.iter().any(|w| w.local == "lua/dkjson.lua"));
        assert!(w.iter().all(|w| !w.local.ends_with(".dll")));
        assert!(w.len() > 1000, "{}", w.len());
    }
}
