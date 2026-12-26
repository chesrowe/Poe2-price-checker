//! Whole price checks against mock servers for both sites.

use pricer_core::estimate::Confidence;
use pricer_core::{Config, ListingStatus, ParsedItem};
use pricer_net::NetError;
use pricer_net::pricer::{Check, Endpoints, NinjaQuote, Pricer, TradeQuote};
use pricer_net::trade::Bearer;
use wiremock::matchers::{body_string_contains, header, method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const NINJA_LEAGUES: &str = "/poe2/api/economy/leagues";
const EXCHANGE: &str = "/poe2/api/economy/exchange/current/overview";
const UNIQUES: &str = "/poe2/api/economy/stash/current/item/overview";
const SEARCH: &str = "/api/trade2/search/poe2/Standard";
const SECURABLE: &str = r#""status":{"option":"securable"}"#;
const AVAILABLE: &str = r#""status":{"option":"available"}"#;

fn fixture(dir: &str, name: &str) -> String {
    let path = format!("{}/../../fixtures/{dir}/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// A JSON answer, with roomy rate limits as the trade site sends them, so
/// the limiter's cautious start doesn't slow the tests.
fn json(body: impl Into<String>) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .set_body_raw(body.into(), "application/json")
        .insert_header("X-Rate-Limit-Rules", "Ip")
        .insert_header("X-Rate-Limit-Ip", "8:10:60")
        .insert_header("X-Rate-Limit-Ip-State", "1:10:0")
}

fn item(text: &str) -> ParsedItem {
    pricer_core::parse(text).unwrap()
}

fn rare() -> ParsedItem {
    item(&fixture("items", "ee2_rare_item.txt"))
}

struct Sites {
    trade: MockServer,
    ninja: MockServer,
    cache: tempfile::TempDir,
}

impl Sites {
    async fn new() -> Self {
        Self {
            trade: MockServer::start().await,
            ninja: MockServer::start().await,
            cache: tempfile::tempdir().unwrap(),
        }
    }

    fn pricer(&self) -> Pricer {
        self.pricer_with(|_| {})
    }

    /// A pricer with the test's own changes to the default config.
    fn pricer_with(&self, change: impl FnOnce(&mut Config)) -> Pricer {
        let mut config = Config {
            contact_email: "tester@example.com".into(),
            ..Config::default()
        };
        change(&mut config);
        let endpoints = Endpoints {
            trade: self.trade.uri(),
            ninja: self.ninja.uri(),
        };
        Pricer::new(&config, self.cache.path(), &endpoints).unwrap()
    }

    /// poe.ninja tracks Standard and Early Access, and has rates for both
    /// (a divine is 908 exalted).
    async fn ninja_with_rates(&self) {
        Mock::given(method("GET"))
            .and(path(NINJA_LEAGUES))
            .respond_with(json(fixture("http/ninja", "leagues.json")))
            .expect(1)
            .mount(&self.ninja)
            .await;
        Mock::given(method("GET"))
            .and(path(EXCHANGE))
            .and(query_param("type", "Currency"))
            .respond_with(json(fixture("http/ninja", "exchange_currency.json")))
            .expect(1)
            .mount(&self.ninja)
            .await;
    }

    /// The trade site: the stat list and one search of 12 results.
    async fn trade_search(&self) {
        Mock::given(method("GET"))
            .and(path("/api/trade2/data/stats"))
            .respond_with(json(fixture("http/trade", "stats.json")))
            .expect(1)
            .mount(&self.trade)
            .await;
        Mock::given(method("POST"))
            .and(path(SEARCH))
            .respond_with(json(fixture("http/trade", "search.json")))
            .expect(1)
            .mount(&self.trade)
            .await;
    }

    /// The first ten results come from three sellers, so the last two are fetched too.
    async fn trade_fetches(&self) {
        Mock::given(method("GET"))
            .and(path_regex("^/api/trade2/fetch/a1,a2,.*,a10$"))
            .respond_with(json(fixture("http/trade", "fetch.json")))
            .expect(1)
            .mount(&self.trade)
            .await;
        let second = r#"{"result":[
            {"id":"a11","listing":{"indexed":"2026-12-10T19:00:00Z","account":{"name":"Third#1"},"price":{"type":"~price","amount":2,"currency":"exalted"}},"item":{"ilvl":82}},
            {"id":"a12","listing":{"indexed":"2026-12-10T19:00:00Z","account":{"name":"Fourth#1"},"price":{"type":"~price","amount":1,"currency":"divine"}},"item":{"ilvl":79}}]}"#;
        Mock::given(method("GET"))
            .and(path("/api/trade2/fetch/a11,a12"))
            .respond_with(json(second))
            .expect(1)
            .mount(&self.trade)
            .await;
    }
}

fn ninja_quote(check: Check) -> NinjaQuote {
    match check {
        Check::Ninja(q) => *q,
        Check::Trade(q) => panic!(
            "expected a poe.ninja price, got a trade search: {:?}",
            q.note
        ),
    }
}

fn trade_quote(check: Check) -> TradeQuote {
    match check {
        Check::Trade(q) => *q,
        Check::Ninja(q) => panic!("expected a trade search, got poe.ninja's {q:?}"),
    }
}

#[tokio::test]
async fn currency_is_priced_by_poe_ninja_and_a_second_check_costs_nothing() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    let pricer = sites.pricer().with_league("Early Access");
    let chaos = item(
        "Item Class: Stackable Currency\nRarity: Currency\nChaos Orb\n--------\nStack Size: 4/20\n",
    );

    let quote = ninja_quote(pricer.check(&chaos).await.unwrap());
    assert_eq!(quote.overview, "Currency");
    assert_eq!(quote.league, "Early Access");
    assert_eq!(quote.price.value, 0.1971);
    assert_eq!(
        quote.each.to_string(),
        "179 ex",
        "0.1971 div at 908 ex a div"
    );
    assert_eq!(
        quote.stack.unwrap().to_string(),
        "716 ex",
        "four of them: 0.79 div, under one, so in exalted"
    );
    assert_eq!(
        pricer.requests_sent(),
        2,
        "the league list and the currency overview"
    );

    let again = ninja_quote(pricer.check(&chaos).await.unwrap());
    assert_eq!(again.each, quote.each);
    assert_eq!(pricer.requests_sent(), 2, "the second check sent nothing");
    // A new run reads poe.ninja's answers from disk too.
    let later = sites.pricer().with_league("Early Access");
    ninja_quote(later.check(&chaos).await.unwrap());
    assert_eq!(
        later.requests_sent(),
        0,
        "the league list and the overview are on disk"
    );
}

#[tokio::test]
async fn a_rune_is_found_in_the_runes_overview() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .and(query_param("type", "Runes"))
        .respond_with(json(fixture("http/ninja", "exchange_runes.json")))
        .expect(1)
        .mount(&sites.ninja)
        .await;
    let pricer = sites.pricer().with_league("Early Access");
    let rune = item(
        "Item Class: Socketable\nRarity: Currency\nGreater Robust Rune\n--------\nStack Size: 1/10\n",
    );
    let quote = ninja_quote(pricer.check(&rune).await.unwrap());
    assert_eq!(
        (quote.overview, quote.price.name.as_str(), quote.stack_size),
        ("Runes", "Greater Robust Rune", 1)
    );
    assert!(quote.stack.is_none());
}

#[tokio::test]
async fn socketables_found_in_an_item_are_priced_one_overview_request_each() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .and(query_param("type", "Runes"))
        .respond_with(json(fixture("http/ninja", "exchange_runes.json")))
        .expect(1)
        .mount(&sites.ninja)
        .await;
    let pricer = sites.pricer().with_league("Early Access");
    let names = ["Perfect Iron Rune", "Greater Robust Rune", "No Such Rune"].map(String::from);
    let prices = pricer.socketable_prices(&names).await;
    assert_eq!(prices.len(), 3);
    assert!(prices[0].is_some() && prices[1].is_some(), "{prices:?}");
    assert!(prices[2].is_none());
}

#[tokio::test]
async fn a_rare_is_searched_fetched_and_summed_up() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    sites.trade_search().await;
    sites.trade_fetches().await;
    let pricer = sites.pricer().with_league("Standard");

    let quote = trade_quote(pricer.check(&rare()).await.unwrap());
    assert_eq!(quote.search_id, "Ab3dE9fG");
    assert_eq!(
        quote.url,
        "https://www.pathofexile.com/trade2/search/poe2/Standard/Ab3dE9fG"
    );
    assert_eq!(quote.note, None, "rares never ask poe.ninja for a price");
    assert!(quote.dropped.is_empty());
    assert!(!quote.widened, "12 instant-buyout results are enough");
    let s = &quote.summary;
    assert_eq!(s.total, 12);
    let shown: Vec<String> = s
        .listings
        .iter()
        .map(|l| l.shown.as_ref().unwrap().to_string())
        .collect();
    assert_eq!(
        shown,
        ["2 ex", "3 ex", "358 ex", "1 div"],
        "converted, sorted, the unpriced one left out"
    );
    assert_eq!(s.lowest.as_ref().unwrap().to_string(), "2 ex");
    let e = s.estimate.as_ref().unwrap();
    assert_eq!(
        (e.fast.to_string(), e.fair.to_string(), e.sellers),
        ("3 ex".to_owned(), "3 ex".to_owned(), 4)
    );
    assert_eq!(e.confidence, Confidence::Low, "{:?}", e.why);
    // leagues and the currency overview; the stat list, one search, two fetches.
    assert_eq!(pricer.requests_sent(), 6);

    let again = trade_quote(pricer.check(&rare()).await.unwrap());
    let prices = |q: &TradeQuote| {
        q.summary
            .listings
            .iter()
            .map(|l| l.shown.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(prices(&again), prices(&quote));
    assert_eq!(
        pricer.requests_sent(),
        6,
        "the second identical check sent nothing"
    );
}

/// A fetch answer: one listing for each `(id, account)`, all at 5 exalted.
fn fetch_answer(listings: &[(String, String)]) -> String {
    let rows: Vec<String> = listings
        .iter()
        .map(|(id, account)| {
            format!(
                r#"{{"id":"{id}","listing":{{"account":{{"name":"{account}"}},"price":{{"amount":5,"currency":"exalted"}}}},"item":{{}}}}"#
            )
        })
        .collect();
    format!(r#"{{"result":[{}]}}"#, rows.join(","))
}

#[tokio::test]
async fn fetching_goes_on_until_ten_sellers_are_found() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/stats"))
        .respond_with(json(fixture("http/trade", "stats.json")))
        .mount(&sites.trade)
        .await;
    let ids: Vec<String> = (1..=25).map(|i| format!("r{i}")).collect();
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(json(format!(
            r#"{{"id":"many","result":{},"total":25}}"#,
            serde_json::to_string(&ids).unwrap()
        )))
        .mount(&sites.trade)
        .await;
    // Each batch holds two listings from each of five sellers.
    for (batch, sellers) in [
        (0, ["a", "b", "c", "d", "e"]),
        (1, ["f", "g", "h", "i", "j"]),
    ] {
        let listed: Vec<(String, String)> = ids[batch * 10..batch * 10 + 10]
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), sellers[i / 2].to_owned()))
            .collect();
        Mock::given(method("GET"))
            .and(path(format!(
                "/api/trade2/fetch/{}",
                ids[batch * 10..batch * 10 + 10].join(",")
            )))
            .respond_with(json(fetch_answer(&listed)))
            .expect(1)
            .mount(&sites.trade)
            .await;
    }
    Mock::given(method("GET"))
        .and(path_regex("^/api/trade2/fetch/r21,"))
        .respond_with(json(r#"{"result":[]}"#))
        .expect(0)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");

    let quote = trade_quote(pricer.check(&rare()).await.unwrap());
    assert_eq!(
        quote.summary.listings.len(),
        10,
        "ten sellers after two batches, one row each; the third batch isn't fetched"
    );
}

#[tokio::test]
async fn a_search_that_finds_nothing_is_tried_once_without_its_lowest_tier_mod() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    // Without the stat list every matched stat is searched.
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/stats"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&sites.trade)
        .await;
    // Instant buyout finds nothing, so it is widened; that finds nothing too,
    // so the lowest-tier mod is dropped.
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(SECURABLE))
        .respond_with(json(r#"{"id":"none","result":[],"total":0}"#))
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(AVAILABLE))
        .respond_with(json(r#"{"id":"none2","result":[],"total":0}"#))
        .up_to_n_times(1)
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(AVAILABLE))
        .respond_with(json(r#"{"id":"some","result":["b1"],"total":1}"#))
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/fetch/b1"))
        .and(query_param("query", "some"))
        .respond_with(json(
            r#"{"result":[{"id":"b1","listing":{"account":{"name":"A#1"},"price":{"amount":5,"currency":"exalted"}},"item":{}}]}"#,
        ))
        .expect(1)
        .mount(&sites.trade)
        .await;
    // The full search (`quick_mods = false`): the bow's top mods are its
    // DPS alone, which has no tier to drop.
    let all_mods = |c: &mut Config| c.quick_mods = false;
    let pricer = sites.pricer_with(all_mods).with_league("Standard");
    let mut config = Config::default();
    all_mods(&mut config);
    let full = pricer_core::query::build(
        &rare(),
        &pricer_core::query::QueryOptions::from_config(&config, None),
    );

    let quote = trade_quote(pricer.check(&rare()).await.unwrap());
    assert_eq!(quote.search_id, "some");
    assert!(quote.widened);
    assert_eq!(
        quote.dropped,
        ["Adds 9 to 13 Cold Damage"],
        "the mod of the highest tier number"
    );
    let enabled = |p: &pricer_core::query::QueryPlan| p.stats.iter().filter(|s| s.enabled).count();
    assert_eq!(enabled(&quote.plan), enabled(&full) - 1);
    assert_eq!(quote.summary.lowest.unwrap().to_string(), "5 ex");
}

/// Top mods (`pricer_core::quick`, the default): the bow (three flat
/// elemental prefixes, T1 accuracy, light radius) is searched by its
/// elemental DPS alone, in one search, which finds enough not to need a
/// second.
#[tokio::test]
async fn a_rare_is_searched_by_its_top_mods_in_one_search() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/stats"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(SECURABLE))
        .and(body_string_contains("\"edps\""))
        .respond_with(json(
            r#"{"id":"top","result":["t1","t2","t3","t4","t5"],"total":5}"#,
        ))
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/fetch/t1,t2,t3,t4,t5"))
        .respond_with(json(
            r#"{"result":[{"id":"t1","listing":{"account":{"name":"A#1"},"price":{"amount":5,"currency":"exalted"}},"item":{}}]}"#,
        ))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");
    let quote = trade_quote(pricer.check(&rare()).await.unwrap());
    assert_eq!(quote.search_id, "top");
    assert!(!quote.widened);
    assert!(quote.plan.stats.iter().all(|s| !s.enabled), "no mod lines");
    assert_eq!(
        quote.plan.selection,
        Some(pricer_core::quick::Selection::Top)
    );
    let searches = sites
        .trade
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == SEARCH)
        .count();
    assert_eq!(searches, 1);
}

#[tokio::test]
async fn few_instant_buyout_results_widen_the_search_to_available() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/stats"))
        .respond_with(json(fixture("http/trade", "stats.json")))
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(SECURABLE))
        .respond_with(json(
            r#"{"id":"few","result":["c1","c2","c3","c4"],"total":4}"#,
        ))
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(AVAILABLE))
        .respond_with(json(r#"{"id":"more","result":["b1"],"total":1}"#))
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/fetch/b1"))
        .and(query_param("query", "more"))
        .respond_with(json(
            r#"{"result":[{"id":"b1","listing":{"account":{"name":"A#1"},"price":{"amount":5,"currency":"exalted"}},"item":{}}]}"#,
        ))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");

    let quote = trade_quote(pricer.check(&rare()).await.unwrap());
    assert!(quote.widened);
    assert_eq!(quote.plan.status, ListingStatus::Available);
    assert_eq!(quote.search_id, "more", "the wider search's results");
    assert!(quote.dropped.is_empty(), "the wider search found something");
    assert_eq!(quote.summary.lowest.unwrap().to_string(), "5 ex");
}

#[tokio::test]
async fn a_unique_missing_from_poe_ninja_is_searched_by_name() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    Mock::given(method("GET"))
        .and(path(UNIQUES))
        .and(query_param("type", "UniqueAccessories"))
        .respond_with(json(fixture("http/ninja", "stash_unique_empty.json")))
        .expect(1)
        .mount(&sites.ninja)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/stats"))
        .respond_with(json(fixture("http/trade", "stats.json")))
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(r#""name":"Headhunter""#))
        .respond_with(json(r#"{"id":"hh","result":[],"total":0}"#))
        .expect(2)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");
    let headhunter = item(&fixture("items", "unique_corrupted_headhunter.txt"));

    let quote = trade_quote(pricer.check(&headhunter).await.unwrap());
    assert_eq!(
        quote.note.as_deref(),
        Some("not priced on poe.ninja (Standard)")
    );
    assert_eq!(quote.summary.total, 0);
    assert!(quote.widened, "instant buyout, then available");
    assert!(
        quote.dropped.is_empty(),
        "a unique's search has no stat to drop"
    );
    assert!(quote.summary.listings.is_empty());
}

#[tokio::test]
async fn an_unidentified_unique_lists_the_uniques_it_could_be_with_their_prices() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    // Hand-written: two of the three uniques on a Gold Ring are priced
    // (in divines, as poe.ninja's unique overviews are).
    let rings = r#"{"core":{"primary":"divine"},"lines":[
        {"name":"Perandus Seal","baseType":"Gold Ring","primaryValue":0.01,"listingCount":40},
        {"name":"Andvarius","baseType":"Gold Ring","primaryValue":2.5,"listingCount":12},
        {"name":"Headhunter","baseType":"Heavy Belt","primaryValue":90,"listingCount":30}]}"#;
    Mock::given(method("GET"))
        .and(path(UNIQUES))
        .and(query_param("type", "UniqueAccessories"))
        .respond_with(json(rings))
        .expect(1)
        .mount(&sites.ninja)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/stats"))
        .respond_with(json(fixture("http/trade", "stats.json")))
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(json(r#"{"id":"un","result":[],"total":0}"#))
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");
    let ring = item(&fixture("items", "unidentified_unique_ring.txt"));

    let quote = trade_quote(pricer.check(&ring).await.unwrap());
    let could_be: Vec<(&str, Option<String>, Option<u32>)> = quote
        .could_be
        .iter()
        .map(|c| {
            (
                c.name.as_str(),
                c.price.as_ref().map(ToString::to_string),
                c.listing_count,
            )
        })
        .collect();
    assert_eq!(
        could_be,
        [
            ("Andvarius", Some("2.5 div".to_owned()), Some(12)),
            ("Perandus Seal", Some("9.08 ex".to_owned()), Some(40)),
            ("Ventor's Gamble", None, None),
        ],
        "dearest first; one poe.ninja doesn't price comes last"
    );
}

/// A unique overview in another primary currency than the Currency
/// overview's (each is kept an hour on its own, so a switch on poe.ninja's
/// side mixes them): its values are converted, not taken as the Currency
/// overview's primary. Fifth audit, finding 8.
#[tokio::test]
async fn an_unidentified_unique_s_prices_are_converted_from_their_own_currency() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    // The rates are in divines (908 ex each); these are in exalted.
    let rings = r#"{"core":{"primary":"exalted"},"lines":[
        {"name":"Perandus Seal","baseType":"Gold Ring","primaryValue":9.08,"listingCount":40},
        {"name":"Ventor's Gamble","baseType":"Gold Ring","primaryValue":454,"listingCount":5},
        {"name":"Andvarius","baseType":"Gold Ring","primaryValue":2270,"listingCount":12}]}"#;
    Mock::given(method("GET"))
        .and(path(UNIQUES))
        .and(query_param("type", "UniqueAccessories"))
        .respond_with(json(rings))
        .expect(1)
        .mount(&sites.ninja)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/stats"))
        .respond_with(json(fixture("http/trade", "stats.json")))
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(json(r#"{"id":"un","result":[],"total":0}"#))
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");
    let ring = item(&fixture("items", "unidentified_unique_ring.txt"));

    let quote = trade_quote(pricer.check(&ring).await.unwrap());
    let could_be: Vec<(&str, Option<String>)> = quote
        .could_be
        .iter()
        .map(|c| (c.name.as_str(), c.price.as_ref().map(ToString::to_string)))
        .collect();
    assert_eq!(
        could_be,
        [
            ("Andvarius", Some("2.5 div".to_owned())),
            ("Ventor's Gamble", Some("454 ex".to_owned())),
            ("Perandus Seal", Some("9.08 ex".to_owned())),
        ]
    );
}

#[tokio::test]
async fn a_league_poe_ninja_doesnt_track_goes_to_the_trade_site() {
    let sites = Sites::new().await;
    Mock::given(method("GET"))
        .and(path(NINJA_LEAGUES))
        .respond_with(json(fixture("http/ninja", "leagues.json")))
        .expect(1)
        .mount(&sites.ninja)
        .await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&sites.ninja)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/trade2/search/poe2/My%20League%20(PL123)"))
        .respond_with(json(r#"{"id":"pl","result":[],"total":0}"#))
        .expect(2)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("My League (PL123)");
    let chaos = item(
        "Item Class: Stackable Currency\nRarity: Currency\nChaos Orb\n--------\nStack Size: 1/20\n",
    );
    let quote = trade_quote(pricer.check(&chaos).await.unwrap());
    assert_eq!(
        quote.note.as_deref(),
        Some("poe.ninja doesn't track the league \"My League (PL123)\"")
    );
}

/// poe.ninja down (a 503 for its league list) is said as such, not as a
/// league it doesn't track. Fifth audit, finding 15.
#[tokio::test]
async fn poe_ninja_down_is_said_as_such() {
    let sites = Sites::new().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&sites.ninja)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(json(r#"{"id":"c","result":[],"total":0}"#))
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");
    let chaos = item(
        "Item Class: Stackable Currency\nRarity: Currency\nChaos Orb\n--------\nStack Size: 1/20\n",
    );
    let quote = trade_quote(pricer.check(&chaos).await.unwrap());
    let note = quote.note.unwrap_or_default();
    assert!(note.starts_with("poe.ninja unavailable"), "{note}");
    assert!(note.contains("503"), "{note}");
    let tab = pricer_core::market::tab("Ritual").unwrap();
    let err = pricer.market(tab).await.unwrap_err();
    // (It failed a moment ago, so it isn't asked again yet.)
    assert!(
        matches!(err, pricer_net::NetError::FailedRecently { .. }),
        "{err:?}"
    );
}

/// The widened search (as "available") refused: the listings instant
/// buyout found are still shown, with why it wasn't widened. Fifth audit,
/// finding 17.
#[tokio::test]
async fn a_refused_second_search_keeps_what_the_first_found() {
    let sites = Sites::new().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&sites.ninja)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/stats"))
        .respond_with(json(fixture("http/trade", "stats.json")))
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(SECURABLE))
        .respond_with(json(r#"{"id":"s1","result":["a1","a2","a3"],"total":3}"#))
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(AVAILABLE))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("Retry-After", "30")
                .insert_header("X-Rate-Limit-Policy", "trade-search-request-limit")
                .insert_header("X-Rate-Limit-Rules", "Ip")
                .insert_header("X-Rate-Limit-Ip", "100:10:60")
                .insert_header("X-Rate-Limit-Ip-State", "101:10:30"),
        )
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/fetch/a1,a2,a3"))
        .respond_with(json(fixture("http/trade", "fetch.json")))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");
    let quote = trade_quote(pricer.check(&rare()).await.unwrap());
    assert!(!quote.widened);
    assert!(!quote.summary.listings.is_empty());
    let note = quote.note.unwrap_or_default();
    assert!(
        note.contains("blocked") || note.contains("rate limited"),
        "{note}"
    );
}

#[tokio::test]
async fn without_poe_ninja_prices_stay_as_listed() {
    let sites = Sites::new().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&sites.ninja)
        .await;
    sites.trade_search().await;
    sites.trade_fetches().await;
    let pricer = sites.pricer().with_league("Standard");
    let quote = trade_quote(pricer.check(&rare()).await.unwrap());
    let listed: Vec<String> = quote
        .summary
        .listings
        .iter()
        .map(|l| l.price.to_string())
        .collect();
    assert_eq!(listed, ["3 ex", "2 c", "2 ex", "1 div"], "the site's order");
    assert!(quote.summary.listings.iter().all(|l| l.shown.is_none()));
    assert_eq!(quote.summary.estimate, None, "mixed currencies, no rates");
}

#[tokio::test]
async fn the_challenge_league_is_the_default() {
    let sites = Sites::new().await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/leagues"))
        .respond_with(json(
            r#"{"result":[{"id":"Standard"},{"id":"Hardcore"},{"id":"HC Rise of the Abyssal"},{"id":"Rise of the Abyssal"}]}"#,
        ))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer();
    assert_eq!(pricer.league().await.unwrap(), "Rise of the Abyssal");
    assert_eq!(
        pricer.league().await.unwrap(),
        "Rise of the Abyssal",
        "asked once"
    );

    let config = Config {
        contact_email: "tester@example.com".into(),
        league: "Hardcore".into(),
        ..Config::default()
    };
    let endpoints = Endpoints {
        trade: sites.trade.uri(),
        ninja: sites.ninja.uri(),
    };
    let pricer = Pricer::new(&config, sites.cache.path(), &endpoints).unwrap();
    assert_eq!(
        pricer.league().await.unwrap(),
        "Hardcore",
        "the config's league wins"
    );
}

#[test]
fn no_pricer_without_a_contact() {
    let dir = tempfile::tempdir().unwrap();
    let err = Pricer::new(&Config::default(), dir.path(), &Endpoints::default())
        .err()
        .unwrap();
    assert_eq!(err, NetError::NoContact);
}

#[tokio::test]
async fn a_stock_minimum_goes_into_the_bulk_request_and_none_is_any() {
    let sites = Sites::new().await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/static"))
        .respond_with(json(fixture("http/trade", "static.json")))
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/trade2/exchange/poe2/Standard"))
        .and(body_string_contains(r#""minimum":50"#))
        .respond_with(json(fixture("http/trade", "exchange_recorded.json")))
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/trade2/exchange/poe2/Standard"))
        .respond_with(json(fixture("http/trade", "exchange_recorded.json")))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");
    let chaos = item(
        "Item Class: Stackable Currency\nRarity: Currency\nChaos Orb\n--------\nStack Size: 4/20\n",
    );
    pricer.bulk(&chaos, Some(50)).await.unwrap();
    // 0 is "any": no minimum in the request (the second mock answers it).
    pricer.bulk(&chaos, Some(0)).await.unwrap();
}

#[tokio::test]
async fn bulk_offers_take_one_exchange_request_paid_in_the_other_currencies() {
    let sites = Sites::new().await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/static"))
        .respond_with(json(fixture("http/trade", "static.json")))
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/trade2/exchange/poe2/Standard"))
        .and(body_string_contains(
            r#""status":{"option":"online"},"have":["exalted","divine"],"want":["chaos"]"#,
        ))
        .respond_with(
            json(fixture("http/trade", "exchange_recorded.json"))
                .insert_header("X-Rate-Limit-Policy", "trade-exchange-request-limit"),
        )
        .expect(1)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");
    let chaos = item(
        "Item Class: Stackable Currency\nRarity: Currency\nChaos Orb\n--------\nStack Size: 4/20\n",
    );

    let quote = pricer.bulk(&chaos, None).await.unwrap();
    assert_eq!(quote.book.want, "chaos");
    assert_eq!(quote.book.total, 34);
    let currencies: Vec<&str> = quote
        .book
        .groups
        .iter()
        .map(|g| g.currency.as_str())
        .collect();
    assert_eq!(currencies, ["exalted", "divine"]);
    assert!(
        quote
            .url
            .ends_with("/trade2/exchange/poe2/Standard/RecordedExchangeQuery"),
        "{}",
        quote.url
    );
    // Asked again within five minutes: the answer is reused.
    pricer.bulk(&chaos, None).await.unwrap();
    assert_eq!(
        pricer.requests_sent(),
        2,
        "the static list and one exchange"
    );

    let unknown = item("Item Class: Stackable Currency\nRarity: Currency\nOrb of Nothing\n");
    assert!(matches!(
        pricer.bulk(&unknown, None).await,
        Err(NetError::NotExchanged { .. })
    ));
}

/// "poe.ninja doesn't track this league", read from an old list while
/// poe.ninja was down, isn't remembered for the Pricer's life: once
/// poe.ninja lists the league, it is used. Sixth audit, finding 4.
#[tokio::test]
async fn a_league_poe_ninja_lists_later_is_seen() {
    use pricer_net::cache::{DiskCache, DiskEntry};
    use std::time::{Duration, SystemTime};
    let sites = Sites::new().await;
    // An answer from two hours ago, without the new league; poe.ninja is down.
    DiskCache::new(sites.cache.path().join("ninja"))
        .put(
            "leagues",
            &DiskEntry {
                body: r#"[{"id":"Standard","name":"Standard"}]"#.into(),
                etag: None,
                fetched_at: SystemTime::now() - Duration::from_secs(7200),
            },
        )
        .unwrap();
    Mock::given(method("GET"))
        .and(path(NINJA_LEAGUES))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(1)
        .mount(&sites.ninja)
        .await;
    let pricer = sites.pricer().with_league("Brand New");
    let tab = &pricer_core::market::TABS[0];
    let first = pricer.market(tab).await;
    assert!(
        matches!(first, Err(NetError::NoNinjaLeague { .. })),
        "{first:?}"
    );
    // Ten minutes on (the failure note gone); poe.ninja is back and lists it.
    std::fs::remove_file(sites.cache.path().join("ninja").join("failures.json")).unwrap();
    Mock::given(method("GET"))
        .and(path(NINJA_LEAGUES))
        .respond_with(json(
            r#"[{"id":"Standard","name":"Standard"},{"id":"Brand New","name":"Brand New"}]"#,
        ))
        .mount(&sites.ninja)
        .await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(json(fixture("http/ninja", "exchange_currency.json")))
        .mount(&sites.ninja)
        .await;
    let second = pricer.market(tab).await;
    assert_eq!(second.map(|q| q.league).ok().as_deref(), Some("Brand New"));
}

/// PoB's weighted search for a slot, least weight 30.
fn weighted_query() -> serde_json::Value {
    serde_json::json!({
        "status": {"option": "securable"},
        "stats": [
            {"type": "weight", "value": {"min": 30}, "filters": [
                {"id": "explicit.stat_3299347043", "value": {"weight": 1.5}}
            ]},
            {"type": "and", "filters": []},
            {"type": "not", "filters": []}
        ],
        "filters": {"type_filters": {"filters": {"category": {"option": "armour.helmet"}}}}
    })
}

fn ids(prefix: &str, n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("{prefix}{i}")).collect()
}

fn search_answer(id: &str, ids: &[String], total: u64) -> String {
    serde_json::json!({ "id": id, "result": ids, "total": total }).to_string()
}

/// A fetch answer for `ids`, each with a weighted sum.
fn weighted_fetch(ids: &[String], top: f64) -> String {
    let result: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            serde_json::json!({
                "id": id,
                "listing": {"account": {"name": format!("S{i}#1")}, "price": {"type": "~price", "amount": 1, "currency": "divine"}},
                "item": {"rarity": "Rare", "name": "Doom Visor", "typeLine": "Hunter Hood",
                         "explicitMods": ["+80 to maximum Life"],
                         "pseudoMods": [format!("Sum: {}", top - i as f64)]}
            })
        })
        .collect();
    serde_json::json!({ "result": result }).to_string()
}

#[tokio::test]
async fn the_trader_halves_the_least_weight_when_too_few_match() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    // Weighted, sorted on its weight group, least weight 30: 3 found.
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(r#""statgroup.0":"desc""#))
        .and(body_string_contains(r#""value":{"min":30}"#))
        .respond_with(json(search_answer("q1", &ids("a", 3), 3)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    // Again at 15: 25 found.
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(r#""value":{"min":15.0"#))
        .respond_with(json(search_answer("q2", &ids("b", 25), 25)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let want = ids("b", 20);
    Mock::given(method("GET"))
        .and(path(format!("/api/trade2/fetch/{}", want[..10].join(","))))
        .respond_with(json(weighted_fetch(&want[..10], 60.0)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/trade2/fetch/{}", want[10..].join(","))))
        .respond_with(json(weighted_fetch(&want[10..], 50.0)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let found = sites
        .pricer()
        .with_league("Standard")
        .trader_search(&weighted_query(), 20, None)
        .await
        .unwrap();
    assert_eq!(found.searches, 2);
    assert_eq!(found.search_id, "q2");
    assert_eq!(found.results.len(), 20);
    assert!(found.url.ends_with("/Standard/q2"));
    assert!(found.note.is_none());
    // The rates came too, to sort by price.
    assert!(found.rates.is_some());
}

#[tokio::test]
async fn the_trader_raises_the_least_weight_of_a_capped_search_and_fills_from_it() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(r#""value":{"min":30}"#))
        .respond_with(json(search_answer("q1", &ids("a", 100), 10_000)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    // The best of the first ten weighs 90: halfway from 30 is 60.
    let first = ids("a", 10);
    Mock::given(method("GET"))
        .and(path(format!("/api/trade2/fetch/{}", first.join(","))))
        .respond_with(json(weighted_fetch(&first, 90.0)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    // At 60: too few, but no third search is needed to fill them in.
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(r#""value":{"min":60.0"#))
        .respond_with(json(search_answer("q2", &ids("b", 4), 4)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(r#""value":{"min":30.0"#))
        .respond_with(json(search_answer("q3", &ids("b", 4), 4)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let four = ids("b", 4);
    Mock::given(method("GET"))
        .and(path(format!("/api/trade2/fetch/{}", four.join(","))))
        .respond_with(json(weighted_fetch(&four, 95.0)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let found = sites
        .pricer()
        .with_league("Standard")
        .trader_search(&weighted_query(), 10, None)
        .await
        .unwrap();
    // Three searches at most: capped, raised (too few), lowered again.
    assert_eq!(found.searches, 3);
    assert_eq!(found.results.len(), 10);
    assert_eq!(found.results[0].id, "b1");
    assert_eq!(found.results[4].id, "a1");
}

#[tokio::test]
async fn the_trader_refuses_a_search_without_weights() {
    let sites = Sites::new().await;
    let query = serde_json::json!({"stats": [{"type": "and", "filters": []}]});
    let e = sites
        .pricer()
        .trader_search(&query, 20, None)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("no weighted mods"), "{e}");
}

#[tokio::test]
async fn a_search_too_complex_is_sent_again_with_fewer_mods_and_that_is_kept() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    let mut query = weighted_query();
    query["stats"][0]["filters"] = (1..=20)
        .map(|i| serde_json::json!({"id": format!("explicit.stat_{i}x"), "value": {"weight": 21 - i}}))
        .collect();
    // The heaviest 12 (no 13th), without the empty groups: too complex.
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains("stat_12x"))
        .respond_with(
            ResponseTemplate::new(400).set_body_raw(
                r#"{"error":{"code":2,"message":"Query is too complex. Please reduce the amount of filters used."}}"#,
                "application/json",
            ),
        )
        .expect(1)
        .mount(&sites.trade)
        .await;
    // Eight: found.
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains("stat_8x"))
        .respond_with(json(search_answer("q8", &ids("c", 2), 2)))
        .expect(2)
        .mount(&sites.trade)
        .await;
    let two = ids("c", 2);
    Mock::given(method("GET"))
        .and(path(format!("/api/trade2/fetch/{}", two.join(","))))
        .respond_with(json(weighted_fetch(&two, 50.0)))
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");
    let found = pricer.trader_search(&query, 2, None).await.unwrap();
    assert_eq!(found.searches, 2);
    assert_eq!(found.results.len(), 2);
    // The next starts with eight: the too-complex one isn't sent again.
    let again = pricer.trader_search(&query, 2, None).await.unwrap();
    assert_eq!(again.searches, 1);
    let requests = sites.trade.received_requests().await.unwrap();
    let bodies: Vec<String> = requests
        .iter()
        .filter(|r| r.method.as_str() == "POST")
        .map(|r| String::from_utf8_lossy(&r.body).into_owned())
        .collect();
    assert!(!bodies.iter().any(|b| b.contains("stat_13x")));
    assert!(!bodies.iter().any(|b| b.contains(r#""type":"and""#)));
}

/// A weighted query of `n` mods, heaviest first.
fn query_of(n: usize) -> serde_json::Value {
    let mut query = weighted_query();
    query["stats"][0]["filters"] = (1..=n)
        .map(|i| serde_json::json!({"id": format!("explicit.stat_{i}x"), "value": {"weight": 100 - i}}))
        .collect();
    query
}

#[tokio::test]
async fn signed_in_the_trader_searches_and_fetches_with_the_bearer_and_every_mod() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    // All 20 of PoB's mods: a signed-in search isn't trimmed to 12.
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(header("authorization", "Bearer at-trade"))
        .and(body_string_contains("stat_20x"))
        .respond_with(json(search_answer("qs", &ids("s", 12), 12)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let twelve = ids("s", 12);
    Mock::given(method("GET"))
        .and(path(format!(
            "/api/trade2/fetch/{}",
            twelve[..10].join(",")
        )))
        .and(header("authorization", "Bearer at-trade"))
        .respond_with(json(weighted_fetch(&twelve[..10], 60.0)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("GET"))
        .and(path(format!(
            "/api/trade2/fetch/{}",
            twelve[10..].join(",")
        )))
        .and(header("authorization", "Bearer at-trade"))
        .respond_with(json(weighted_fetch(&twelve[10..], 50.0)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let bearer = Bearer::new("at-trade");
    let found = sites
        .pricer()
        .with_league("Standard")
        .with_sign_in_anywhere()
        .trader_search(&query_of(20), 12, Some(&bearer))
        .await
        .unwrap();
    assert_eq!(found.results.len(), 12);
    // Nothing else (the rates) went signed in.
    let ninja = sites.ninja.received_requests().await.unwrap();
    assert!(
        ninja
            .iter()
            .all(|r| !r.headers.contains_key("authorization"))
    );
}

#[tokio::test]
async fn a_stand_in_never_gets_the_sign_in() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(json(search_answer("qa", &ids("n", 5), 5)))
        .mount(&sites.trade)
        .await;
    let five = ids("n", 5);
    Mock::given(method("GET"))
        .and(path(format!("/api/trade2/fetch/{}", five.join(","))))
        .respond_with(json(weighted_fetch(&five, 60.0)))
        .mount(&sites.trade)
        .await;
    let bearer = Bearer::new("at-trade");
    let found = sites
        .pricer()
        .with_league("Standard")
        .trader_search(&weighted_query(), 5, Some(&bearer))
        .await
        .unwrap();
    assert_eq!(found.results.len(), 5);
    let requests = sites.trade.received_requests().await.unwrap();
    assert!(!requests.is_empty());
    assert!(
        requests
            .iter()
            .all(|r| !r.headers.contains_key("authorization"))
    );
}

/// The Trader's uniques: one search by name, the cheapest few fetched in
/// one go; one the site doesn't know is "none for sale", other refusals are
/// errors (the Trader stops there).
#[tokio::test]
async fn a_uniques_listings_take_one_search_and_one_fetch() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    let query = |name: &str| {
        serde_json::json!({ "name": name, "type": "Felt Cap", "stats": [],
            "status": { "option": "securable" } })
    };
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains("Goldrim"))
        .and(body_string_contains(r#""sort":{"price":"asc"}"#))
        .respond_with(json(search_answer("qu", &ids("u", 9), 9)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    for (name, message) in [("Unheard", "Unknown item name"), ("Odd", "Invalid query")] {
        Mock::given(method("POST"))
            .and(path(SEARCH))
            .and(body_string_contains(name))
            .respond_with(ResponseTemplate::new(400).set_body_raw(
                format!(r#"{{"error":{{"code":2,"message":"{message}"}}}}"#),
                "application/json",
            ))
            .mount(&sites.trade)
            .await;
    }
    let five = ids("u", 5);
    Mock::given(method("GET"))
        .and(path(format!("/api/trade2/fetch/{}", five.join(","))))
        .respond_with(json(weighted_fetch(&five, 60.0)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");
    let found = pricer.unique_listings(&query("Goldrim"), 5).await.unwrap();
    assert_eq!((found.results.len(), found.total), (5, 9));
    assert!(found.url.ends_with("/Standard/qu"));
    assert!(found.rates.is_some());
    let none = pricer.unique_listings(&query("Unheard"), 5).await.unwrap();
    assert_eq!((none.results.len(), none.total), (0, 0));
    assert!(pricer.unique_listings(&query("Odd"), 5).await.is_err());
}

/// The upgrade watch sends one search, whatever comes back: too few aren't
/// searched for again, and "too complex" only makes the next one smaller.
#[tokio::test]
async fn the_upgrade_watch_never_searches_twice_in_a_look() {
    let sites = Sites::new().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(
            json(search_answer("q1", &ids("a", 2), 2))
                .insert_header("X-Rate-Limit-Policy", "trade-search-request-limit")
                .insert_header("X-Rate-Limit-Rules", "Ip")
                .insert_header("X-Rate-Limit-Ip", "10:10:60")
                .insert_header("X-Rate-Limit-Ip-State", "6:10:0"),
        )
        .expect(1)
        .mount(&sites.trade)
        .await;
    let two = ids("a", 2);
    Mock::given(method("GET"))
        .and(path(format!("/api/trade2/fetch/{}", two.join(","))))
        .respond_with(json(weighted_fetch(&two, 60.0)))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");
    let found = pricer
        .watch_search(&weighted_query(), false, None)
        .await
        .unwrap();
    assert_eq!(found.result, two);
    let listings = pricer
        .watch_fetch(&found.id, &found.result, false, None)
        .await
        .unwrap();
    assert_eq!(listings.len(), 2);
    // The site counts 6 of 10 used: a price check's three still fit, but
    // the watch's next search isn't sent into the room left for them.
    let e = pricer
        .watch_search(&serde_json::json!({ "name": "Goldrim" }), true, None)
        .await
        .unwrap_err();
    assert!(matches!(e, pricer_net::NetError::RateLimited { .. }), "{e}");
}

/// A ring for the flip finder: three good mods, for `price` exalted.
fn flip_ring(id: &str, price: f64) -> serde_json::Value {
    let mods = [
        ("+110 to maximum Life", "P1"),
        ("+42% to Fire Resistance", "S1"),
        ("18% increased Rarity of Items found", "S1"),
    ]
    .map(|(text, tier)| {
        serde_json::json!({ "description": text, "mods": [{ "name": text, "tier": tier }] })
    });
    serde_json::json!({
        "id": id,
        "listing": {
            "account": { "name": format!("{id}#1") }, "fee": 9,
            "price": { "type": "~price", "amount": price, "currency": "exalted" },
        },
        "item": {
            "rarity": "Rare", "name": "Doom Loop", "baseType": "Ruby Ring",
            "typeLine": "Ruby Ring", "ilvl": 80, "identified": true, "explicitMods": mods,
        }
    })
}

/// A flip takes two looks, each of one search and one fetch: the first finds
/// a cheap ring, the second what its like asks (a divine is 908 exalted).
/// With only a price check's room left, a third sends nothing.
#[tokio::test]
async fn the_flip_finder_leaves_room_for_a_price_check() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/stats"))
        .respond_with(json(fixture("http/trade", "stats.json")))
        .mount(&sites.trade)
        .await;
    let likes = ids("b", 5);
    let search = |id: &str, found: &[String], used: u32| {
        json(search_answer(id, found, found.len() as u64))
            .insert_header("X-Rate-Limit-Policy", "trade-search-request-limit")
            .insert_header("X-Rate-Limit-Rules", "Ip")
            .insert_header("X-Rate-Limit-Ip", "10:10:60")
            .insert_header("X-Rate-Limit-Ip-State", format!("{used}:10:0"))
    };
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains("3days"))
        .and(body_string_contains(SECURABLE))
        .respond_with(search("hunt", &["cheap".to_owned()], 5))
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(SECURABLE))
        .respond_with(search("like", &likes, 8))
        .with_priority(9)
        .expect(1)
        .mount(&sites.trade)
        .await;
    let fetch =
        |rings: Vec<serde_json::Value>| json(serde_json::json!({ "result": rings }).to_string());
    Mock::given(method("GET"))
        .and(path("/api/trade2/fetch/cheap"))
        .respond_with(fetch(vec![flip_ring("cheap", 100.0)]))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let dearer = likes.iter().enumerate();
    Mock::given(method("GET"))
        .and(path(format!("/api/trade2/fetch/{}", likes.join(","))))
        .respond_with(fetch(
            dearer
                .map(|(i, id)| flip_ring(id, 2000.0 + 100.0 * i as f64))
                .collect(),
        ))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");
    let look = |watch, now| pricer.flip_look(watch, "1 divine", "1 divine", None, now);
    let (watch, first) = look(pricer_core::flips::Watch::default(), 1000).await;
    assert!(!first.unwrap().unwrap().new);
    assert!(watch.finds.is_empty());
    let (watch, second) = look(watch, 1100).await;
    assert!(second.unwrap().unwrap().new);
    let [find] = &watch.finds[..] else {
        panic!("{:?}", watch.finds)
    };
    assert_eq!(find.listing.id, "cheap");
    assert_eq!(find.others.len(), 3);
    // Sold for 95% of 2000.
    assert!((find.gain - 1800.0).abs() < 1.0, "{}", find.gain);
    // 8 of 10 used: a price check's three wouldn't fit any more.
    let (after, third) = look(watch.clone(), 1200).await;
    let e = third.unwrap_err();
    assert!(matches!(e, NetError::RateLimited { .. }), "{e}");
    assert_eq!(after.finds, watch.finds, "what was found stays");
    assert_eq!(after.looks, 2, "it wasn't a look");
}

/// The currency list asks poe.ninja for a few items' pages, each kept, and
/// the trade site for nothing.
#[tokio::test]
async fn currency_flips_come_from_poe_ninja_alone() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .and(query_param("type", "Ritual"))
        .respond_with(json(fixture("http/ninja", "exchange_ritual.json")))
        .mount(&sites.ninja)
        .await;
    let details = "/poe2/api/economy/exchange/current/details";
    let page = serde_json::json!({
        "item": { "id": "chaos", "name": "Chaos Orb" },
        "pairs": [
            { "id": "divine", "rate": 0.1, "volumePrimaryValue": 5000 },
            { "id": "exalted", "rate": 45.4, "volumePrimaryValue": 5000 },
        ],
    });
    Mock::given(method("GET"))
        .and(path(details))
        .and(query_param("id", "chaos-orb"))
        .respond_with(json(page.to_string()))
        .expect(1)
        .mount(&sites.ninja)
        .await;
    Mock::given(method("GET"))
        .and(path(details))
        .respond_with(json(r#"{"item":{},"pairs":[]}"#))
        .with_priority(9)
        .mount(&sites.ninja)
        .await;
    let pricer = sites.pricer().with_league("Standard");
    let first = pricer.currency_flips("").await.unwrap();
    // 45.4 exalted are half the 0.1 divine it sells for.
    let [gap] = &first.flips.gaps[..] else {
        panic!("{first:?}")
    };
    assert_eq!(&*gap.buy.currency, "exalted");
    assert!((gap.percent - 100.0).abs() < 1.0, "{}", gap.percent);
    let sent = sites.ninja.received_requests().await.unwrap().len();
    assert!(sent <= 3 + pricer_core::currency_flips::ASKED, "{sent}");
    assert_eq!(pricer.currency_flips("").await.unwrap().flips, first.flips);
    let again = sites.ninja.received_requests().await.unwrap().len();
    assert_eq!(again, sent, "kept an hour");
    assert!(sites.trade.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn an_upgrade_search_too_complex_is_smaller_the_next_time() {
    let sites = Sites::new().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(ResponseTemplate::new(400).set_body_raw(
            r#"{"error":{"code":2,"message":"Query is too complex"}}"#,
            "application/json",
        ))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer().with_league("Standard");
    let e = pricer.watch_search(&query_of(20), false, None).await;
    assert!(e.unwrap_err().to_string().contains("too complex"));
}

#[tokio::test]
async fn the_real_site_without_a_sign_in_is_refused_before_anything_is_sent() {
    let cache = tempfile::tempdir().unwrap();
    let config = Config {
        contact_email: "tester@example.com".into(),
        ..Config::default()
    };
    let pricer = Pricer::new(&config, cache.path(), &Endpoints::default()).unwrap();
    assert!(pricer.trades_on_the_real_site());
    let e = pricer
        .trader_search(&weighted_query(), 20, None)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("Character import"), "{e}");
}

#[tokio::test]
async fn the_optimizers_uniques_are_priced_in_the_display_currency() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    for (kind, body) in [
        (
            "UniqueWeapons",
            fixture("http/ninja", "stash_unique_empty.json"),
        ),
        (
            "UniqueArmours",
            r#"{"core": {"primary": "divine", "secondary": "exalted", "items": [], "rates": {}},
                "lines": [
                  {"name": "Plaguefinger", "baseType": "Leather Gloves", "primaryValue": 0.01},
                  {"name": "Plaguefinger", "baseType": "Leather Gloves", "primaryValue": 0.001,
                   "corrupted": true}]}"#
                .to_owned(),
        ),
        (
            "UniqueAccessories",
            r#"{"core": {"primary": "divine", "secondary": "exalted", "items": [], "rates": {}},
                "lines": [{"name": "Mageblood", "baseType": "Heavy Belt", "primaryValue": 300}]}"#
                .to_owned(),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(UNIQUES))
            .and(query_param("type", kind))
            .respond_with(json(body))
            .expect(1)
            .mount(&sites.ninja)
            .await;
    }
    for (kind, name, divines) in [
        ("UniqueJewels", "Megalomaniac", 2),
        ("UniqueFlasks", "Melting Maelstrom", 3),
    ] {
        Mock::given(method("GET"))
            .and(path(UNIQUES))
            .and(query_param("type", kind))
            .respond_with(json(format!(
                r#"{{"core": {{"primary": "divine", "secondary": "exalted", "items": [], "rates": {{}}}},
                    "lines": [{{"name": "{name}", "baseType": "Any", "primaryValue": {divines}}}]}}"#
            )))
            .mount(&sites.ninja)
            .await;
    }
    // The socketables, counted against a slot's budget: a rune priced
    // in divines comes in exalted; a category that fails is only missing.
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .and(query_param("type", "Runes"))
        .respond_with(json(
            r#"{"core": {"primary": "divine", "secondary": "exalted", "items": [], "rates": {}},
                "items": [{"id": "greater-iron-rune", "name": "Greater Iron Rune"}],
                "lines": [{"id": "greater-iron-rune", "primaryValue": 0.01}]}"#,
        ))
        .expect(1)
        .mount(&sites.ninja)
        .await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .and(query_param("type", "LineageSupportGems"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"core": {"primary": "divine", "rates": {}},
                "items": [{"id": "uhtreds-omen", "name": "Uhtred's Omen"}],
                "lines": [{"id": "uhtreds-omen", "primaryValue": 2}]}"#,
        ))
        .expect(1)
        .mount(&sites.ninja)
        .await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .and(query_param("type", "SoulCores"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&sites.ninja)
        .await;
    let pricer = sites.pricer().with_league("Early Access");
    let prices = pricer.unique_prices().await.unwrap();
    assert_eq!(prices.currency, "exalted");
    assert!(
        (prices.prices["Greater Iron Rune"] - 9.08).abs() < 0.01,
        "{prices:?}"
    );
    assert!(
        (prices.prices["Plaguefinger"] - 9.08).abs() < 0.01,
        "{prices:?}"
    );
    assert_eq!(prices.show(prices.prices["Mageblood"]), "300 div");
    // Lineage support gems, for the order to buy a result in.
    assert_eq!(prices.show(prices.prices["Uhtred's Omen"]), "2 div");
    // Jewels and flasks too: a slot's budget leaves out what has no price,
    // so with one no unique jewel, flask or charm was ever tried (until
    // 2026-12-24). The charms, which this poe.ninja refuses, are only
    // missing.
    assert_eq!(prices.show(prices.prices["Megalomaniac"]), "2 div");
    assert_eq!(prices.show(prices.prices["Melting Maelstrom"]), "3 div");
    // Asked again: every answer is kept.
    let again = pricer.unique_prices().await.unwrap();
    assert_eq!(again, prices);
}

/// "Travel to Hideout" sends the user's session, so it goes only to the
/// real trade site (rule 7): a Pricer whose searches go to a stand-in (an
/// overlay started with POE2_PRICER_TRADE_URL set) refuses it unsent. Only
/// a run whose live socket is a stand-in too (a scripted run, with a
/// made-up session) may send it there.
#[tokio::test]
async fn travel_never_sends_the_session_to_a_stand_in() {
    let sites = Sites::new().await;
    let listing: pricer_core::trade::FetchResult = serde_json::from_value(serde_json::json!({
        "id": "L1",
        "listing": {"fee": 12, "account": {"name": "Seller#1"},
                    "price": {"type": "~b/o", "amount": 3, "currency": "exalted"}},
        "item": {"typeLine": "Sapphire Ring"}
    }))
    .unwrap();
    let session = pricer_net::live::Session::new("0123456789abcdef").unwrap();
    let refused = sites
        .pricer()
        .travel_to_hideout(&listing, &session, false)
        .await;
    assert!(matches!(refused, Err(NetError::NotReady(_))), "{refused:?}");
    assert!(sites.trade.received_requests().await.unwrap().is_empty());

    // A listing sold in person has no hideout to travel to: refused unsent
    // even where travel may go.
    let mut in_person = listing.clone();
    in_person.listing.fee = None;
    let refused = sites
        .pricer()
        .with_live_base(sites.trade.uri())
        .travel_to_hideout(&in_person, &session, false)
        .await;
    assert!(matches!(refused, Err(NetError::NotReady(_))), "{refused:?}");
    assert!(sites.trade.received_requests().await.unwrap().is_empty());
}

/// A session the site no longer takes (logged out, lapsed) is answered as
/// if there were none: the search and fetch succeed, the listing is there,
/// only its hideout token is missing. That is the session's fault, not the
/// listing's. (Ches, 2026-12-22: every listing "sold, repriced or taken
/// down", each of them still there at its price.)
#[tokio::test]
async fn a_listing_there_without_a_token_is_not_said_to_be_gone() {
    let sites = Sites::new().await;
    let listing = serde_json::json!({
        "id": "L1",
        "listing": {"fee": 12, "account": {"name": "Seller#1"},
                    "price": {"type": "~b/o", "amount": 1, "currency": "divine"}},
        "item": {"baseType": "Parrying Dagger", "typeLine": "Parrying Dagger"}
    });
    Mock::given(method("POST"))
        .and(path_regex("^/api/trade2/search/poe2/.*"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"id": "S1", "result": ["L1"], "total": 1})),
        )
        .with_priority(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("^/api/trade2/fetch/L1$"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"result": [listing]})),
        )
        .with_priority(1)
        .mount(&sites.trade)
        .await;
    let session = pricer_net::live::Session::new("0123456789abcdef").unwrap();
    let outcome = sites
        .pricer_with(|c| c.league = "Standard".into())
        .with_live_base(sites.trade.uri())
        .travel_to_hideout(&serde_json::from_value(listing).unwrap(), &session, false)
        .await
        .unwrap();
    assert_eq!(outcome, pricer_core::hideout::Outcome::NoToken);
    let sent = sites.trade.received_requests().await.unwrap();
    assert!(
        sent.iter().all(|r| !r.url.path().ends_with("/whisper")),
        "nothing to press without a token"
    );
}

/// A Kalguuran gem for the Market: one anonymous search by the site's own
/// spelling and one fetch; the tab then shows the kept price. A gem
/// poe.ninja lists costs the trade site nothing.
#[tokio::test]
async fn a_kalguuran_gem_is_one_search_and_one_fetch_then_on_the_tab() {
    use pricer_core::kalguuran::{FILE, KIND, Scan};
    let sites = Sites::new().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .and(query_param("type", "LineageSupportGems"))
        .respond_with(json(
            r#"{"core":{"primary":"divine","secondary":"chaos","rates":{},"items":[]},
                "items":[{"id":"olroths-hubris","name":"Olroth's Hubris"}],
                "lines":[{"id":"olroths-hubris","primaryValue":2.0}]}"#,
        ))
        .mount(&sites.ninja)
        .await;
    sites.ninja_with_rates().await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/items"))
        .respond_with(json(
            r#"{"result":[{"id":"gem","entries":[{"type":"Fragments of the Past"}]}]}"#,
        ))
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(r#""type":"Fragments of the Past""#))
        .respond_with(json(r#"{"id":"Q1","total":40,"result":["a","b","c"]}"#))
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/fetch/a,b,c"))
        .respond_with(json(
            r#"{"result":[
                {"id":"a","listing":{"account":{"name":"A"},"price":{"type":"~price","amount":4,"currency":"exalted"}},"item":{}},
                {"id":"b","listing":{"account":{"name":"B"},"price":{"type":"~price","amount":6,"currency":"exalted"}},"item":{}},
                {"id":"c","listing":{"account":{"name":"C"}},"item":{}}
            ]}"#,
        ))
        .expect(1)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer_with(|c| c.league = "Standard".into());
    let none = std::time::Duration::ZERO;

    let (_, listed) = pricer.price_gem("Olroth's Hubris", none).await.unwrap();
    assert_eq!(listed, None, "poe.ninja lists it");
    let (league, price) = pricer
        .price_gem("Fragments Of The Past", none)
        .await
        .unwrap();
    let price = price.unwrap();
    assert_eq!((league.as_str(), price.listings), ("Standard", 40));
    assert!((price.exalted.unwrap() - 4.0).abs() < 1e-9, "{price:?}");

    let mut scan = Scan::default();
    scan.record("Standard", &league, "Fragments Of The Past", price);
    std::fs::write(
        sites.cache.path().join(FILE),
        serde_json::to_vec(&scan).unwrap(),
    )
    .unwrap();
    let tab = pricer_core::market::tab(KIND).unwrap();
    let quote = pricer.market(tab).await.unwrap();
    let names: Vec<_> = quote.board.rows.iter().map(|r| r.name.as_str()).collect();
    // Among the other rewards, dearest first.
    let at = |name: &str| names.iter().position(|n| *n == name).unwrap();
    assert!(at("10x Divine Orb") < at("Olroth's Hubris"));
    assert!(at("Olroth's Hubris") < at("Divine Orb"));
    assert!(at("Divine Orb") < at("Fragments Of The Past"));
    let status = quote.rewards.unwrap();
    assert!(!status.gems.unpriced.is_empty());
    // The stand-in answers for Currency and the gems alone: the tab still
    // opens, and says what it couldn't get.
    assert!(
        status.unavailable.iter().any(|k| k == "Omens"),
        "{status:?}"
    );
}

/// A refused item list is asked for once, not again for every gem (seen in
/// the harness run of 2026-12-22: 32 asks), and the gems are priced anyway.
#[tokio::test]
async fn a_refused_item_list_isnt_asked_for_with_every_gem() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/items"))
        .respond_with(ResponseTemplate::new(404))
        .expect(1)
        .mount(&sites.trade)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(json(r#"{"id":"Q1","total":0,"result":[]}"#))
        .expect(2)
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer_with(|c| c.league = "Standard".into());
    for gem in ["Skyfall", "Leylines"] {
        let (_, price) = pricer
            .price_gem(gem, std::time::Duration::ZERO)
            .await
            .unwrap();
        assert_eq!(price.unwrap().exalted, None);
    }
}

/// The shop helper's read: one seller's listings, each checked to be that
/// seller's, and what couldn't be read counted (never taken for sold).
#[tokio::test]
async fn a_shop_is_only_the_seller_s_and_a_failed_fetch_is_counted() {
    let sites = Sites::new().await;
    let ids: Vec<String> = (0..12).map(|i| format!("i{i}")).collect();
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(body_string_contains(r#""account":{"input":"Me#1"}"#))
        .respond_with(json(
            serde_json::json!({"id": "Q1", "total": 12, "result": ids}).to_string(),
        ))
        // Read again, it is asked again: an answer from memory would show
        // what has sold since as still there.
        .expect(2)
        .mount(&sites.trade)
        .await;
    // Nine of the user's and one that isn't.
    let first: Vec<_> = (0..10)
        .map(|i| {
            let seller = if i == 3 { "Them#2" } else { "me#1" };
            serde_json::json!({"id": format!("i{i}"), "listing": {"account": {"name": seller}}, "item": {}})
        })
        .collect();
    Mock::given(method("GET"))
        .and(path(format!("/api/trade2/fetch/{}", ids[..10].join(","))))
        .respond_with(json(serde_json::json!({ "result": first }).to_string()))
        .expect(2)
        .mount(&sites.trade)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/fetch/i10,i11"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer_with(|c| c.league = "Standard".into());
    let shop = pricer
        .shop("Me#1", std::time::Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(shop.listings.len(), 9);
    assert_eq!((shop.total, shop.others, shop.missing), (12, 1, 2));
    assert!(shop.stopped.is_some());
    let again = pricer.shop("Me#1", std::time::Duration::ZERO).await;
    assert_eq!(again.unwrap().listings.len(), 9);
}

/// An item of the user's own is priced by the others' listings, never by
/// its own asking price, and with none but its own it is searched for less
/// strictly, as one nothing is like.
#[tokio::test]
async fn an_own_listing_isn_t_priced_by_itself() {
    let sites = Sites::new().await;
    sites.ninja_with_rates().await;
    let listing = |id: &str, seller: &str, ask: f64| {
        serde_json::json!({
            "id": id,
            "listing": {
                "indexed": "2026-12-01T10:00:00Z",
                "account": { "name": seller, "online": { "league": "Standard" } },
                "price": { "amount": ask, "currency": "exalted" },
                "fee": 9,
            },
            "item": {
                "name": "Dread Loop", "typeLine": "Ruby Ring", "baseType": "Ruby Ring",
                "rarity": "Rare", "ilvl": 80,
                "explicitMods": ["+80 to maximum Life", "+30% to Fire Resistance"],
            },
        })
    };
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(json(r#"{"id":"Q1","total":6,"result":["a","b","c"]}"#))
        .mount(&sites.trade)
        .await;
    let answer = serde_json::json!({ "result": [
        listing("a", "Me#1", 1.0),
        listing("b", "B#2", 40.0),
        listing("c", "C#3", 40.0),
    ]});
    Mock::given(method("GET"))
        .and(path("/api/trade2/fetch/a,b,c"))
        .respond_with(json(answer.to_string()))
        .mount(&sites.trade)
        .await;
    let pricer = sites.pricer_with(|c| c.league = "Standard".into());
    let own: pricer_core::trade::FetchResult =
        serde_json::from_value(listing("a", "Me#1", 1.0)).unwrap();
    let (worth, url) = pricer.shop_worth(&own).await.unwrap();
    let worth = worth.unwrap();
    assert!((worth.fair - 40.0).abs() < 1e-6, "{worth:?}");
    assert!((worth.fast - 40.0).abs() < 1e-6, "{worth:?}");
    assert!(url.unwrap().ends_with("Q1"));
}
