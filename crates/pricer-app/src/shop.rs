//! `poe2-pricer shop`: the user's own items for sale, as the trade site
//! lists them (`pricer_core::shop`). For agents, like the rest of the
//! command line, and the first proof that a shop can be read at all.

use std::fmt::Write as _;
use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};
use pricer_core::Config;
use pricer_core::price::{age_text, listing_age};
use pricer_core::shop::Reading;
use pricer_net::NetError;
use pricer_net::pricer::{Pricer, ShopQuote};

/// The pause before each request after the first: the overlay's own pace for
/// the shop. The published limits would allow more, but collectors at 2 to
/// 7 s drew 600 s penalties from a limit GGG doesn't publish (2026-12-19),
/// and so did the flip finder's 16th search at 10 s (2026-12-26). It blocks
/// the player's own price checks too.
const PAUSE: Duration = Duration::from_secs(30);

/// [`PAUSE`]; none against a stand-in, which has no limits to be gentle
/// with.
pub fn pause() -> Duration {
    if crate::check::trade_is_a_stand_in() {
        Duration::ZERO
    } else {
        PAUSE
    }
}

/// Whether a failed price check says something of the item alone (the site
/// is up and refused the search made for it), so that the others are still
/// worth asking about.
pub fn about_the_item(e: &NetError) -> bool {
    match e {
        NetError::Api { .. } | NetError::NotExchanged { .. } => true,
        // 403 blocks the app and 429 counts its requests, whatever was asked.
        NetError::Status { status, .. } => {
            (400..500).contains(status) && ![401, 403, 429].contains(status)
        }
        _ => false,
    }
}

/// Lists `account`'s items; the signed-in account's when none is given.
pub fn run(
    config: &Config,
    cache_dir: &Path,
    account: Option<String>,
    league: Option<String>,
    price: bool,
    json: bool,
) -> Result<()> {
    let Some(account) = account.or_else(|| signed_in_account(cache_dir)) else {
        bail!(
            "whose shop? Name the account (--account Name#1234), or sign in to GGG under Settings > Character import"
        );
    };
    let mut pricer = Pricer::new(config, cache_dir, &crate::check::endpoints())
        .context("can't read the shop")?;
    if let Some(league) = league {
        pricer = pricer.with_league(league);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let shop = runtime.block_on(pricer.shop(&account, pause()))?;
    if price {
        // As the Market's tab does it, one at a time and as slowly. An item
        // the site refuses is listed with why; any other failure would meet
        // the next item too, so it ends the pricing, and what was priced by
        // then is still printed.
        let mut failed = std::collections::HashMap::new();
        let now = SystemTime::now();
        let mut kept = pricer_core::shop::Shop::default();
        kept.update(
            Reading {
                listings: shop.listings.clone(),
                missing: shop.missing,
                divine: shop.divine,
            },
            now,
        );
        for (i, (listing, _)) in shop.listings.iter().enumerate() {
            if i > 0 && !pause().is_zero() {
                std::thread::sleep(pricer_core::kalguuran::PAUSE);
            }
            match runtime.block_on(pricer.shop_worth(listing)) {
                Ok((worth, url)) => kept.priced(&listing.id, worth, url, now),
                Err(e) => {
                    failed.insert(listing.id.clone(), e.to_string());
                    if !about_the_item(&e) {
                        break;
                    }
                }
            }
        }
        let judged: Vec<_> = kept
            .judged(now)
            .into_iter()
            .map(|(item, judged)| {
                serde_json::json!({
                    "title": item.title(),
                    "ask": item.ask,
                    "worth": item.worth.clone().flatten(),
                    "verdict": judged.verdict,
                    "suggest": judged.suggest,
                    "url": item.url,
                    "failed": failed.get(&item.listing.id),
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&judged)?);
    } else if json {
        println!("{}", serde_json::to_string_pretty(&shop)?);
    } else {
        print!("{}", describe(&shop, &account, SystemTime::now()));
    }
    eprintln!("({} requests sent)", pricer.requests_sent());
    Ok(())
}

/// The account's name, as GGG gave it with the sign-in: so nobody has to
/// type it, and it can't be mistyped into somebody else's shop.
#[cfg(windows)]
pub fn signed_in_account(cache_dir: &Path) -> Option<String> {
    crate::pob_import::account_name(cache_dir)
}

/// The sign-in is kept with Windows' own encryption, so only there.
#[cfg(not(windows))]
pub fn signed_in_account(_cache_dir: &Path) -> Option<String> {
    None
}

fn describe(shop: &ShopQuote, account: &str, now: SystemTime) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{account} in {}: {} for sale, {} read, {} missing, {} of other sellers",
        shop.league,
        shop.total,
        shop.listings.len(),
        shop.missing,
        shop.others
    );
    if let Some(why) = &shop.stopped {
        let _ = writeln!(out, "  stopped early: {why}");
    }
    for (l, _) in &shop.listings {
        let price = l.listing.price.as_ref().map_or_else(
            || "no price".to_owned(),
            |p| format!("{} {}", p.amount, p.currency),
        );
        let age = listing_age(l.listing.indexed.as_deref(), now).map_or("?".into(), age_text);
        // A fee is what marks an instant buyout.
        let how = if l.listing.fee.is_some() {
            "instant"
        } else {
            "in person"
        };
        let _ = writeln!(
            out,
            "  {price:>16}  {age:>4}  {how:<9}  {}",
            l.item.details().title
        );
    }
    out
}
