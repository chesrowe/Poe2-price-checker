//! Live checks against the real servers: `#[ignore]`, so they run only by hand.
//!
//! ```text
//! POE2_PRICER_CONTACT=you@example.com cargo test -p pricer-net --test live -- --ignored --nocapture
//! ```
//!
//! Each sends a handful of requests at most, inside both sites' limits.

use pricer_core::Config;
use pricer_core::query::{QueryOptions, build};
use pricer_net::cache::DiskCache;
use pricer_net::ninja::{self, NinjaClient};
use pricer_net::trade::{self, HttpTradeClient, TradeClient};

fn contact() -> String {
    std::env::var("POE2_PRICER_CONTACT")
        .expect("set POE2_PRICER_CONTACT to the email to send in the User-Agent")
}

fn league() -> String {
    std::env::var("POE2_PRICER_LEAGUE").unwrap_or_else(|_| "Standard".into())
}

#[tokio::test]
#[ignore = "talks to poe.ninja"]
async fn poe_ninja_answers() {
    let dir = tempfile::tempdir().unwrap();
    let ninja = NinjaClient::new(&contact(), ninja::BASE_URL, DiskCache::new(dir.path())).unwrap();
    let leagues = ninja.leagues().await.unwrap();
    println!(
        "poe.ninja leagues: {:?}",
        leagues.value.iter().map(|l| &l.name).collect::<Vec<_>>()
    );
    let currency = ninja.exchange(&league(), "Currency").await.unwrap();
    println!(
        "{} currency lines in {}",
        currency.value.lines.len(),
        league()
    );
}

#[tokio::test]
#[ignore = "talks to the trade site"]
async fn the_trade_site_searches_and_fetches() {
    let trade = HttpTradeClient::new(&contact(), trade::BASE_URL, None).unwrap();
    let leagues = trade.leagues().await.unwrap();
    println!(
        "trade leagues: {:?}",
        leagues.iter().map(|l| &l.id).collect::<Vec<_>>()
    );
    let stats = trade.stat_list().await.unwrap();
    println!("{} trade stats", stats.len());

    let item = pricer_core::parse(
        "Item Class: Bows\nRarity: Normal\nRecurve Bow\n--------\nItem Level: 80\n",
    )
    .unwrap();
    let request = build(
        &item,
        &QueryOptions::from_config(&Config::default(), Some(&stats)),
    )
    .to_request();
    let found = trade.search(&league(), &request).await.unwrap();
    println!("search {}: {} results", found.id, found.total);
    println!("{}", trade::search_page_url(&league(), &found.id));
    let listings = trade.fetch(&found.id, &found.result).await.unwrap();
    for l in &listings {
        println!("  {:?} from {}", l.listing.price, l.listing.account.name);
    }
}

/// Which search path the site takes: `SEARCH_PATH` should be the one that works.
#[tokio::test]
#[ignore = "talks to the trade site"]
async fn probe_search_paths() {
    let http = pricer_net::http::client(&contact()).unwrap();
    let body =
        r#"{"query":{"status":{"option":"online"},"type":"Recurve Bow"},"sort":{"price":"asc"}}"#;
    for path in ["api/trade2/search/poe2", "api/trade2/search"] {
        let url = format!(
            "{}/{path}/{}",
            trade::BASE_URL,
            league().replace(' ', "%20")
        );
        let response = http
            .post(&url)
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .unwrap();
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        println!(
            "{path}: HTTP {status}: {}",
            text.chars().take(160).collect::<String>()
        );
        // One request per 5 s until the server says otherwise.
        tokio::time::sleep(std::time::Duration::from_secs(6)).await;
    }
    println!("SEARCH_PATH is {:?}", trade::SEARCH_PATH);
}
