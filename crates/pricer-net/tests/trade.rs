//! The trade client against a mock server: no test here reaches GGG.

use std::time::Duration;

use pricer_core::Config;
use pricer_core::hideout::Lookup;
use pricer_core::query::{QueryOptions, build};
use pricer_core::trade::TradeRequest;
use pricer_net::cache::DiskCache;
use pricer_net::live::Session;
use pricer_net::rate_limit::{Limiter, Rule};
use pricer_net::trade::{HttpTradeClient, LIMITS_FILE, Policy, TradeClient};
use pricer_net::{NetError, VERSION};
use wiremock::matchers::{body_partial_json, header, method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CONTACT: &str = "tester@example.com";
const SEARCH: &str = "/api/trade2/search/poe2/Standard";

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../fixtures/http/trade/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn json(name: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(fixture(name), "application/json")
}

/// Generous limits, so tests don't wait on the 1-per-5-s starting rule.
fn with_limits(response: ResponseTemplate, policy: &str) -> ResponseTemplate {
    response
        .insert_header("X-Rate-Limit-Policy", policy)
        .insert_header("X-Rate-Limit-Rules", "Ip")
        .insert_header("X-Rate-Limit-Ip", "100:10:60")
        .insert_header("X-Rate-Limit-Ip-State", "1:10:0")
}

/// The search a real item would send: a normal item searches by its base.
fn request(base: &str) -> TradeRequest {
    let text = format!("Item Class: Bows\nRarity: Normal\n{base}\n--------\nItem Level: 80\n");
    let item = pricer_core::parse(&text).unwrap();
    let request = build(&item, &QueryOptions::from_config(&Config::default(), None)).to_request();
    assert_eq!(request.query.type_.as_deref(), Some(base));
    request
}

fn client(server: &MockServer) -> HttpTradeClient {
    HttpTradeClient::new(CONTACT, &server.uri(), None).unwrap()
}

#[tokio::test]
async fn a_search_names_the_app_and_is_reused_for_five_minutes() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(header(
            "user-agent",
            format!("poe2-pricer/{VERSION} (contact: {CONTACT})").as_str(),
        ))
        .and(header("content-type", "application/json"))
        .and(body_partial_json(
            serde_json::json!({"query": {"type": "Recurve Bow"}}),
        ))
        .respond_with(with_limits(
            json("search.json"),
            "trade-search-request-limit",
        ))
        .expect(1)
        .mount(&server)
        .await;
    let trade = client(&server);
    let first = trade
        .search("Standard", &request("Recurve Bow"))
        .await
        .unwrap();
    assert_eq!(first.id, "Ab3dE9fG");
    assert_eq!(first.result.len(), 12);
    assert_eq!(first.total, 12);
    let again = trade
        .search("Standard", &request("Recurve Bow"))
        .await
        .unwrap();
    assert_eq!(again, first);
    assert_eq!(
        trade.requests_sent(),
        1,
        "the second search came from the cache"
    );
    assert_eq!(
        trade.wait_needed(Policy::Search),
        Duration::ZERO,
        "the server's rules replaced the 1-per-5-s start"
    );
}

#[tokio::test]
async fn leagues_with_spaces_are_encoded() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/trade2/search/poe2/Conquerors%20of%20Wraeclast"))
        .respond_with(json("search.json"))
        .expect(1)
        .mount(&server)
        .await;
    client(&server)
        .search("Conquerors of Wraeclast", &request("Recurve Bow"))
        .await
        .unwrap();
}

#[tokio::test]
async fn an_error_body_is_an_error_even_with_200() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(json("error_body.json"))
        .mount(&server)
        .await;
    let err = client(&server)
        .search("Standard", &request("Recurve Bow"))
        .await
        .unwrap_err();
    assert_eq!(
        err,
        NetError::Api {
            service: "the trade site",
            code: 2,
            message: "Invalid query".into()
        }
    );
}

#[tokio::test]
async fn a_429_blocks_the_policy_until_retry_after_without_retrying() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(
            with_limits(ResponseTemplate::new(429), "trade-search-request-limit")
                .insert_header("X-Rate-Limit-Ip-State", "101:10:60")
                .insert_header("Retry-After", "60"),
        )
        .expect(1)
        .mount(&server)
        .await;
    let trade = client(&server);
    let err = trade
        .search("Standard", &request("Recurve Bow"))
        .await
        .unwrap_err();
    // The site's own penalty, told apart from the app's pacing.
    let NetError::Penalized { retry_in, .. } = err else {
        panic!("expected Penalized, got {err:?}")
    };
    assert!(
        retry_in > Duration::from_secs(50) && retry_in <= Duration::from_secs(60),
        "{retry_in:?}"
    );
    assert_eq!(
        err.to_string(),
        "the trade site blocked requests for 59s: it counted too many; nothing more is sent until then"
    );

    // Nothing more goes out while blocked, not even a different search.
    let err = trade
        .search("Standard", &request("Short Bow"))
        .await
        .unwrap_err();
    assert!(matches!(err, NetError::Penalized { .. }), "{err:?}");
    assert_eq!(trade.requests_sent(), 1);
    // Other policies are not blocked.
    assert_eq!(trade.wait_needed(Policy::Fetch), Duration::ZERO);
}

#[tokio::test]
async fn the_next_program_knows_the_limits_this_one_used() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(
            with_limits(ResponseTemplate::new(429), "trade-search-request-limit")
                .insert_header("X-Rate-Limit-Ip-State", "101:10:600")
                .insert_header("Retry-After", "600"),
        )
        .expect(1)
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let disk = || Some(DiskCache::new(dir.path().join("trade")));
    let first = HttpTradeClient::new(CONTACT, &server.uri(), disk()).unwrap();
    first
        .search("Standard", &request("Recurve Bow"))
        .await
        .unwrap_err();
    drop(first);

    // Another `check` started at once: it sends nothing, and says how long.
    let next = HttpTradeClient::new(CONTACT, &server.uri(), disk()).unwrap();
    let err = next
        .search("Standard", &request("Short Bow"))
        .await
        .unwrap_err();
    let NetError::Penalized { retry_in, .. } = err else {
        panic!("expected Penalized, got {err:?}")
    };
    assert!(retry_in > Duration::from_secs(590), "{retry_in:?}");
    assert_eq!(next.requests_sent(), 0);

    // Another site's limits are its own.
    let other = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(json("search.json"))
        .expect(1)
        .mount(&other)
        .await;
    HttpTradeClient::new(CONTACT, &other.uri(), disk())
        .unwrap()
        .search("Standard", &request("Short Bow"))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_long_wait_is_refused_rather_than_queued() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(
            json("search.json")
                .insert_header("X-Rate-Limit-Policy", "trade-search-request-limit")
                .insert_header("X-Rate-Limit-Rules", "Ip")
                .insert_header("X-Rate-Limit-Ip", "1:30:60")
                .insert_header("X-Rate-Limit-Ip-State", "1:30:0"),
        )
        .expect(1)
        .mount(&server)
        .await;
    let trade = client(&server);
    trade
        .search("Standard", &request("Recurve Bow"))
        .await
        .unwrap();
    let err = trade
        .search("Standard", &request("Short Bow"))
        .await
        .unwrap_err();
    let NetError::RateLimited { retry_in } = err else {
        panic!("expected RateLimited, got {err:?}")
    };
    assert!(retry_in > Duration::from_secs(25), "{retry_in:?}");
}

#[tokio::test]
async fn a_challenge_page_is_reported_as_such() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(ResponseTemplate::new(403).set_body_raw(
            "<!DOCTYPE html><title>Just a moment...</title>",
            "text/html",
        ))
        .mount(&server)
        .await;
    let err = client(&server)
        .search("Standard", &request("Recurve Bow"))
        .await
        .unwrap_err();
    assert_eq!(
        err,
        NetError::Challenged {
            service: "the trade site"
        }
    );
    assert!(err.to_string().contains("challenge page"));
}

#[tokio::test]
async fn a_forbidden_json_answer_is_an_api_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(ResponseTemplate::new(403).set_body_raw(
            r#"{"error":{"code":6,"message":"Forbidden"}}"#,
            "application/json",
        ))
        .mount(&server)
        .await;
    let err = client(&server)
        .search("Standard", &request("Recurve Bow"))
        .await
        .unwrap_err();
    assert_eq!(
        err,
        NetError::Api {
            service: "the trade site",
            code: 6,
            message: "Forbidden".into()
        }
    );
}

#[tokio::test]
async fn a_fetch_asks_for_at_most_ten_and_skips_vanished_listings() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/fetch/a1,a2,a3,a4,a5,a6,a7,a8,a9,a10"))
        .and(query_param("query", "Ab3dE9fG"))
        .respond_with(with_limits(json("fetch.json"), "trade-fetch-request-limit"))
        .expect(1)
        .mount(&server)
        .await;
    let trade = client(&server);
    let ids: Vec<String> = (1..=12).map(|i| format!("a{i}")).collect();
    let results = trade.fetch("Ab3dE9fG", &ids).await.unwrap();
    assert_eq!(
        results.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["a1", "a3", "a4"]
    );

    let first = &results[0];
    let price = first.listing.price.as_ref().unwrap();
    assert_eq!(
        (price.amount, price.currency.as_str(), price.kind.as_deref()),
        (3.0, "exalted", Some("~price"))
    );
    assert_eq!(first.listing.account.name, "Seller#1234");
    assert_eq!(first.item.explicit_mods[0].text(), "+57 to Accuracy Rating");
    assert_eq!(
        results[1].item.implicit_mods[0].text(),
        "20% increased Projectile Speed"
    );
    assert!(results[1].item.corrupted);
    assert!(results[2].listing.price.is_none());

    trade.fetch("Ab3dE9fG", &ids).await.unwrap();
    assert_eq!(
        trade.requests_sent(),
        1,
        "the same fetch came from the cache"
    );
}

#[tokio::test]
async fn data_lists_are_kept_on_disk() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/stats"))
        .respond_with(json("stats.json"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/leagues"))
        .respond_with(json("leagues.json"))
        .expect(1)
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let disk = || Some(DiskCache::new(dir.path().join("trade")));

    let trade = HttpTradeClient::new(CONTACT, &server.uri(), disk()).unwrap();
    let stats = trade.stat_list().await.unwrap();
    assert_eq!(stats.len(), 3);
    assert!(stats.is_local("explicit.stat_691932474"));
    let leagues = trade.leagues().await.unwrap();
    assert_eq!(
        leagues.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(),
        ["Standard", "Hardcore"]
    );

    Mock::given(method("GET"))
        .and(path("/api/trade2/data/static"))
        .respond_with(json("static.json"))
        .expect(1)
        .mount(&server)
        .await;
    let currencies = trade.currency_list().await.unwrap();
    assert_eq!(currencies.entries.len(), 40);

    // A new run reads them from disk.
    let later = HttpTradeClient::new(CONTACT, &server.uri(), disk()).unwrap();
    assert_eq!(later.currency_list().await.unwrap().entries.len(), 40);
    assert_eq!(later.stat_list().await.unwrap().len(), 3);
    assert_eq!(later.leagues().await.unwrap().len(), 2);
    assert_eq!(later.requests_sent(), 0);
}

#[tokio::test]
async fn an_unreachable_server_is_a_network_error() {
    // Nothing listens on port 9 of localhost.
    let trade = HttpTradeClient::new(CONTACT, "http://127.0.0.1:9", None).unwrap();
    let err = trade
        .search("Standard", &request("Recurve Bow"))
        .await
        .unwrap_err();
    assert!(matches!(err, NetError::Network { .. }), "{err:?}");
}

#[tokio::test]
async fn a_slow_answer_starts_the_window_when_it_comes() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(
            json("search.json")
                .insert_header("X-Rate-Limit-Policy", "trade-search-request-limit")
                .insert_header("X-Rate-Limit-Rules", "Ip")
                .insert_header("X-Rate-Limit-Ip", "1:2:60")
                .insert_header("X-Rate-Limit-Ip-State", "1:2:0")
                .set_delay(Duration::from_millis(1500)),
        )
        .mount(&server)
        .await;
    let trade = client(&server);
    trade
        .search("Standard", &request("Recurve Bow"))
        .await
        .unwrap();
    // The site may have counted the search as late as its answer, 1.5 s
    // after it was sent: the next waits 2 s + margin from the answer, not
    // from the send (which would leave about 1.5 s).
    let wait = trade.wait_needed(Policy::Search);
    assert!(wait > Duration::from_millis(2800), "{wait:?}");
}

/// A search answer whose limits are 2 per 4 s, so a third search waits.
fn tight(response: ResponseTemplate) -> ResponseTemplate {
    response
        .insert_header("X-Rate-Limit-Policy", "trade-search-request-limit")
        .insert_header("X-Rate-Limit-Rules", "Ip")
        .insert_header("X-Rate-Limit-Ip", "2:4:60")
        .insert_header("X-Rate-Limit-Ip-State", "1:4:0")
}

#[tokio::test]
async fn a_429_that_comes_while_a_search_waits_stops_it() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(tight(json("search.json")))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(
            tight(ResponseTemplate::new(429))
                .insert_header("Retry-After", "60")
                .set_delay(Duration::from_millis(800)),
        )
        .mount(&server)
        .await;
    let trade = std::sync::Arc::new(client(&server));
    trade
        .search("Standard", &request("Recurve Bow"))
        .await
        .unwrap();
    // The second goes at once and is answered with a 429 after a while...
    let second = {
        let trade = std::sync::Arc::clone(&trade);
        tokio::spawn(async move { trade.search("Standard", &request("Short Bow")).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    // ...while the third waits its turn: when it comes, the block stops it.
    let third = trade.search("Standard", &request("Composite Bow")).await;
    assert!(
        matches!(third, Err(NetError::Penalized { .. })),
        "{third:?}"
    );
    assert!(matches!(
        second.await.unwrap(),
        Err(NetError::Penalized { .. })
    ));
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        2,
        "the waiting search was never sent"
    );
}

#[tokio::test]
async fn a_429_is_kept_even_if_its_check_was_stopped() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(
            with_limits(ResponseTemplate::new(429), "trade-search-request-limit")
                .insert_header("Retry-After", "60")
                .set_delay(Duration::from_millis(300)),
        )
        .expect(1)
        .mount(&server)
        .await;
    let trade = std::sync::Arc::new(client(&server));
    let stopped = {
        let trade = std::sync::Arc::clone(&trade);
        tokio::spawn(async move { trade.search("Standard", &request("Recurve Bow")).await })
    };
    // A new hotkey press stops the check while its request is out.
    tokio::time::sleep(Duration::from_millis(100)).await;
    stopped.abort();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let next = trade.search("Standard", &request("Short Bow")).await;
    assert!(matches!(next, Err(NetError::Penalized { .. })), "{next:?}");
}

/// A cache folder that can't be written: a 429's wait couldn't be kept for
/// the next run, which would search again during the penalty, so nothing
/// is sent (rule 4). Fifth audit, finding 4.
#[tokio::test]
async fn nothing_is_searched_when_the_limits_cant_be_kept() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(
            with_limits(ResponseTemplate::new(429), "trade-search-request-limit")
                .insert_header("Retry-After", "60"),
        )
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, "a file where the folder goes").unwrap();
    // Three runs, one after another: each a client of its own.
    for _run in 0..3 {
        let trade = HttpTradeClient::new(
            CONTACT,
            &server.uri(),
            Some(DiskCache::new(blocker.join("trade"))),
        )
        .unwrap();
        let err = trade
            .search("Standard", &request("Recurve Bow"))
            .await
            .unwrap_err();
        assert!(matches!(err, NetError::CacheUnwritable { .. }), "{err:?}");
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn two_clients_of_one_site_share_its_limits() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(
            with_limits(ResponseTemplate::new(429), "trade-search-request-limit")
                .insert_header("Retry-After", "60"),
        )
        .expect(1)
        .mount(&server)
        .await;
    // The overlay's reload makes a new client while live alerts keep the old.
    let old = client(&server);
    let new = client(&server);
    let first = old.search("Standard", &request("Recurve Bow")).await;
    assert!(
        matches!(first, Err(NetError::Penalized { .. })),
        "{first:?}"
    );
    let second = new.search("Standard", &request("Short Bow")).await;
    assert!(
        matches!(second, Err(NetError::Penalized { .. })),
        "the new client knows the block: {second:?}"
    );
}

/// A 429 on an anonymous fetch stops a live alert's token fetch too: GGG
/// counts both against `trade-fetch-request-limit` (rule 4). Sixth audit,
/// finding 1.
#[tokio::test]
async fn a_fetch_429_stops_live_token_fetches_too() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path_regex("^/api/trade2/fetch/.*"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("X-Rate-Limit-Policy", "trade-fetch-request-limit")
                .insert_header("X-Rate-Limit-Rules", "Ip")
                .insert_header("X-Rate-Limit-Ip", "12:4:60")
                .insert_header("X-Rate-Limit-Ip-State", "13:4:60")
                .insert_header("Retry-After", "60"),
        )
        .mount(&server)
        .await;
    let trade = client(&server);
    let first = trade.fetch("Q1", &["a".to_owned()]).await;
    assert!(
        matches!(first, Err(NetError::Penalized { .. })),
        "{first:?}"
    );
    let session = Session::new("0123456789abcdef").unwrap();
    let live = trade.fetch_live("Q1", "token1", &session).await;
    assert!(matches!(live, Err(NetError::Penalized { .. })), "{live:?}");
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        1,
        "the token fetch was sent during the fetch policy's penalty"
    );
}

/// And the other way: a 429 on a token fetch stops anonymous fetches.
#[tokio::test]
async fn a_token_fetch_429_stops_anonymous_fetches_too() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path_regex("^/api/trade2/fetch/.*"))
        .respond_with(
            with_limits(ResponseTemplate::new(429), "trade-fetch-request-limit")
                .insert_header("Retry-After", "60"),
        )
        .mount(&server)
        .await;
    let trade = client(&server);
    let session = Session::new("0123456789abcdef").unwrap();
    let live = trade.fetch_live("Q1", "token1", &session).await;
    assert!(matches!(live, Err(NetError::Penalized { .. })), "{live:?}");
    let fetch = trade.fetch("Q1", &["a".to_owned()]).await;
    assert!(
        matches!(fetch, Err(NetError::Penalized { .. })),
        "{fetch:?}"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

/// Another program on the same cache folder (a `check` or `preview` while
/// the overlay runs) got a 429 and kept its block on disk: the running
/// client reads it before sending, and its own saves keep it. Sixth audit,
/// finding 2.
#[tokio::test]
async fn a_429_another_program_kept_on_disk_stops_this_one() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(with_limits(
            json("search.json"),
            "trade-search-request-limit",
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/leagues"))
        .respond_with(with_limits(
            json("leagues.json"),
            "trade-data-request-limit",
        ))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let disk = DiskCache::new(dir.path().join("trade"));
    let overlay = HttpTradeClient::new(CONTACT, &server.uri(), Some(disk.clone())).unwrap();
    overlay
        .search("Standard", &request("Recurve Bow"))
        .await
        .unwrap();
    // The other program's 429 (Retry-After 600), as it writes it: its own
    // client, on the same folder, after the overlay's last save.
    let mut blocked = Limiter::default();
    let now = tokio::time::Instant::now();
    blocked.block_for(Duration::from_secs(600), now);
    let mut file: serde_json::Value =
        serde_json::from_str(&disk.read_file(LIMITS_FILE).unwrap()).unwrap();
    file[overlay.base()]["search"] =
        serde_json::to_value(blocked.snapshot(now, std::time::SystemTime::now())).unwrap();
    disk.write_file(LIMITS_FILE, file.to_string().as_bytes())
        .unwrap();
    // A request of another policy saves the overlay's limits: the block stays.
    overlay.leagues().await.unwrap();
    let kept: serde_json::Value =
        serde_json::from_str(&disk.read_file(LIMITS_FILE).unwrap()).unwrap();
    assert!(
        kept[overlay.base()]["search"]["blocked_until_unix_ms"].is_u64(),
        "the other program's block was wiped: {kept}"
    );
    let during = overlay.search("Standard", &request("Short Bow")).await;
    assert!(
        matches!(during, Err(NetError::Penalized { .. })),
        "{during:?}"
    );
    let searches = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == SEARCH)
        .count();
    assert_eq!(searches, 1, "searched into the other program's penalty");
}

/// Hits another program counted on the same cache folder count here too,
/// though this client started before them.
#[tokio::test]
async fn hits_another_program_saved_are_kept_and_counted() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(json("search.json"))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let disk = DiskCache::new(dir.path().join("trade"));
    let overlay = HttpTradeClient::new(CONTACT, &server.uri(), Some(disk.clone())).unwrap();
    // The other program searched a moment ago, under one search a minute.
    let mut other = Limiter::new(vec![Rule {
        max_hits: 1,
        period: Duration::from_secs(60),
        penalty: Duration::from_secs(60),
    }]);
    let now = tokio::time::Instant::now();
    other.reserve(now, Duration::ZERO).unwrap();
    let mut file = serde_json::json!({});
    file[overlay.base()]["search"] =
        serde_json::to_value(other.snapshot(now, std::time::SystemTime::now())).unwrap();
    disk.write_file(LIMITS_FILE, file.to_string().as_bytes())
        .unwrap();
    let search = overlay.search("Standard", &request("Recurve Bow")).await;
    assert!(
        matches!(search, Err(NetError::RateLimited { .. })),
        "{search:?}"
    );
    assert!(server.received_requests().await.unwrap().is_empty());
}

/// A league list stamped ahead of the clock (the clock set back since) is
/// asked for again, not used as new for hours. Sixth audit, finding 6.
#[tokio::test]
async fn a_data_list_from_the_future_is_asked_for_again() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/data/leagues"))
        .respond_with(with_limits(
            json("leagues.json"),
            "trade-data-request-limit",
        ))
        .expect(1)
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let disk = DiskCache::new(dir.path().join("trade"));
    disk.put(
        "leagues",
        &pricer_net::cache::DiskEntry {
            body: r#"{"result":[{"id":"Old League","text":"Old League"}]}"#.into(),
            etag: None,
            fetched_at: std::time::SystemTime::now() + Duration::from_secs(5 * 3600),
        },
    )
    .unwrap();
    let trade = HttpTradeClient::new(CONTACT, &server.uri(), Some(disk)).unwrap();
    let leagues = trade.leagues().await.unwrap();
    assert!(leagues.iter().all(|l| l.id != "Old League"), "{leagues:?}");
}

/// Audit (2026-12-18), rule 4: the client followed redirects, so a
/// redirected request was sent without being counted and its limit
/// headers never read. A redirect is not followed: it comes back as an
/// answer, and nothing else goes out.
#[tokio::test]
async fn a_redirect_is_not_followed() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(
            with_limits(ResponseTemplate::new(307), "trade-search-request-limit")
                .insert_header("Location", format!("{}/elsewhere", server.uri())),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/elsewhere"))
        .respond_with(json("search.json"))
        .expect(0)
        .mount(&server)
        .await;
    let trade = client(&server);
    let err = trade
        .search("Standard", &request("Recurve Bow"))
        .await
        .unwrap_err();
    assert!(!matches!(err, NetError::Penalized { .. }), "{err:?}");
    assert_eq!(trade.requests_sent(), 1);
}

/// An instant-buyout listing as an anonymous fetch gave it to a price
/// check: no hideout token (checked live on 2026-12-19).
fn instant_listing(id: &str) -> pricer_core::trade::FetchResult {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "listing": {
            "fee": 12,
            "account": {"name": "Seller#1234"},
            "price": {"type": "~b/o", "amount": 3, "currency": "exalted"}
        },
        "item": {"baseType": "Sapphire Ring", "typeLine": "Sapphire Ring", "ilvl": 80, "rarity": "Rare", "name": "Doom Loop"}
    }))
    .unwrap()
}

/// The fetch a signed-in account gets for that listing: with its token.
fn signed_in_fetch(id: &str, token: &str) -> String {
    serde_json::json!({"result": [{
        "id": id,
        "listing": {"fee": 12, "hideout_token": token,
                    "account": {"name": "Seller#1234"},
                    "price": {"type": "~b/o", "amount": 3, "currency": "exalted"}},
        "item": {"baseType": "Sapphire Ring", "typeLine": "Sapphire Ring"}
    }]})
    .to_string()
}

/// "Travel to Hideout": the listing is found again with the session (a
/// search for it alone, then a fetch of it with `realm=poe2`), and its
/// token pressed on the whisper endpoint with the session and the headers
/// the site's own page sends. Every request carries the cookie; the press
/// sends no `continue`.
#[tokio::test]
async fn travel_finds_the_listing_with_the_session_and_presses_its_token() {
    let server = MockServer::start().await;
    let cookie = "POESESSID=0123456789abcdef";
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .and(header("cookie", cookie))
        .and(body_partial_json(serde_json::json!({
            "query": {"type": "Sapphire Ring",
                      "filters": {"trade_filters": {"filters": {"account": {"input": "Seller#1234"}}}}}
        })))
        .respond_with(with_limits(
            ResponseTemplate::new(200)
                .set_body_raw(r#"{"id":"Q9","result":["other","L1"],"total":2}"#, "application/json"),
            "trade-search-request-limit",
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/fetch/L1"))
        .and(query_param("query", "Q9"))
        .and(query_param("realm", "poe2"))
        .and(header("cookie", cookie))
        .respond_with(with_limits(
            ResponseTemplate::new(200)
                .set_body_raw(signed_in_fetch("L1", "aaa.bbb.ccc"), "application/json"),
            "trade-fetch-request-limit",
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/trade2/whisper"))
        .and(header("cookie", cookie))
        .and(header("x-requested-with", "XMLHttpRequest"))
        .and(header("origin", server.uri().as_str()))
        .and(body_partial_json(
            serde_json::json!({"token": "aaa.bbb.ccc"}),
        ))
        .respond_with(with_limits(
            ResponseTemplate::new(200).set_body_raw(r#"{"success":true}"#, "application/json"),
            "trade-whisper-request-limit",
        ))
        .expect(1)
        .mount(&server)
        .await;
    let trade = client(&server);
    let session = Session::new("0123456789abcdef").unwrap();
    let token = trade
        .hideout_token("Standard", &instant_listing("L1"), &session)
        .await
        .unwrap();
    assert_eq!(token, Lookup::Token("aaa.bbb.ccc".into()));
    let answer = trade.travel("aaa.bbb.ccc", false, &session).await.unwrap();
    assert_eq!(answer, pricer_core::hideout::Answer::Done);
    let sent = server.received_requests().await.unwrap();
    let whisper = sent.last().unwrap();
    let body: serde_json::Value = serde_json::from_slice(&whisper.body).unwrap();
    assert_eq!(body.get("continue"), None, "{body}");
}

/// A listing the search for it no longer finds (sold, repriced) gives no
/// token, and nothing else is sent: never another seller's listing.
#[tokio::test]
async fn a_listing_no_longer_there_is_not_fetched_or_pressed() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(with_limits(
            ResponseTemplate::new(200).set_body_raw(
                r#"{"id":"Q9","result":["other"],"total":1}"#,
                "application/json",
            ),
            "trade-search-request-limit",
        ))
        .mount(&server)
        .await;
    let trade = client(&server);
    let session = Session::new("0123456789abcdef").unwrap();
    let token = trade
        .hideout_token("Standard", &instant_listing("L1"), &session)
        .await
        .unwrap();
    assert_eq!(token, Lookup::Gone);
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

/// The second press of a listing in demand says `continue`, and an answer
/// without success is read as not done.
#[tokio::test]
async fn the_second_press_says_continue() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/trade2/whisper"))
        .and(body_partial_json(
            serde_json::json!({"token": "t.t.t", "continue": true}),
        ))
        .respond_with(with_limits(
            ResponseTemplate::new(200).set_body_raw(r#"{"success":false}"#, "application/json"),
            "trade-whisper-request-limit",
        ))
        .expect(1)
        .mount(&server)
        .await;
    let trade = client(&server);
    let session = Session::new("0123456789abcdef").unwrap();
    let answer = trade.travel("t.t.t", true, &session).await.unwrap();
    assert_eq!(answer, pricer_core::hideout::Answer::NotDone);
}

/// A 429 on the whisper endpoint blocks it (rule 4) without stopping
/// searches or fetches: it is the site's own policy.
#[tokio::test]
async fn a_whisper_429_blocks_only_the_whisper_endpoint() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/trade2/whisper"))
        .respond_with(
            with_limits(ResponseTemplate::new(429), "trade-whisper-request-limit")
                .insert_header("Retry-After", "60"),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH))
        .respond_with(with_limits(
            json("search.json"),
            "trade-search-request-limit",
        ))
        .mount(&server)
        .await;
    let trade = client(&server);
    let session = Session::new("0123456789abcdef").unwrap();
    let first = trade.travel("t.t.t", false, &session).await;
    assert!(
        matches!(first, Err(NetError::Penalized { .. })),
        "{first:?}"
    );
    let again = trade.travel("t.t.t", false, &session).await;
    assert!(
        matches!(again, Err(NetError::Penalized { .. })),
        "{again:?}"
    );
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        1,
        "the second press was sent during the penalty"
    );
    assert!(
        trade
            .search("Standard", &request("Recurve Bow"))
            .await
            .is_ok()
    );
    assert_eq!(trade.wait_needed(Policy::Fetch), Duration::ZERO);
}

/// Without a session the site answers 401 with its error envelope: an
/// error the app can name ("paste a new POESESSID"), not a success.
#[tokio::test]
async fn a_refused_session_is_an_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/trade2/whisper"))
        .respond_with(with_limits(
            ResponseTemplate::new(401).set_body_raw(
                r#"{"error":{"code":8,"message":"Unauthorized"}}"#,
                "application/json",
            ),
            "trade-whisper-request-limit",
        ))
        .mount(&server)
        .await;
    let trade = client(&server);
    let session = Session::new("0123456789abcdef").unwrap();
    let answer = trade.travel("t.t.t", false, &session).await;
    assert!(
        matches!(answer, Err(NetError::Api { code: 8, .. })),
        "{answer:?}"
    );
}
