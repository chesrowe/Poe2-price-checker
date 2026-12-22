//! `poe2-pricer passives`: the next passive points, as the Next passives
//! window lists them: each passive the PoB build's tree reaches within a
//! few points, with what Path of Building says it (and the passives on
//! the way) gives, best per point first.

use std::path::PathBuf;

use anyhow::Result;
use pricer_core::Config;
use pricer_core::passives::{RankBy, SmallRotation};

pub struct Request {
    pub config: Config,
    pub cache_dir: PathBuf,
    pub file: Option<PathBuf>,
    pub depth: u32,
    pub by: RankBy,
    pub small: bool,
    /// With rotation ranking: which kept rotation, by name (none: the
    /// Skill rotation window's picked one). Unlike the window, a name the
    /// build doesn't have is refused here: an agent asked for that one.
    pub rotation: Option<String>,
    pub top: usize,
    pub json: bool,
}

pub fn run(req: Request) -> Result<()> {
    use pricer_core::passives::ranked;

    let path = crate::trader::build_path(&req.config, req.file.as_deref())?;
    let dir = crate::pob_calc::resolve(&req.config.pob_dir, &req.cache_dir)?;
    let mut calc = crate::pob_calc::Calc::start(&dir, &req.cache_dir.join("pob-calc"))?;
    let main = calc.load(&path)?.skill_named(&req.config.pob_skill);
    let started = std::time::Instant::now();
    // Ranked by the skill rotation: the build's kept one (the Skill
    // rotation window's, or `rotation --save`'s).
    let kept = (req.by == RankBy::Rotation)
        .then(|| crate::rotation::read_kept(&crate::rotation::store(&req.cache_dir)));
    let key = crate::rotation::build_key(&path);
    if let (Some(kept), Some(name)) = (&kept, &req.rotation)
        && !kept.names(&key).contains(name)
    {
        anyhow::bail!(
            "this build has no skill rotation named {name:?}; its rotations: {}",
            kept.names(&key).join(", ")
        );
    }
    let rotation = kept
        .as_ref()
        .and_then(|k| k.named(&key, req.rotation.as_deref()))
        .map(|r| {
            let small = if req.small {
                SmallRotation::WithWay
            } else {
                SmallRotation::No
            };
            (r, small)
        });
    if req.by == RankBy::Rotation && rotation.is_none_or(|(r, _)| r.steps.is_empty()) {
        anyhow::bail!(
            "no skill rotation with steps is kept for this build: make one in the Skill rotation \
             window (or `rotation --step ... --save`)"
        );
    }
    let info = calc.passives_with(req.depth, main, rotation)?;
    if let Some(p) = &info.rotation_problem {
        anyhow::bail!("the skill rotation: {p}");
    }
    eprintln!(
        "PoB worked out {} passives in {:.1}s",
        info.nodes.len(),
        started.elapsed().as_secs_f64()
    );
    let list = ranked(&info, &req.by, req.small);
    if req.json {
        let top: Vec<_> = list.iter().take(req.top).collect();
        println!("{}", serde_json::to_string_pretty(&top)?);
        return Ok(());
    }
    println!("build: {}", path.display());
    if let Some(skill) = info.build.main_name() {
        let by = match &req.by {
            RankBy::Stat(stat) => info.stat_label(stat).to_owned(),
            other => other.label().to_lowercase(),
        };
        println!("for {skill}, by {by} per point");
    }
    // Why crit-recently passives rank as they do (the window says it too).
    if let Some(note) = info.crit_recently.as_ref().and_then(|c| c.note()) {
        println!("{note}");
    }
    if let RankBy::Stat(stat) = &req.by
        && !info.stat_list.iter().any(|s| &s.stat == stat)
    {
        let known: Vec<&str> = info.stat_list.iter().map(|s| s.stat.as_str()).collect();
        let why = if pricer_core::passives::AILMENT_STATS
            .iter()
            .any(|(id, _)| id == stat)
        {
            " (Path of Building works out none for this skill: usually no chance to inflict it yet)"
        } else {
            ""
        };
        anyhow::bail!(
            "no passive within reach changes {stat}{why}; stats that some do: {}",
            known.join(", ")
        );
    }
    for n in list.iter().take(req.top) {
        let changes: Vec<String> = info.changes(n, &req.by).into_iter().map(|c| c.0).collect();
        println!(
            "  {:<32} {:<10} {:<28} {}",
            n.name,
            n.kind,
            n.cost_text(),
            changes.join(", ")
        );
    }
    Ok(())
}
