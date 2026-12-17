//! `poe2-pricer optimize`: the build optimizer from the command line. Path
//! of Building searches the main skill's support gems, its uniques for
//! each slot and the passive tree for the most of a goal, and the changes
//! are printed in order (best so far as they come). Nothing is changed in
//! the build.

use std::path::PathBuf;

use anyhow::Result;
use pricer_core::Config;
use pricer_core::optimize::{OptimizeInfo, OptimizeRequest};

pub struct Request {
    pub config: Config,
    pub cache_dir: PathBuf,
    pub file: Option<PathBuf>,
    pub ask: OptimizeRequest,
    pub json: bool,
}

pub fn run(req: Request) -> Result<()> {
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
    let facts = calc.optimize_facts(main)?;
    let mut ask = req.ask.clone();
    let known = ["damage", "defence", "both"];
    if !known.contains(&ask.goal.as_str()) && !facts.goals.iter().any(|g| g.stat == ask.goal) {
        let stats: Vec<&str> = facts.goals.iter().map(|g| g.stat.as_str()).collect();
        anyhow::bail!(
            "Path of Building shows no {} for this build; goals: damage, defence, both, {}",
            ask.goal,
            stats.join(", ")
        );
    }
    if ask.points == u32::MAX {
        ask.points = facts.spare_points.unwrap_or(0);
    }
    eprintln!(
        "build: {}; {} for {}; {} passive points to spend, {} to refund",
        path.display(),
        facts.goal_label(&ask.goal),
        facts
            .build
            .main_name()
            .or(build.main_name())
            .unwrap_or("the main skill"),
        if ask.passives { ask.points } else { 0 },
        if ask.passives { ask.respec } else { 0 },
    );
    let mut shown = 0;
    let json = req.json;
    let info = calc.optimize(&ask, main, &mut |p| {
        if !json {
            for m in p.moves.iter().skip(shown) {
                eprintln!("  … {} ({})", m.text, m.gain);
            }
            shown = p.moves.len();
        }
    })?;
    if json {
        println!("{}", serde_json::to_string_pretty(&info)?);
        return Ok(());
    }
    print(&info);
    Ok(())
}

fn print(info: &OptimizeInfo) {
    println!(
        "PoB ran {} calculations in {:.0}s",
        info.tried, info.seconds
    );
    for note in &info.notes {
        println!("{note}");
    }
    if info.moves.is_empty() {
        println!("nothing found that gains");
        return;
    }
    println!("changes, in order:");
    for m in &info.moves {
        println!("  {:<12} {:<50} {}", m.kind_label(), m.text, m.gain);
    }
    for line in info.summary() {
        println!("{line}");
    }
    for line in &info.lines {
        if let Some(text) = pricer_core::optimize::tidy_line(&line.text) {
            println!("  {text}");
        }
    }
}
