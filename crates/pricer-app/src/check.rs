//! `poe2-pricer check`: price saved item texts, as the overlay will.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};
use pricer_core::item::Rarity;
use pricer_core::price::{Money, Seller, age_text, amount_text};
use pricer_core::query::{Listed, PriceIn, QueryPlan};
use pricer_core::route::{Route, route};
use pricer_core::{Config, ParsedItem};
use pricer_net::pricer::{BulkQuote, Check, Endpoints, NinjaQuote, Pricer, TradeQuote};

/// For tests: other servers in place of the trade site and poe.ninja.
const TRADE_URL_VAR: &str = "POE2_PRICER_TRADE_URL";
const NINJA_URL_VAR: &str = "POE2_PRICER_NINJA_URL";

/// A test variable's server, if it names one (empty names none).
fn stand_in(var: &str) -> Option<String> {
    named(std::env::var(var).ok())
}

/// A variable's value as a server, without stray spaces: none when unset
/// or blank.
fn named(value: Option<String>) -> Option<String> {
    value.map(|u| u.trim().to_owned()).filter(|u| !u.is_empty())
}

/// Whether the trade site is a stand-in named in the environment.
pub fn trade_is_a_stand_in() -> bool {
    stand_in(TRADE_URL_VAR).is_some()
}

/// The two sites, or the servers the test variables name instead.
pub fn endpoints() -> Endpoints {
    let mut endpoints = Endpoints::default();
    if let Some(url) = stand_in(TRADE_URL_VAR) {
        endpoints.trade = url;
    }
    if let Some(url) = stand_in(NINJA_URL_VAR) {
        endpoints.ninja = url;
    }
    endpoints
}

/// Prints a "Market at a glance" tab.
pub fn market(
    config: &Config,
    cache_dir: &Path,
    tab: &'static pricer_core::market::Tab,
    league: Option<String>,
    json: bool,
    top: usize,
) -> Result<()> {
    let mut pricer = Pricer::new(config, cache_dir, &endpoints()).context("can't price items")?;
    if let Some(league) = league {
        pricer = pricer.with_league(league);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let quote = runtime.block_on(pricer.market(tab))?;
    if json {
        println!("{}", serde_json::to_string_pretty(&quote)?);
    } else {
        print!("{}", describe_market(&quote, top));
    }
    let sent = pricer.requests_sent();
    eprintln!(
        "({sent} {} sent)",
        if sent == 1 { "request" } else { "requests" }
    );
    Ok(())
}

pub fn describe_market(q: &pricer_net::pricer::MarketQuote, top: usize) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} on {} ({}, {})",
        q.tab.label,
        // The Kalguuran gems' prices are the overlay's own look-ups.
        if q.rewards.is_some() {
            "poe.ninja and the trade site"
        } else {
            "poe.ninja"
        },
        q.league,
        age_text(q.age)
    );
    if let Some(k) = &q.key_rates {
        let n = |v: Option<f64>| v.map_or("-".to_owned(), pricer_core::price::amount_text);
        let _ = writeln!(
            out,
            "  1 divine = {} exalted = {} chaos; 1 exalted = {} chaos",
            n(k.divine_in_exalted),
            n(k.divine_in_chaos),
            n(k.exalted_in_chaos)
        );
    }
    for r in q.board.rows.iter().take(top) {
        let change = r.change.map(|c| format!("{c:+.1}%")).unwrap_or_default();
        let thin = if r.thin { "  (rarely traded)" } else { "" };
        let _ = writeln!(
            out,
            "  {:>12}  {:>7}  {}{thin}",
            r.price.to_string(),
            change,
            r.name
        );
    }
    if q.board.rows.len() > top {
        let _ = writeln!(out, "  ... {} more", q.board.rows.len() - top);
    }
    if let Some(rewards) = &q.rewards {
        for (what, names) in [
            ("not priced yet", &rewards.gems.unpriced),
            ("none on sale", &rewards.gems.none_listed),
            ("no price on poe.ninja", &rewards.no_price),
            ("couldn't be asked for", &rewards.unavailable),
        ] {
            if !names.is_empty() {
                let _ = writeln!(out, "  {what}: {}", names.join(", "));
            }
        }
    }
    out
}

/// Prices each item in turn with one pricer, so a repeated item is answered
/// from the cache. Says, after each, how many requests it took.
pub fn run(
    config: &Config,
    cache_dir: &Path,
    items: &[(String, ParsedItem)],
    league: Option<String>,
    json: bool,
    // `Some` asks the bulk exchange too, with this stock minimum.
    bulk: Option<Option<u32>>,
) -> Result<bool> {
    let mut pricer = Pricer::new(config, cache_dir, &endpoints()).context("can't price items")?;
    crate::game_data::load_and_apply(&config.game_dir, cache_dir);
    if let Some(league) = league {
        pricer = pricer.with_league(league);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    let mut all_ok = true;
    for (source, item) in items {
        let before = pricer.requests_sent();
        let result = runtime.block_on(pricer.check(item));
        match result {
            Ok(check) if json => println!("{}", serde_json::to_string_pretty(&check)?),
            Ok(check) => print!("{}", describe(item, &check)),
            Err(e) => {
                all_ok = false;
                eprintln!("{source}: {e}");
            }
        }
        if !json && let Some(socketed) = pricer_core::socketables::identify(item) {
            let names: Vec<String> = socketed.filled.iter().map(|(n, _)| n.clone()).collect();
            let prices = runtime.block_on(pricer.socketable_prices(&names));
            print!("{}", describe_socketed(&socketed, &prices));
        }
        let stackable = matches!(route(item), Route::Exchange { .. });
        if bulk.is_some() && !stackable {
            eprintln!("{source}: not a stackable, so no bulk exchange");
        } else if let Some(minimum) = bulk {
            match runtime.block_on(pricer.bulk(item, minimum)) {
                Ok(quote) if json => println!("{}", serde_json::to_string_pretty(&quote)?),
                Ok(quote) => print!("{}", describe_bulk(&quote)),
                Err(e) => {
                    all_ok = false;
                    eprintln!("{source}: bulk exchange: {e}");
                }
            }
        }
        let sent = pricer.requests_sent() - before;
        eprintln!(
            "({sent} {} sent)",
            if sent == 1 { "request" } else { "requests" }
        );
    }
    Ok(all_ok)
}

/// What sits in an item's sockets, with poe.ninja's price of one of each.
fn describe_socketed(s: &pricer_core::socketables::Socketed, prices: &[Option<Money>]) -> String {
    let mut out = String::new();
    let empty = if s.empty > 0 {
        format!(" ({} empty)", s.empty)
    } else {
        String::new()
    };
    let _ = writeln!(out, "  sockets: {}{empty}", s.sockets);
    for ((name, n), price) in s.filled.iter().zip(prices) {
        let price = price
            .as_ref()
            .map_or("not on poe.ninja".to_owned(), |p| format!("{p} each"));
        let _ = writeln!(out, "  socketed: {n}x {name} ({price})");
    }
    if s.ambiguous {
        let _ = writeln!(out, "  (a likely guess: other socketables add up the same)");
    }
    for line in &s.unexplained {
        let _ = writeln!(out, "  rune line no socketable explains: {line}");
    }
    out
}

fn describe(item: &ParsedItem, check: &Check) -> String {
    match check {
        Check::Ninja(q) => describe_ninja(item, q),
        Check::Trade(q) => describe_trade(item, q),
    }
}

fn title(item: &ParsedItem) -> String {
    match (&item.rarity, &item.base_type) {
        (Rarity::Rare | Rarity::Unique, Some(base)) if *base != item.name => {
            format!("{}, {base}", item.name)
        }
        _ => item.name.clone(),
    }
}

fn describe_ninja(item: &ParsedItem, q: &NinjaQuote) -> String {
    let mut out = String::new();
    let count = if q.stack_size > 1 {
        format!(" x{}", q.stack_size)
    } else {
        String::new()
    };
    let age = match age_text(q.age).as_str() {
        "now" => "just fetched".to_owned(),
        age => format!("{age} old"),
    };
    let _ = writeln!(
        out,
        "{}{count}: poe.ninja ({}, {}, {age})",
        title(item),
        q.league,
        q.overview
    );
    let _ = writeln!(out, "  each     {}", q.each);
    if let Some(stack) = &q.stack {
        let _ = writeln!(out, "  stack    {stack}");
    }
    if let Some(variant) = &q.price.variant {
        let _ = writeln!(out, "  variant  {variant}");
    }
    if let Some(count) = q.price.listing_count {
        let _ = writeln!(out, "  listed   {count}");
    }
    if let Some(volume) = &q.volume {
        let _ = writeln!(out, "  volume   {volume}");
    }
    if let Some(thin) = q.price.thin() {
        let _ = writeln!(out, "  thin     {}", thin.text());
    }
    if let Some(change) = q.price.trend.as_ref().and_then(|t| t.total_change) {
        let _ = writeln!(out, "  7 days   {change:+.1}%");
    }
    out
}

fn describe_bulk(q: &BulkQuote) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "  bulk exchange ({}): {} offers  {}",
        q.league, q.book.total, q.url
    );
    if q.book.groups.is_empty() {
        let _ = writeln!(out, "    no offers in exalted, divine or chaos");
    }
    for g in &q.book.groups {
        let _ = writeln!(out, "    paid in {} ({} offers):", g.currency, g.found);
        for o in &g.offers {
            let each = Money {
                amount: o.each(),
                currency: g.currency.clone(),
            };
            let _ = writeln!(
                out,
                "      {:<10} {} for {:<5} stock {:<6} {:<7} {}",
                each.to_string(),
                amount_text(o.pay),
                amount_text(o.get),
                amount_text(o.stock),
                seller_text(o.seller),
                o.age.map(age_text).unwrap_or_default(),
            );
        }
    }
    out
}

pub(crate) fn seller_text(seller: Seller) -> &'static str {
    match seller {
        Seller::Online => "online",
        Seller::Afk => "afk",
        Seller::Offline => "offline",
    }
}

fn describe_trade(item: &ParsedItem, q: &TradeQuote) -> String {
    let mut out = String::new();
    let s = &q.summary;
    let _ = writeln!(out, "{}: trade search in {}", title(item), q.league);
    if let Some(t) = pricer_core::triage::triage(item) {
        let _ = writeln!(out, "  first look: {} ({})", t.text(), t.why);
    }
    if let Some(note) = &q.note {
        let _ = writeln!(out, "  note: {note}");
    }
    describe_plan(&mut out, &q.plan);
    if q.widened {
        let _ = writeln!(
            out,
            "  few instant-buyout listings; searched instant buyout and in person"
        );
    }
    if !q.dropped.is_empty() {
        let _ = writeln!(
            out,
            "  nothing matched every stat; searched again without: {}",
            q.dropped.join(" / ")
        );
    }
    let total = if s.inexact {
        format!("{}+", s.total)
    } else {
        s.total.to_string()
    };
    let money = |m: &Option<pricer_core::price::Money>| {
        m.as_ref().map_or("-".to_owned(), ToString::to_string)
    };
    if let Some(e) = &s.estimate {
        let worth = if e.at_least { "at least " } else { "" };
        let why = if e.why.is_empty() {
            String::new()
        } else {
            format!(": {}", e.why.join(", "))
        };
        if s.worthless {
            let _ = writeln!(
                out,
                "  worth: Trash ({} confidence{why}; {})",
                e.confidence.text(),
                e.basis()
            );
        } else {
            let _ = writeln!(
                out,
                "  worth {worth}{}, sells fast at {} ({} confidence{why}; {})",
                e.fair,
                e.fast,
                e.confidence.text(),
                e.basis()
            );
        }
    }
    let skipped = s.listings.iter().filter(|l| l.left_out.is_some()).count();
    let _ = writeln!(
        out,
        "  {total} matching; lowest {}{}",
        money(&s.lowest),
        if skipped > 0 {
            format!("; {skipped} not counted")
        } else {
            String::new()
        }
    );
    if s.worthless {
        if s.estimate.is_none() {
            let _ = writeln!(out, "  worth: Trash");
        }
        let text = pricer_core::price::worthless_text(s.worthless_why, Some(&q.plan));
        let _ = writeln!(out, "  {text}");
    }
    if s.price_fixed {
        let _ = writeln!(
            out,
            "  most in-person listings ask a token price in a lesser currency: likely price fixing"
        );
    }
    if let Some(v) = &q.base {
        let _ = writeln!(out, "  {}", v.text());
    }
    for c in &q.could_be {
        let price = c
            .price
            .as_ref()
            .map_or("not on poe.ninja".to_owned(), ToString::to_string);
        let _ = writeln!(out, "  could be: {} ({price})", c.name);
    }
    for d in &s.drivers {
        let yours = if d.on_item.is_some() {
            " (yours; the search left it out)"
        } else {
            ""
        };
        let _ = writeln!(out, "  driver: {}{yours}: {}", d.text, d.text());
    }
    for l in &s.listings {
        let shown = l.shown.as_ref().unwrap_or(&l.price).to_string();
        let age = l.age.map(age_text).unwrap_or_default();
        let ilvl = l
            .item_level
            .map(|i| format!("ilvl {i}"))
            .unwrap_or_default();
        let corrupted = if l.corrupted { "corrupted" } else { "" };
        let seller = match (l.instant, l.seller) {
            (true, _) => "instant",
            (false, Seller::Online) => "online",
            (false, Seller::Afk) => "afk",
            (false, Seller::Offline) => "offline",
        };
        let times = if l.listed_times > 1 {
            format!("x{}", l.listed_times)
        } else {
            String::new()
        };
        // The listed price only when it was in another currency.
        let listed = l
            .converted_from()
            .map(ToString::to_string)
            .unwrap_or_default();
        let versus = match l.versus.as_ref().and_then(|v| v.verdict) {
            Some(pricer_core::versus::Verdict::Better) => "better",
            Some(pricer_core::versus::Verdict::Worse) => "worse",
            Some(pricer_core::versus::Verdict::Mixed) => "mixed",
            Some(pricer_core::versus::Verdict::Same) => "same",
            None => "",
        };
        let left = l
            .left_out
            .map(|w| format!(" (not counted: {})", w.text()))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "    {shown:>10}  {listed:>12}  {age:>4}  {seller:<7}  {ilvl:<8} {versus:<6} {times:<3} {corrupted}{left}"
        );
    }
    let _ = writeln!(out, "  {}", q.url);
    out
}

/// The filters a search used, one a line.
pub fn describe_plan(out: &mut String, plan: &QueryPlan) {
    for dps in plan.dps.iter().filter(|d| d.enabled) {
        let _ = writeln!(out, "  [on ] {:?} >= {}", dps.kind, dps.min);
    }
    for d in plan.defences.iter().filter(|d| d.enabled) {
        let _ = writeln!(
            out,
            "  [on ] {} at 20% quality >= {} (the item's: {})",
            d.kind.name(),
            d.min,
            d.value
        );
    }
    let numbers = [
        ("item level", plan.item_level),
        ("quality", plan.quality),
        ("gem level", plan.gem_level),
        ("area level", plan.area_level),
        ("rune sockets", plan.rune_sockets),
    ];
    for (name, f) in numbers {
        if let Some(f) = f.filter(|f| f.enabled) {
            let _ = writeln!(out, "  [on ] {name} >= {}", f.min);
        }
    }
    if plan.listed != Listed::Any {
        let _ = writeln!(out, "  [on ] listed within {}", plan.listed.label());
    }
    if plan.price_in != PriceIn::Any {
        let _ = writeln!(out, "  [on ] priced in {}", plan.price_in.label());
    }
    if plan.collapse {
        let _ = writeln!(out, "  [on ] one listing a seller");
    }
    for s in &plan.stats {
        let state = match (s.enabled, s.searchable()) {
            (true, _) => "on ",
            (false, true) => "off",
            (false, false) => "n/a",
        };
        let bound = match (s.min, s.max, s.option) {
            (_, _, Some(option)) => format!("option {option}"),
            (Some(min), None, _) => format!(">= {min}"),
            (None, Some(max), _) => format!("<= {max}"),
            (Some(min), Some(max), _) => format!("{min}..{max}"),
            (None, None, _) => String::new(),
        };
        let filler = s
            .filler
            .as_ref()
            .map_or(String::new(), |f| format!("  (filler: {})", f.why));
        let _ = writeln!(
            out,
            "  [{state}] {:<56} {bound}{filler}",
            s.text.replace('\n', " / ")
        );
        for line in s.filler.iter().flat_map(|f| &f.remove) {
            let _ = writeln!(out, "          to remove: {}", line.text);
        }
    }
    for line in &plan.unmatched {
        let _ = writeln!(out, "  [ ? ] {line}  (no matching stat)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socketables_are_listed_with_their_prices() {
        let item = pricer_core::parse(
            "Item Class: Bows\nRarity: Rare\nGale Thirst\nRider Bow\n--------\nSockets: S S \n\
             --------\nItem Level: 80\n--------\n18% increased Physical Damage (rune)\n",
        )
        .unwrap();
        let s = pricer_core::socketables::identify(&item).unwrap();
        let price = Money {
            amount: 2.0,
            currency: "exalted".into(),
        };
        let text = describe_socketed(&s, &[Some(price)]);
        assert!(text.contains("sockets: 2 (1 empty)"), "{text}");
        assert!(text.contains("socketed: 1x Greater Iron Rune (2"), "{text}");
    }

    #[test]
    fn a_blank_variable_names_no_stand_in() {
        assert_eq!(named(None), None);
        assert_eq!(named(Some(String::new())), None);
        assert_eq!(named(Some("  ".to_owned())), None);
        assert_eq!(
            named(Some("http://127.0.0.1:8765".to_owned())).as_deref(),
            Some("http://127.0.0.1:8765")
        );
        assert_eq!(
            named(Some(" http://127.0.0.1:8765\n".to_owned())).as_deref(),
            Some("http://127.0.0.1:8765"),
            "stray spaces would make every URL unparsable"
        );
    }
}
