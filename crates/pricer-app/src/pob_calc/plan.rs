//! A build's plan: the changes not yet saved, kept beside the build, and a
//! build sent to the game's planner with them.

use super::*;

/// Where the plan (edits not saved) on the build at `path` is kept, in
/// PoB's settings folder `calc_dir` (never beside the build): written at
/// each edit, read back whenever the build is loaded, removed when the
/// plan is saved or dropped.
pub(crate) fn plan_file(calc_dir: &Path, path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let key = pricer_net::account::character_hash(&path.to_string_lossy());
    calc_dir.join("plans").join(format!("{key}.xml"))
}

/// The plan kept for the build at `path` in `calc_dir`, as PoB wrote it
/// (none: no plan). The long search counts it as part of the build: its
/// helper loads it with the build.
pub fn plan_text(calc_dir: &Path, path: &Path) -> Option<String> {
    std::fs::read_to_string(plan_file(calc_dir, path)).ok()
}

/// The build at `path` as every window shows it: its plan if one is kept,
/// else its file.
pub fn build_text(calc_dir: &Path, path: &Path) -> Result<String> {
    match plan_text(calc_dir, path) {
        Some(plan) => Ok(plan),
        None => {
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
        }
    }
}

/// The name a search's build goes by in the game's Build Planner list (and
/// its file's): "<build> (optimizer)", beside the build's own, which a find
/// not in the plan must never replace. One name for every result of the
/// build: the next one sent takes its place, so the game's list doesn't
/// fill up with old finds.
pub fn optimizer_planner_name(build: Option<&Path>) -> String {
    let stem = build
        .and_then(Path::file_stem)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Build".to_owned());
    format!("{stem} (optimizer)")
}

/// A search's result to send to the in-game planner without touching the
/// build or its plan: a build's text and the changes the search made to it.
///
/// It carries the text the search worked from, taken when the result was
/// shown, rather than using the build loaded: by the time Send is pressed
/// the result may be in the plan already (its changes would go in twice),
/// another plan may be open, or another character be played. So whatever
/// state the windows are in, what's sent is what was shown (Ches,
/// 2026-12-24: put in the plan and shown on the tree, a long search's find
/// had its Send button greyed out for good).
#[derive(Debug, Clone, PartialEq)]
pub struct PlannerBuild {
    /// The name in the game's list.
    pub name: String,
    /// The build the changes were found on, as PoB wrote it.
    pub xml: String,
    pub changes: Vec<Change>,
    /// Said with "Sent ...": what isn't in it.
    pub note: Option<String>,
}

impl PlannerBuild {
    /// The build against itself with the changes: PoB's stats for `skill`
    /// (none: the build's own main skill), the damage of `second` (weapon
    /// set 2's skill, when both sets were searched), and each rotation.
    ///
    /// Worked out when asked, from the changes, not kept with a search's
    /// finds: finds made before this existed can be compared too (Ches
    /// asked), and the numbers are of the PoB in use now.
    pub fn compare(
        &self,
        mut helper: Calc,
        skill: Option<&str>,
        second: Option<&str>,
        rotations: &[(String, pricer_core::rotation::Rotation)],
    ) -> Result<pricer_core::build_compare::BuildCompare> {
        use pricer_core::build_compare::{BuildCompare, RotationRow, rows};
        let mut build = self.load_base(&mut helper)?;
        let skill = skill
            .filter(|s| build.skill_named(s).is_some())
            .or(build.main_name())
            .map(str::to_owned);
        let sides = |helper: &mut Calc, build: &CalcBuild| -> Result<_> {
            let at = |name: Option<&str>| name.and_then(|n| build.skill_named(n));
            let main = at(skill.as_deref());
            let stats = helper.stat_values(main)?;
            let other = match at(second) {
                Some(s) => Some(helper.stat_values(Some(s))?),
                None => None,
            };
            let played: Vec<Result<f64, String>> = rotations
                .iter()
                .map(|(_, r)| match helper.work_rotation(build, r, main) {
                    Ok(w) => match (w.result, w.problem) {
                        (Some(r), _) => Ok(r.pack_dps),
                        (None, p) => Err(p.unwrap_or_else(|| "no result".to_owned())),
                    },
                    Err(e) => Err(format!("{e:#}")),
                })
                .collect();
            Ok((stats, other, played))
        };
        let (before, before2, played) = sides(&mut helper, &build)?;
        if let Some(now) = self.apply(&mut helper)? {
            build = now;
        }
        let (after, after2, played_after) = sides(&mut helper, &build)?;
        let (rows_, unchanged) = rows(&before, &after);
        // Only the damage of set 2's skill: the first group of the sidebar.
        // The rest is the character's, already in the rows above.
        let second = second.zip(before2.zip(after2)).map(|(name, (b, a))| {
            let mut damage = rows(&b, &a).0;
            damage.retain(|r| r.group <= 0);
            (name.to_owned(), damage)
        });
        Ok(BuildCompare {
            skill,
            rows: rows_,
            unchanged,
            second,
            rotations: rotations
                .iter()
                .zip(played.into_iter().zip(played_after))
                .map(|((name, _), (before, after))| RotationRow {
                    name: name.clone(),
                    before,
                    after,
                })
                .collect(),
        })
    }

    /// The build the changes are to, loaded into `helper` from a scratch
    /// file (PoB takes its text whole, so the file can go at once).
    fn load_base(&self, helper: &mut Calc) -> Result<CalcBuild> {
        // Else each change would keep a plan for the scratch file.
        helper.scratch();
        let dir = tempfile::Builder::new()
            .prefix("poe2-pricer-result-")
            .tempdir()
            .context("making a scratch folder")?;
        let copy = dir.path().join("build.xml");
        std::fs::write(&copy, &self.xml).with_context(|| format!("writing {}", copy.display()))?;
        helper.load(&copy).cloned()
    }

    /// The changes made, in order; the build after the last (none: there
    /// were none).
    pub(super) fn apply(&self, helper: &mut Calc) -> Result<Option<CalcBuild>> {
        let mut build = None;
        for change in &self.changes {
            build = Some(helper.edit(change, None)?.build);
        }
        Ok(build)
    }

    /// Makes it with `helper`, a PoB of its own, and writes the file (to
    /// `out`, or the game's folder). Nothing is written if a change is
    /// refused: part of a find would pass for all of it.
    ///
    /// The overlay's own helper isn't used: loading another text there
    /// would lose the plan's undo steps. A second PoB takes a few seconds
    /// to start, only when Send is pressed.
    pub fn send(&self, mut helper: Calc, out: Option<&Path>) -> Result<crate::planner::Sent> {
        self.load_base(&mut helper)?;
        self.apply(&mut helper)?;
        let made = helper.planner(Some(&self.name))?;
        let mut sent = crate::planner::write(&made, out)?;
        sent.note = self.note.clone();
        Ok(sent)
    }
}

/// Whether the build at `path` has a plan kept in `calc_dir`.
pub fn has_plan(calc_dir: &Path, path: &Path) -> bool {
    plan_file(calc_dir, path).is_file()
}

/// Whether an import by itself waits: a plan is open in the helper, or
/// one is kept for `build` (the build the import goes into), as after a
/// restart, before the helper has loaded it.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn import_waits(plan_open: bool, calc_dir: &Path, build: Option<&Path>) -> bool {
    plan_open || build.is_some_and(|b| has_plan(calc_dir, b))
}

/// A modified time kept as `<secs> <nanos>`.
pub(super) fn read_time(path: &Path) -> Option<SystemTime> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut parts = text.split_whitespace();
    let secs: u64 = parts.next()?.parse().ok()?;
    let nanos: u32 = parts.next()?.parse().ok()?;
    std::time::UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
}
