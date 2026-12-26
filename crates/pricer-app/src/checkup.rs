//! The Check-up outside its window: which findings the player hid, kept by
//! build; the campaign rewards missed, from the tracker's file; and
//! `poe2-pricer checkup`, the same list for agents.
//!
//! A finding can be meant ("nothing in Ring 2" on a build that wants it
//! so), and one that can't be put away would teach the player to look past
//! the whole list. So each can be hidden, by what it is and not by its
//! numbers, for that build only.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use pricer_core::Config;
use pricer_core::campaign::{CampaignData, Tracker};
use pricer_core::checkup::{Missed, Report, Weight, check, missed};

type Kept = BTreeMap<String, BTreeSet<String>>;

fn store(cache_dir: &Path) -> PathBuf {
    cache_dir.join("pob-calc").join("checkup-hidden.json")
}

fn kept(cache_dir: &Path) -> Kept {
    std::fs::read_to_string(store(cache_dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// The ids of the findings hidden for `build`.
pub fn hidden(cache_dir: &Path, build: &Path) -> BTreeSet<String> {
    kept(cache_dir)
        .remove(&crate::rotation::build_key(build))
        .unwrap_or_default()
}

/// Keeps the ids hidden for `build`. (Only the window hides any, which
/// only Windows has.)
#[cfg_attr(not(windows), allow(dead_code))]
pub fn hide(cache_dir: &Path, build: &Path, ids: BTreeSet<String>) -> Result<()> {
    let file = store(cache_dir);
    let mut all = kept(cache_dir);
    let key = crate::rotation::build_key(build);
    if ids.is_empty() {
        all.remove(&key);
    } else {
        all.insert(key, ids);
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    crate::pob_calc::files::write_replacing(&file, &serde_json::to_string_pretty(&all)?)
}

/// The campaign rewards `character` went past, as the overlay's tracker
/// last kept them (none when it never ran here).
fn missed_by(cache_dir: &Path, game_dir: &str, build: &Path) -> Vec<Missed> {
    let Ok(data) = crate::campaign::load_data(game_dir, cache_dir) else {
        return Vec::new();
    };
    let tracker = crate::campaign::load_state(cache_dir);
    let hash = crate::pob::load(build).ok().and_then(|b| b.character_hash);
    missed_for(&data, &tracker, hash.as_deref())
}

/// The rewards missed by the character a build is of. The build says whose
/// it is only by a hash of the character's name; one of nobody the tracker
/// knows (a friend's, typed in by hand) has missed nothing.
pub fn missed_for(data: &CampaignData, tracker: &Tracker, hash: Option<&str>) -> Vec<Missed> {
    let Some(hash) = hash else {
        return Vec::new();
    };
    tracker
        .characters
        .iter()
        .find(|c| hash.eq_ignore_ascii_case(&pricer_net::account::character_hash(&c.name)))
        .map(|c| missed(data, c))
        .unwrap_or_default()
}

pub struct Request {
    pub config: Config,
    pub cache_dir: PathBuf,
    pub file: Option<PathBuf>,
    /// The hidden ones too.
    pub all: bool,
    pub json: bool,
}

pub fn run(req: Request) -> Result<()> {
    let path = crate::trader::build_path(req.file.as_deref())?;
    let dir = crate::pob_calc::resolve(&req.cache_dir)?;
    let mut calc = crate::pob_calc::Calc::start(&dir, &req.cache_dir.join("pob-calc"))?;
    let main = calc.load(&path)?.skill_named(&req.config.pob_skill);
    let facts = calc.checkup(main)?;
    let mut report = check(
        &facts,
        &missed_by(&req.cache_dir, &req.config.game_dir, &path),
    );
    if !req.all {
        let hidden = hidden(&req.cache_dir, &path);
        report.findings.retain(|f| !hidden.contains(&f.id));
    }
    if req.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("build: {}", path.display());
        print!("{}", text(&report));
    }
    Ok(())
}

/// The report in words, as the window lays it out.
fn text(report: &Report) -> String {
    let mut out = String::new();
    if report.findings.is_empty() {
        out.push_str("Nothing wrong found.\n");
    }
    for weight in Weight::ALL {
        let mut of = report
            .findings
            .iter()
            .filter(|f| f.weight == weight)
            .peekable();
        if of.peek().is_none() {
            continue;
        }
        out.push_str(&format!("\n{}\n", weight.label()));
        for f in of {
            out.push_str(&format!("  {}  [{}]\n", f.title, f.id));
            for d in &f.details {
                out.push_str(&format!("    - {}\n", d.text));
            }
            out.push_str(&format!("    {}\n", f.fix));
        }
    }
    if !report.fine.is_empty() {
        out.push_str(&format!("\nFine: {}\n", report.fine.join(", ")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_hidden_is_kept_for_its_build_only() {
        let cache = tempfile::tempdir().unwrap();
        let (a, b) = (Path::new("a.xml"), Path::new("b.xml"));
        assert!(hidden(cache.path(), a).is_empty());
        let ids = BTreeSet::from(["resist:Chaos".to_owned()]);
        hide(cache.path(), a, ids.clone()).unwrap();
        assert_eq!(hidden(cache.path(), a), ids);
        assert!(hidden(cache.path(), b).is_empty());
        hide(cache.path(), a, BTreeSet::new()).unwrap();
        assert!(hidden(cache.path(), a).is_empty());
    }
}
