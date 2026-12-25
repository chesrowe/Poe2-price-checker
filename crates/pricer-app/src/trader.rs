//! `poe2-pricer trader`: Path of Building's Trader from the command line,
//! as the Trader window does it: the build's slots, PoB's weighted search
//! for one, and with `--search` the listings found, scored by PoB.

use std::path::{Path, PathBuf};

use anyhow::Result;
use pricer_core::Config;
use pricer_core::trader::{self, Augments, SearchOptions};

#[cfg_attr(not(windows), allow(dead_code))]
/// The Trader's options from the config (and `--status`).
pub fn options(config: &Config, status: Option<&str>) -> SearchOptions {
    SearchOptions {
        status: status
            .map(str::to_owned)
            .unwrap_or_else(|| status_of(config.listing_status).to_owned()),
        weights: trader::parse_weights(&config.trader_weights),
        corrupted: true,
        mirrored: false,
        augments: Augments::CopyCurrent,
        max_price: None,
        max_price_type: None,
        max_level: None,
        weapon_set: None,
        rotation: None,
        jewel: None,
        kind: None,
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
/// The trade site's name for a listing status.
pub fn status_of(status: pricer_core::ListingStatus) -> &'static str {
    use pricer_core::ListingStatus as S;
    match status {
        S::Securable => "securable",
        S::Available => "available",
        S::Online => "online",
        S::Any => "any",
    }
}

pub struct Request {
    pub config: Config,
    pub cache_dir: PathBuf,
    pub file: Option<PathBuf>,
    pub slot: Option<String>,
    pub search: bool,
    pub listings: Option<usize>,
    pub status: Option<String>,
    /// `--weights`: in place of the config's `trader_weights`.
    pub weights: Option<String>,
    /// `--weapon-set`: the weapon set to list, search and score in.
    pub weapon_set: Option<u8>,
    /// `--rotation`: which kept rotation RotationDPS plays out.
    pub rotation: Option<String>,
    /// `--jewel`: the kind of jewel to look for in a jewel socket.
    pub jewel: Option<trader::JewelKind>,
    /// `--kind`: the kind of item to look for in an off-hand.
    pub kind: Option<String>,
    pub json: bool,
}

/// The build file: `--file`, else the one the panel uses.
pub(crate) fn build_path(file: Option<&Path>) -> Result<PathBuf> {
    if let Some(f) = file {
        return Ok(f.to_owned());
    }
    let mut watched = crate::pob::Watched::default();
    watched.current(&crate::pob::place());
    match watched.path() {
        Some(p) => Ok(p.to_owned()),
        None => anyhow::bail!(
            "{}{}",
            watched.problem.unwrap_or_default(),
            crate::pob::CLI_NO_BUILD
        ),
    }
}

#[cfg(windows)]
pub fn run(req: Request) -> Result<()> {
    use anyhow::Context;
    use pricer_core::trader::{Found, score_text, sorted};
    use pricer_net::pricer::Pricer;

    let path = build_path(req.file.as_deref())?;
    let dir = crate::pob_calc::resolve(&req.cache_dir)?;
    let mut calc = crate::pob_calc::Calc::start(&dir, &req.cache_dir.join("pob-calc"))?;
    let main = calc.load(&path)?.skill_named(&req.config.pob_skill);
    let mut info = calc.trader(main, req.weapon_set)?;
    // The build's kept skill rotation: offered as "RotationDPS", and what
    // that weight plays out (the overlay's Trader does the same).
    let rotation =
        crate::pob_calc::kept_rotation_of(&req.cache_dir, &path, req.rotation.as_deref());
    info.rotations = crate::pob_calc::rotation_choices(&req.cache_dir, &path);
    if !info.rotations.is_empty() {
        info.stats.push(trader::rotation_choice());
    }
    let Some(slot) = req.slot else {
        if req.json {
            println!("{}", serde_json::to_string_pretty(&info)?);
            return Ok(());
        }
        println!("build: {}", path.display());
        if let Some(skill) = info.build.main_name() {
            println!("for {skill}");
        }
        if let Some(n) = info.weapon_sets {
            println!(
                "weapon set {} of {n} (in use: {}; --weapon-set to pick)",
                info.weapon_set.unwrap_or(1),
                info.weapon_set_in_use.unwrap_or(1)
            );
            if let Some(note) = info.weapon_set_note(req.weapon_set) {
                println!("{note}");
            }
        }
        for s in &info.slots {
            println!(
                "  {:<14} {}{}{}",
                s.slot,
                s.item.as_deref().unwrap_or("(empty)"),
                match s.jewel.as_ref().and_then(|j| j.near.as_ref()) {
                    Some(near) => format!("  ({}, near {near})", s.name()),
                    None => String::new(),
                },
                match &s.hand {
                    Some(h) => format!("  (--kind: {})", h.kinds.join(", ")),
                    None => String::new(),
                }
            );
        }
        if !info.rotations.is_empty() {
            let names: Vec<String> = info
                .rotations
                .iter()
                .map(|r| {
                    if r.kills {
                        format!("{} (enemies die)", r.name)
                    } else if let Some(s) = r.fight {
                        format!("{} (a {s:.0} s fight)", r.name)
                    } else {
                        r.name.clone()
                    }
                })
                .collect();
            println!("rotations (--rotation): {}", names.join(", "));
        }
        let stats: Vec<&str> = info.stats.iter().map(|s| s.stat.as_str()).collect();
        println!("\nstats to weigh (trader_weights): {}", stats.join(", "));
        return Ok(());
    };
    let mut options = options(&req.config, req.status.as_deref());
    if let Some(w) = &req.weights {
        options.weights = trader::parse_weights(w);
    }
    options.weapon_set = req.weapon_set;
    options.rotation = req.rotation.clone();
    options.jewel = req.jewel;
    options.kind = req.kind.clone();
    let started = std::time::Instant::now();
    let query = calc
        .trade_query(&slot, &options, main, rotation.as_ref())
        .context("Path of Building's search")?;
    // The mods every search must have (`trader_required`).
    let query = trader::with_required(&query, &trader::parse_required(&req.config.trader_required));
    eprintln!(
        "PoB weighed {} mods for {slot} in {:.1}s (least sum {})",
        query["stats"][0]["filters"]
            .as_array()
            .map_or(0, |f| f.len()),
        started.elapsed().as_secs_f64(),
        trader::min_weight(&query)
    );
    if !req.search {
        println!("{}", serde_json::to_string_pretty(&query)?);
        return Ok(());
    }
    let pricer = Pricer::new(&req.config, &req.cache_dir, &crate::check::endpoints())
        .context("can't search the trade site")?;
    let want = req.listings.unwrap_or(req.config.trader_listings as usize);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let found = runtime.block_on(async {
        // The real site takes these only signed in (PoB's sign-in, with trade).
        let bearer = if pricer.trades_on_the_real_site() {
            Some(
                crate::pob_import::trade_bearer(req.config.contact().unwrap_or(""), &req.cache_dir)
                    .await?,
            )
        } else {
            None
        };
        anyhow::Ok(pricer.trader_search(&query, want, bearer.as_ref()).await?)
    })?;
    let mut list: Vec<Found> = found.results.into_iter().map(Found::new).collect();
    let texts: Vec<String> = list.iter().map(|f| f.text.clone()).collect();
    let scores = calc.trade_score(&slot, &texts, &options, main, rotation.as_ref())?;
    for (f, s) in list.iter_mut().zip(scores) {
        f.scored(s);
    }
    let order = sorted(&list, trader::SortBy::StatValue, found.rates.as_ref());
    if req.json {
        let ordered: Vec<&Found> = order.iter().map(|&i| &list[i]).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "url": found.url, "total": found.total, "searches": found.searches,
                "note": found.note, "listings": ordered,
            }))?
        );
        return Ok(());
    }
    println!(
        "{} found ({} searches): {}",
        found.total, found.searches, found.url
    );
    if let Some(note) = &found.note {
        println!("({note})");
    }
    for i in order {
        let f = &list[i];
        let price = f
            .result
            .listing
            .price
            .as_ref()
            .map(|p| format!("{} {}", p.amount, p.currency))
            .unwrap_or_else(|| "no price".into());
        let score = match &f.score {
            Some(s) if s.error.is_some() => s.error.clone().unwrap_or_default(),
            Some(s) => s.score.map(score_text).unwrap_or_default(),
            None => String::new(),
        };
        println!("  {:>8}  {:<36} {price}", score, f.title());
    }
    let sent = pricer.requests_sent();
    eprintln!("({sent} requests sent)");
    Ok(())
}

#[cfg(not(windows))]
pub fn run(req: Request) -> Result<()> {
    let path = build_path(req.file.as_deref())?;
    let _ = (
        req.config,
        req.slot,
        req.search,
        req.listings,
        req.status,
        req.weights,
        req.weapon_set,
        req.rotation,
        req.jewel,
        req.kind,
        req.json,
    );
    anyhow::bail!(
        "the Trader needs Path of Building's calculations, which need Windows (build {}, cache {})",
        path.display(),
        req.cache_dir.display()
    )
}
