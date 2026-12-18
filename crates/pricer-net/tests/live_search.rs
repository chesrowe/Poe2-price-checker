//! Live search alerts against a stand-in socket on this machine and wiremock's
//! trade site: never the real one (rule 9).

use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use pricer_core::config::Config;
use pricer_net::live::{Event, Session};
use pricer_net::{Endpoints, Pricer};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A one-connection live socket: records the handshake's headers, then
/// sends `frames` and closes.
async fn socket(frames: Vec<&'static str>) -> (String, Arc<Mutex<Vec<(String, String)>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let headers = Arc::clone(&seen);
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let callback = |req: &Request, resp: Response| {
            let mut h = headers.lock().unwrap();
            h.push(("path".into(), req.uri().path().to_owned()));
            for name in ["cookie", "user-agent", "origin"] {
                let v = req
                    .headers()
                    .get(name)
                    .map(|v| v.to_str().unwrap().to_owned());
                h.push((name.into(), v.unwrap_or_default()));
            }
            Ok(resp)
        };
        let mut ws = tokio_tungstenite::accept_hdr_async(tcp, callback)
            .await
            .unwrap();
        for f in frames {
            ws.send(Message::Text(f.into())).await.unwrap();
        }
        ws.close(None).await.unwrap();
        while ws.next().await.is_some() {}
    });
    (base, seen)
}

/// A Pricer at the stand-ins, and its cache folder (deleted when dropped).
async fn pricer(trade: &MockServer, live_base: &str) -> (Pricer, tempfile::TempDir) {
    let config = Config {
        contact_email: "tester@example.com".into(),
        ..Config::default()
    };
    let endpoints = Endpoints {
        trade: trade.uri(),
        ninja: trade.uri(),
    };
    let cache = tempfile::tempdir().unwrap();
    let pricer = Pricer::new(&config, cache.path(), &endpoints)
        .unwrap()
        .with_league("Conquerors of Wraeclast")
        .with_live_base(live_base);
    (pricer, cache)
}

#[tokio::test]
async fn a_stand_in_trade_site_never_gets_the_live_socket_unless_named() {
    let trade = MockServer::start().await;
    let config = Config {
        contact_email: "tester@example.com".into(),
        ..Config::default()
    };
    let endpoints = Endpoints {
        trade: trade.uri(),
        ninja: trade.uri(),
    };
    let cache = tempfile::tempdir().unwrap();
    let pricer = Pricer::new(&config, cache.path(), &endpoints).unwrap();
    assert_eq!(
        pricer.live_base(),
        pricer_net::trade::BASE_URL,
        "the session goes only to the real trade site"
    );
    // Searches at a stand-in with the socket at the real site: the session
    // would go to the stand-in with the token fetches, so nothing opens.
    let events = Mutex::new(Vec::new());
    let session = Session::new("0123456789abcdef").unwrap();
    pricer
        .live("Q1", &session, |e| events.lock().unwrap().push(e))
        .await;
    match events.into_inner().unwrap().as_slice() {
        [Event::Ended(Some(why))] => assert!(why.contains("real trade site"), "{why}"),
        e => panic!("{e:?}"),
    }
    assert!(
        trade.received_requests().await.unwrap().is_empty(),
        "nothing went to the stand-in"
    );

    let pricer = pricer.with_live_base(trade.uri());
    assert_eq!(pricer.live_base(), trade.uri());
}

#[tokio::test]
async fn new_listings_on_the_socket_are_fetched_and_reported() {
    let trade = MockServer::start().await;
    let one = r#"{"result":[{"id":"a1","listing":{"indexed":"2026-12-10T19:00:00Z","account":{"name":"Seller#1"},"price":{"type":"~price","amount":5,"currency":"exalted"}},"item":{"ilvl":82,"name":"Doom Bite","typeLine":"Withered Wand"}}]}"#;
    Mock::given(method("GET"))
        .and(path("/api/trade2/fetch/a1"))
        .and(query_param("query", "Q1"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(one, "application/json"))
        .expect(1)
        .mount(&trade)
        .await;
    let (base, seen) = socket(vec![r#"{"auth":true}"#, r#"{"new":["a1"]}"#]).await;
    let (pricer, _cache) = pricer(&trade, &base).await;
    let session = Session::new("0123456789abcdef").unwrap();

    let events = Mutex::new(Vec::new());
    pricer
        .live("Q1", &session, |e| events.lock().unwrap().push(e))
        .await;

    let events = events.into_inner().unwrap();
    assert!(matches!(events[0], Event::Live), "{events:?}");
    match &events[1] {
        Event::Found(found) => assert_eq!(found.len(), 1),
        e => panic!("expected listings, got {e:?}"),
    }
    assert!(matches!(events[2], Event::Ended(None)), "{events:?}");
    let seen = seen.lock().unwrap().clone();
    assert_eq!(
        seen,
        [
            (
                "path".to_owned(),
                "/api/trade2/live/poe2/Conquerors%20of%20Wraeclast/Q1".to_owned()
            ),
            ("cookie".to_owned(), "POESESSID=0123456789abcdef".to_owned()),
            (
                "user-agent".to_owned(),
                format!(
                    "poe2-pricer/{} (contact: tester@example.com)",
                    pricer_net::VERSION
                )
            ),
            (
                "origin".to_owned(),
                "https://www.pathofexile.com".to_owned()
            ),
        ]
    );
}

#[tokio::test]
async fn a_refused_session_ends_the_live_search_with_a_reason() {
    let trade = MockServer::start().await;
    let (base, _) = socket(vec![r#"{"auth":false}"#]).await;
    let (pricer, _cache) = pricer(&trade, &base).await;
    let session = Session::new("expired").unwrap();

    let events = Mutex::new(Vec::new());
    pricer
        .live("Q1", &session, |e| events.lock().unwrap().push(e))
        .await;

    let events = events.into_inner().unwrap();
    match events.as_slice() {
        [Event::Ended(Some(why))] => assert!(why.contains("fresh POESESSID"), "{why}"),
        e => panic!("{e:?}"),
    }
}

/// A fetch answer with generous limits, so tests don't wait on the
/// limiter's cautious start (one fetch every few seconds).
fn fetch_answer(status: u16, body: &'static str) -> ResponseTemplate {
    ResponseTemplate::new(status)
        .set_body_raw(body, "application/json")
        .insert_header("X-Rate-Limit-Policy", "trade-fetch-request-limit")
        .insert_header("X-Rate-Limit-Rules", "Ip")
        .insert_header("X-Rate-Limit-Ip", "100:10:60")
        .insert_header("X-Rate-Limit-Ip-State", "1:10:0")
}

/// Runs a live search at the stand-in socket sending `frames`, fetching
/// from `trade`; what it reported.
async fn run_live(trade: &MockServer, frames: Vec<&'static str>) -> Vec<Event> {
    let (base, _) = socket(frames).await;
    let (pricer, _cache) = pricer(trade, &base).await;
    let session = Session::new("0123456789abcdef").unwrap();
    let events = Mutex::new(Vec::new());
    pricer
        .live("Q1", &session, |e| events.lock().unwrap().push(e))
        .await;
    events.into_inner().unwrap()
}

/// The fetches the trade stand-in got, as their id lists.
async fn fetched(trade: &MockServer) -> Vec<String> {
    trade
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter_map(|r| {
            r.url
                .path()
                .strip_prefix("/api/trade2/fetch/")
                .map(str::to_owned)
        })
        .collect()
}

#[tokio::test]
async fn tokens_are_fetched_one_at_a_time_and_ids_ten_at_a_time() {
    let trade = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(fetch_answer(200, r#"{"result":[]}"#))
        .mount(&trade)
        .await;
    let events = run_live(
        &trade,
        vec![
            r#"{"auth":true}"#,
            r#"{"count":2,"result":["t1","t2"]}"#,
            r#"{"new":["i0","i1","i2","i3","i4","i5","i6","i7","i8","i9","i10","i11"]}"#,
        ],
    )
    .await;
    assert_eq!(
        fetched(&trade).await,
        ["t1", "t2", "i0,i1,i2,i3,i4,i5,i6,i7,i8,i9", "i10,i11"],
        "two tokens in one fetch were refused by the site; ids go ten a fetch"
    );
    let found = events
        .iter()
        .filter(|e| matches!(e, Event::Found(_)))
        .count();
    assert_eq!(found, 4, "{events:?}");
    assert!(matches!(events.first(), Some(Event::Live)), "{events:?}");
    assert!(
        matches!(events.last(), Some(Event::Ended(None))),
        "{events:?}"
    );

    // A token is fetched with the session it was sent to and realm=poe2
    // (the site refuses it otherwise); ids, like every other fetch, are
    // fetched anonymously.
    for request in trade.received_requests().await.unwrap() {
        let path = request.url.path().to_owned();
        let cookie = request
            .headers
            .get("cookie")
            .map(|v| v.to_str().unwrap().to_owned());
        let realm = request
            .url
            .query_pairs()
            .find(|(k, _)| k == "realm")
            .map(|(_, v)| v.into_owned());
        let query = request
            .url
            .query_pairs()
            .find(|(k, _)| k == "query")
            .map(|(_, v)| v.into_owned());
        assert_eq!(query.as_deref(), Some("Q1"), "{path}");
        if path.ends_with("/t1") || path.ends_with("/t2") {
            assert_eq!(
                cookie.as_deref(),
                Some("POESESSID=0123456789abcdef"),
                "{path}"
            );
            assert_eq!(realm.as_deref(), Some("poe2"), "{path}");
        } else {
            assert_eq!(cookie, None, "{path}: ids go without the session");
            assert_eq!(realm, None, "{path}");
        }
    }
}

#[tokio::test]
async fn a_burst_past_the_queue_is_reported_not_fetched() {
    let trade = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(fetch_answer(200, r#"{"result":[]}"#))
        .mount(&trade)
        .await;
    // 25 tokens at once: each is a fetch of its own, paced by the limits.
    let events = run_live(
        &trade,
        vec![
            r#"{"auth":true}"#,
            r#"{"count":25,"result":["t0","t1","t2","t3","t4","t5","t6","t7","t8","t9","t10","t11","t12","t13","t14","t15","t16","t17","t18","t19","t20","t21","t22","t23","t24"]}"#,
        ],
    )
    .await;
    assert_eq!(
        fetched(&trade).await.len(),
        20,
        "the first 20 wait their turn"
    );
    let failed: usize = events
        .iter()
        .filter_map(|e| match e {
            Event::FetchFailed { listings, error } => {
                assert!(error.contains("not fetched"), "{error}");
                Some(*listings)
            }
            _ => None,
        })
        .sum();
    assert_eq!(failed, 5, "{events:?}");
    assert!(
        matches!(events.last(), Some(Event::Ended(None))),
        "{events:?}"
    );
}

#[tokio::test]
async fn a_failed_fetch_is_counted_and_the_socket_stays_open() {
    let trade = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/fetch/a1,a2"))
        .respond_with(fetch_answer(500, "{}"))
        .mount(&trade)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/trade2/fetch/b1"))
        .respond_with(fetch_answer(200, r#"{"result":[]}"#))
        .expect(1)
        .mount(&trade)
        .await;
    let events = run_live(
        &trade,
        vec![
            r#"{"auth":true}"#,
            r#"{"new":["a1","a2"]}"#,
            r#"{"new":["b1"]}"#,
        ],
    )
    .await;
    match events.as_slice() {
        [
            Event::Live,
            Event::FetchFailed { listings: 2, .. },
            Event::Found(_),
            Event::Ended(None),
        ] => {}
        e => panic!("{e:?}"),
    }
    assert_eq!(
        fetched(&trade).await,
        ["a1,a2", "b1"],
        "the failure isn't retried"
    );
}

#[tokio::test]
async fn a_challenge_page_or_a_refusal_at_the_handshake_is_said_plainly() {
    for (status, html, says) in [
        (403, true, "challenge page"),
        (401, false, "fresh POESESSID"),
        (403, false, "fresh POESESSID"),
        (404, false, "search again"),
    ] {
        let site = MockServer::start().await;
        let body = if html {
            "<html>Just a moment...</html>"
        } else {
            "{}"
        };
        let kind = if html {
            "text/html"
        } else {
            "application/json"
        };
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(status).set_body_raw(body, kind))
            .mount(&site)
            .await;
        let (pricer, _cache) = pricer(&site, &site.uri()).await;
        let session = Session::new("0123456789abcdef").unwrap();
        let events = Mutex::new(Vec::new());
        pricer
            .live("Q1", &session, |e| events.lock().unwrap().push(e))
            .await;
        match events.into_inner().unwrap().as_slice() {
            [Event::Ended(Some(why))] => assert!(why.contains(says), "{status}: {why}"),
            e => panic!("{status}: {e:?}"),
        }
    }
}

#[tokio::test]
async fn a_refusal_at_the_handshake_says_what_the_site_said() {
    // Without the site's own reason, a 401 always read "the session was
    // refused", which sent the user to paste session after session.
    let site = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401).set_body_raw(
            r#"{"error":{"code":2,"message":"Something the site said"}}"#,
            "application/json",
        ))
        .mount(&site)
        .await;
    let (pricer, _cache) = pricer(&site, &site.uri()).await;
    let session = Session::new("0123456789abcdef").unwrap();
    let events = Mutex::new(Vec::new());
    pricer
        .live("Q1", &session, |e| events.lock().unwrap().push(e))
        .await;
    match events.into_inner().unwrap().as_slice() {
        [Event::Ended(Some(why))] => {
            assert!(why.contains("Something the site said"), "{why}")
        }
        e => panic!("{e:?}"),
    }
}

/// Audit (2026-12-18), rule 4: a 429 at the live socket's handshake was
/// recorded nowhere, so asking again went straight back to the site. It
/// blocks the socket until its Retry-After ends; asked again meanwhile,
/// nothing is sent.
#[tokio::test]
async fn a_429_at_the_handshake_blocks_the_next_one() {
    // A server of its own: the block is kept by the site's address.
    let site = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "120"))
        .expect(1)
        .mount(&site)
        .await;
    let (pricer, _cache) = pricer(&site, &site.uri()).await;
    let session = Session::new("0123456789abcdef").unwrap();
    for _ in 0..2 {
        let events = Mutex::new(Vec::new());
        pricer
            .live("Q1", &session, |e| events.lock().unwrap().push(e))
            .await;
        match events.into_inner().unwrap().as_slice() {
            [Event::Ended(Some(why))] => assert!(why.contains("blocked"), "{why}"),
            e => panic!("{e:?}"),
        }
    }
}

/// Audit (2026-12-18), rule 10: a challenge page was told only by its
/// content type; a 403 whose body is HTML is one too, as the HTTP clients
/// already read it.
#[tokio::test]
async fn a_challenge_page_without_its_content_type_is_still_one() {
    let site = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(403)
                .set_body_raw("<!DOCTYPE html><html>Just a moment...</html>", "text/plain"),
        )
        .mount(&site)
        .await;
    let (pricer, _cache) = pricer(&site, &site.uri()).await;
    let session = Session::new("0123456789abcdef").unwrap();
    let events = Mutex::new(Vec::new());
    pricer
        .live("Q1", &session, |e| events.lock().unwrap().push(e))
        .await;
    match events.into_inner().unwrap().as_slice() {
        [Event::Ended(Some(why))] => assert!(why.contains("challenge page"), "{why}"),
        e => panic!("{e:?}"),
    }
}
