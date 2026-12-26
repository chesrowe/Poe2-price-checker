//! `poe2-pricer flips`: the flip finder's looks by hand, for agents
//! (`pricer_core::flips` has the rules; the overlay's tab is `gui::flips`).
//! Nothing is kept: the overlay's own finds and pace stay as they are.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use pricer_core::Config;
use pricer_core::flips::Watch;
use pricer_core::upgrade_watch::Budget;
use pricer_net::pricer::Pricer;

use crate::upgrade_watch::unix_now;

pub struct Request<'a> {
    pub config: &'a Config,
    pub cache_dir: &'a Path,
    /// How many looks, one after the other; 0: the currency list instead.
    pub looks: u8,
    pub json: bool,
}

/// Looks by the config's limits, or lists the currency exchange's gaps.
pub fn run(req: &Request) -> Result<()> {
    let pricer = Pricer::new(req.config, req.cache_dir, &crate::check::endpoints())
        .context("can't look for flips")?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    if req.looks == 0 {
        let quote = runtime.block_on(pricer.currency_flips(&req.config.flip_spend))?;
        if req.json {
            println!("{}", serde_json::to_string_pretty(&quote)?);
            return Ok(());
        }
        for g in &quote.flips.gaps {
            println!(
                "{}: buy for {}, sell for {} (+{:.0}%, about {:.0} a day)",
                g.name, g.buy, g.sell, g.percent, g.daily
            );
        }
        for m in &quote.flips.moves {
            println!(
                "{}: {} now, usually {} ({:+.0}%)",
                m.name, m.now, m.usual, m.percent
            );
        }
        return Ok(());
    }
    if Budget::parse(&req.config.flip_spend).is_none() {
        bail!("set the most to spend first: --spend \"5 divine\"");
    }
    let mut watch = Watch::default();
    for i in 0..req.looks {
        // The overlay's looks are 90 s apart; a run of a few by hand may go
        // a little faster, but not at once (`crate::shop::pause` says why).
        let pause = crate::shop::pause();
        if i > 0 && pause > Duration::ZERO {
            std::thread::sleep(pause);
        }
        let (after, result) = runtime.block_on(pricer.flip_look(
            watch,
            &req.config.flip_spend,
            &req.config.flip_profit,
            None,
            unix_now(),
        ));
        watch = after;
        let Some(look) = result? else {
            eprintln!("Everything had its turn.");
            break;
        };
        if req.json {
            println!("{}", serde_json::json!({ "look": look }));
        } else {
            println!(
                "{:?} (strictness {}): {} found, {} read",
                look.what, look.level, look.total, look.fetched
            );
            // Why it came to nothing: what it asks beside what they do.
            let shown = |m: &Option<_>| {
                m.as_ref()
                    .map_or("?".to_owned(), |m: &pricer_core::price::Money| {
                        m.to_string()
                    })
            };
            let asks: Vec<_> = look.read.iter().map(|r| shown(&r.ask)).collect();
            println!("  asks {}; they ask {}", shown(&look.ask), asks.join(", "));
        }
    }
    if req.json {
        println!("{}", serde_json::json!({ "finds": watch.finds }));
    }
    for f in watch.finds.iter().filter(|_| !req.json) {
        let price = f.price().map_or_else(String::new, |p| p.to_string());
        println!(
            "{}: buy for {price}, sell for {} (makes {}; next ask {}) {}",
            f.name, f.resale, f.profit, f.next, f.url
        );
    }
    eprintln!("({} requests sent)", pricer.requests_sent());
    Ok(())
}
