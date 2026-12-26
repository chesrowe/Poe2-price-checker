//! `poe2-pricer waystone`: what a waystone's mods do to the character, as
//! the panel's waystone check shows it, from the command line (for agents,
//! and for trying a waystone on any system).

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use pricer_core::Config;
use pricer_core::item::ParsedItem;
use pricer_core::map_effect::{Asked, MapEffect};

use crate::pob_calc::Calc;

pub fn run(
    config: &Config,
    cache_dir: &Path,
    item: &ParsedItem,
    build: Option<PathBuf>,
    json: bool,
) -> Result<()> {
    let Some(check) =
        pricer_core::waystone::check(item, &config.waystone_avoid, &config.waystone_want)
    else {
        bail!("that isn't a waystone");
    };
    let asked = Asked::new(item, &check);
    let path = crate::trader::build_path(build.as_deref())?;
    let mut calc = Calc::start(
        &crate::pob_calc::resolve(cache_dir)?,
        &cache_dir.join("pob-calc"),
    )?;
    let main = calc.load(&path)?.skill_named(&config.pob_skill);
    let effect = MapEffect::new(&asked, &calc.map_effect(&asked.runs, main)?)
        .map_err(|e| anyhow::anyhow!(e))?;
    if json {
        println!("{}", serde_json::to_string_pretty(&effect)?);
        return Ok(());
    }
    for l in &effect.lines {
        println!("{}: {} -> {} {}", l.label, l.before, l.after, l.change);
    }
    if let Some(kill) = &effect.kill {
        println!(
            "Kills with {}: {kill}",
            effect.skill.as_deref().unwrap_or("your skill")
        );
    }
    println!();
    for (row, e) in check.rows.iter().zip(&effect.rows) {
        println!("{}{}", if e.hurts { "HURTS  " } else { "" }, row.text);
        if !e.text.is_empty() {
            println!("       {}", e.text);
        }
    }
    Ok(())
}
