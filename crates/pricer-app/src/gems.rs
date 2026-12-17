//! `poe2-pricer gems`: the skill gem planner, as the Support gems window
//! shows it: the main skill's supports and what each adds, then each
//! support gem that can support it, by what Path of Building says it would
//! change, best first.

use std::path::PathBuf;

use anyhow::Result;
use pricer_core::Config;
use pricer_core::passives::RankBy;

pub struct Request {
    pub config: Config,
    pub cache_dir: PathBuf,
    pub file: Option<PathBuf>,
    pub by: RankBy,
    pub all: bool,
    pub top: usize,
    pub json: bool,
}

pub fn run(req: Request) -> Result<()> {
    use pricer_core::gems::{Filter, Place, ranked, weakest_first};

    let path = crate::trader::build_path(&req.config, req.file.as_deref())?;
    let dir = crate::pob_calc::resolve(&req.config.pob_dir, &req.cache_dir)?;
    let mut calc = crate::pob_calc::Calc::start(&dir, &req.cache_dir.join("pob-calc"))?;
    let build = calc.load(&path)?.clone();
    let main = build.skill_named(&req.config.pob_skill);
    if !req.config.pob_skill.is_empty() && main.is_none() {
        let names: Vec<&str> = build.skills.iter().map(|s| s.name.as_str()).collect();
        anyhow::bail!(
            "the build has no skill {:?}; it has: {}",
            req.config.pob_skill,
            names.join(", ")
        );
    }
    let started = std::time::Instant::now();
    // The build's kept skill rotation: its DPS with the most promising
    // gems is a stat to rank by too (`--rank RotationDPS`).
    let kept = crate::rotation::read_kept(&crate::rotation::store(&req.cache_dir));
    let rotation = kept
        .builds
        .get(&crate::rotation::build_key(&path))
        .filter(|r| !r.steps.is_empty());
    let mut info = calc.gems(main, None)?;
    let tries: usize = info.candidates.iter().map(|c| c.tries.len()).sum();
    eprintln!(
        "PoB tried {} support gems ({tries} places) in {:.1}s",
        info.candidates.len(),
        started.elapsed().as_secs_f64()
    );
    if let Some(rotation) = rotation {
        let started = std::time::Instant::now();
        calc.rotate_gems(&mut info, main, &build, rotation);
        if info.stat_base.contains_key(pricer_core::gems::ROTATION_DPS) {
            eprintln!(
                "and the skill rotation with the most promising in {:.1}s",
                started.elapsed().as_secs_f64()
            );
        }
    }
    let filter = if req.all {
        Filter {
            above_level: true,
            used_elsewhere: true,
            retired: true,
            losses: true,
        }
    } else {
        Filter::default()
    };
    let list = ranked(&info, &req.by, Place::Best, filter);
    if req.json {
        let top: Vec<_> = list
            .iter()
            .take(req.top)
            .map(|(c, t)| {
                serde_json::json!({
                    "name": c.name,
                    "family": c.family,
                    "lineage": c.lineage,
                    "level_required": c.level_required,
                    "used_by": c.used_by,
                    "place": info.place_text(t.target),
                    "gain": info.gain(&t.outcome, &req.by),
                    "changes": info.changes(&t.outcome, &req.by)
                        .into_iter().map(|c| c.0).collect::<Vec<_>>(),
                    "dps_after": t.outcome.dps_after,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&top)?);
        return Ok(());
    }
    println!("build: {}", path.display());
    if let Some(skill) = info.build.main_name() {
        let by = match &req.by {
            RankBy::Stat(stat) => info.stat_label(stat).to_owned(),
            other => other.label().to_lowercase(),
        };
        println!("for {skill}, by {by}");
    }
    println!("supports now (what each adds):");
    for (s, worth) in weakest_first(&info, &req.by) {
        println!("  {:<32} {:+.1}%", s.name, worth);
    }
    if let RankBy::Stat(stat) = &req.by
        && !info.stat_list.iter().any(|s| &s.stat == stat)
    {
        let known: Vec<&str> = info.stat_list.iter().map(|s| s.stat.as_str()).collect();
        anyhow::bail!(
            "no support gem changes {stat} for this skill; stats that some do: {}",
            known.join(", ")
        );
    }
    println!("support gems:");
    if list.is_empty() {
        println!("  none adds to it (--all lists every gem tried)");
    }
    for (c, t) in list.iter().take(req.top) {
        let changes: Vec<String> = info
            .changes(&t.outcome, &req.by)
            .into_iter()
            .map(|c| c.0)
            .collect();
        println!(
            "  {:<32} {:<32} {}",
            c.name,
            info.place_text(t.target),
            changes.join(", ")
        );
    }
    Ok(())
}
