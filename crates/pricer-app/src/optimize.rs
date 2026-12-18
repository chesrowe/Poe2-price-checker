//! `poe2-pricer optimize`: the build optimizer from the command line. Path
//! of Building searches the main skill's support gems, its uniques for
//! each slot and the passive tree for the most of a goal, and the changes
//! are printed in order (best so far as they come). Nothing is changed in
//! the build.

use std::path::PathBuf;

use anyhow::{Context, Result};
use pricer_core::Config;
use pricer_core::optimize::{
    OptimizeInfo, OptimizeRequest, PassiveChoice, ROTATION_GOAL, UniquePrices,
};

pub struct Request {
    pub config: Config,
    pub cache_dir: PathBuf,
    pub file: Option<PathBuf>,
    pub ask: OptimizeRequest,
    /// Unique prices from a file, not poe.ninja.
    pub prices: Option<PathBuf>,
    pub save_prices: Option<PathBuf>,
    /// Passives always had, by name or id.
    pub always: Vec<String>,
    /// Only list the passives these words find.
    pub find_passive: Option<String>,
    /// The skill rotation of this name, for the rotation goal (none: the
    /// one picked for the build).
    pub rotation: Option<String>,
    /// Enemies in the pack for the rotation goal (none: the rotation's).
    pub pack: Option<u32>,
    pub json: bool,
}

/// The unique prices: from the file given, else poe.ninja (none, with a
/// warning, if it can't be asked; an error if a budget needs them).
fn unique_prices(req: &Request) -> Result<Option<UniquePrices>> {
    if let Some(path) = &req.prices {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("can't read {}", path.display()))?;
        return Ok(Some(serde_json::from_str(&text).with_context(|| {
            format!("{} isn't a unique price list", path.display())
        })?));
    }
    let asked = || -> Result<UniquePrices> {
        let pricer = pricer_net::pricer::Pricer::new(
            &req.config,
            &req.cache_dir,
            &crate::check::endpoints(),
        )?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        Ok(runtime.block_on(pricer.unique_prices())?)
    };
    match asked() {
        Ok(p) => Ok(Some(p)),
        Err(e) if req.ask.budget > 0.0 => {
            Err(e.context("a budget needs poe.ninja's unique prices"))
        }
        Err(e) => {
            eprintln!("uniques not priced: {e:#}");
            Ok(None)
        }
    }
}

/// The passives a name or id names: one id, or every node of a name
/// (small passives share theirs).
fn passives_named<'a>(list: &'a [PassiveChoice], asked: &str) -> Vec<&'a PassiveChoice> {
    if let Ok(id) = asked.trim().parse::<u32>() {
        return list.iter().filter(|p| p.id == id).collect();
    }
    list.iter()
        .filter(|p| p.name.eq_ignore_ascii_case(asked.trim()))
        .collect()
}

/// The build's kept skill rotation named `name` (none: the one picked).
fn kept_rotation(
    cache_dir: &std::path::Path,
    build: &std::path::Path,
    name: Option<&str>,
) -> Result<pricer_core::rotation::Rotation> {
    let mut kept = crate::rotation::read_kept(&crate::rotation::store(cache_dir));
    let key = crate::rotation::build_key(build);
    if let Some(name) = name
        && kept.names(&key)[0] != name
        && !kept.pick(&key, name)
    {
        anyhow::bail!(
            "this build has no skill rotation named {name:?}; its rotations: {}",
            kept.names(&key).join(", ")
        );
    }
    kept.builds
        .get(&key)
        .filter(|r| !r.steps.is_empty())
        .cloned()
        .context("no skill rotation is kept for this build: make one with `poe2-pricer rotation --step ... --save` or in the Skill rotation window")
}

fn passive_line(p: &PassiveChoice) -> String {
    format!(
        "{:>6}  {:<32} {:<8} {}{}",
        p.id,
        p.name,
        p.kind,
        if p.alloc { "(allocated) " } else { "" },
        p.stats.join("; ")
    )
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
    if req.rotation.is_some() {
        ask.goal = ROTATION_GOAL.into();
    }
    if ask.goal == ROTATION_GOAL {
        let mut rotation = kept_rotation(&req.cache_dir, &path, req.rotation.as_deref())?;
        if let Some(n) = req.pack {
            if !(1..=pricer_core::rotation::PACK_MAX).contains(&n) {
                anyhow::bail!("--pack: 1 to {} enemies", pricer_core::rotation::PACK_MAX);
            }
            rotation.pack = n;
        }
        ask.rotation = Some(rotation);
    }
    let known = ["damage", "defence", "both", ROTATION_GOAL];
    if !known.contains(&ask.goal.as_str()) && !facts.goals.iter().any(|g| g.stat == ask.goal) {
        let stats: Vec<&str> = facts.goals.iter().map(|g| g.stat.as_str()).collect();
        anyhow::bail!(
            "Path of Building shows no {} for this build; goals: damage, defence, both, rotation, {}",
            ask.goal,
            stats.join(", ")
        );
    }
    if ask.points == u32::MAX {
        ask.points = facts.spare_points.unwrap_or(0);
    }
    if let Some(words) = &req.find_passive {
        let found: Vec<&PassiveChoice> =
            facts.passives.iter().filter(|p| p.matches(words)).collect();
        if found.is_empty() {
            println!("no passive has {words:?}");
        }
        for p in found {
            println!("{}", passive_line(p));
        }
        return Ok(());
    }
    for asked in &req.always {
        let found = passives_named(&facts.passives, asked);
        if found.is_empty() {
            anyhow::bail!("the tree has no passive {asked:?} (find one with --find-passive)");
        }
        let notable: Vec<&&PassiveChoice> = found.iter().filter(|p| p.kind != "Normal").collect();
        if found.len() > 1 && notable.len() != 1 {
            let lines: Vec<String> = found.iter().map(|p| passive_line(p)).collect();
            anyhow::bail!(
                "{} passives are named {asked:?}; give one by its id:\n{}",
                found.len(),
                lines.join("\n")
            );
        }
        let one = notable.first().map(|p| **p).unwrap_or(found[0]);
        ask.always.push(one.id);
    }
    let mut priced = None;
    if ask.items {
        priced = unique_prices(&req)?;
        if let Some(p) = &priced {
            ask.prices = p.prices.clone();
            if let Some(path) = &req.save_prices {
                std::fs::write(path, serde_json::to_string_pretty(p)?)
                    .with_context(|| format!("can't write {}", path.display()))?;
            }
            if ask.budget > 0.0 {
                eprintln!("uniques up to {} each", p.show(ask.budget));
            }
        }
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
    // A stop file left from an earlier search would stop this one at its
    // first look; `Calc::optimize` honours one it finds (a Stop pressed
    // while a search starts), so a stale one is cleared here.
    let _ = std::fs::remove_file(crate::pob_calc::stop_file(&req.cache_dir.join("pob-calc")));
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
    print(&info, priced.as_ref());
    Ok(())
}

fn print(info: &OptimizeInfo, priced: Option<&UniquePrices>) {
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
        let price = match (priced, m.kind.as_str()) {
            (Some(p), "item") => m
                .price
                .map(|v| format!("  {}", p.show(v)))
                .unwrap_or_else(|| "  no price".into()),
            _ => String::new(),
        };
        println!("  {:<12} {:<50} {}{price}", m.kind_label(), m.text, m.gain);
    }
    if let Some(p) = priced {
        let (cost, unpriced) = info.uniques_cost();
        if cost > 0.0 || unpriced > 0 {
            let more = if unpriced > 0 {
                format!(" ({unpriced} without a price)")
            } else {
                String::new()
            };
            println!("uniques cost about {}{more}", p.show(cost));
        }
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
