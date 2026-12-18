//! The poe.ninja client against a mock server: no test here reaches poe.ninja.

use std::time::{Duration, SystemTime};

use pricer_net::cache::{DiskCache, DiskEntry};
use pricer_net::ninja::{HOURLY_BUDGET, NinjaClient};
use pricer_net::{NetError, VERSION};
use wiremock::matchers::{header, header_exists, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CONTACT: &str = "tester@example.com";
const EXCHANGE: &str = "/poe2/api/economy/exchange/current/overview";
const UNIQUES: &str = "/poe2/api/economy/stash/current/item/overview";

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../fixtures/http/ninja/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn json(name: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(fixture(name), "application/json")
}

struct Setup {
    server: MockServer,
    dir: tempfile::TempDir,
}

impl Setup {
    async fn new() -> Self {
        Self {
            server: MockServer::start().await,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn disk(&self) -> DiskCache {
        DiskCache::new(self.dir.path().join("ninja"))
    }

    fn client(&self) -> NinjaClient {
        NinjaClient::new(CONTACT, &self.server.uri(), self.disk()).unwrap()
    }

    /// Stores an answer fetched two hours ago.
    fn old_entry(&self, key: &str, body: &str, etag: Option<&str>) {
        let fetched_at = SystemTime::now() - Duration::from_secs(2 * 60 * 60);
        self.disk()
            .put(
                key,
                &DiskEntry {
                    body: body.into(),
                    etag: etag.map(Into::into),
                    fetched_at,
                },
            )
            .unwrap();
    }
}

#[tokio::test]
async fn an_answer_is_kept_for_an_hour_across_runs() {
    let s = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .and(query_param("league", "Early Access"))
        .and(query_param("type", "Currency"))
        .and(header(
            "user-agent",
            format!("poe2-pricer/{VERSION} (contact: {CONTACT})").as_str(),
        ))
        .respond_with(json("exchange_currency.json").insert_header("ETag", "W/\"abc\""))
        .expect(1)
        .mount(&s.server)
        .await;
    let first = s
        .client()
        .exchange("Early Access", "Currency")
        .await
        .unwrap();
    assert_eq!(first.value.core.primary, "divine");
    assert!(first.value.by_name("Exalted Orb").is_some());
    assert!(first.age() < Duration::from_secs(5));

    let again = s
        .client()
        .exchange("Early Access", "Currency")
        .await
        .unwrap();
    assert_eq!(again.value, first.value);
    assert_eq!(
        s.disk()
            .get("exchange-Early Access-Currency")
            .unwrap()
            .etag
            .as_deref(),
        Some("W/\"abc\"")
    );
}

#[tokio::test]
async fn an_old_answer_is_revalidated_with_its_etag() {
    let s = Setup::new().await;
    s.old_entry(
        "exchange-Early Access-Currency",
        &fixture("exchange_currency.json"),
        Some("W/\"abc\""),
    );
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .and(header("if-none-match", "W/\"abc\""))
        .respond_with(ResponseTemplate::new(304))
        .expect(1)
        .mount(&s.server)
        .await;
    let answer = s
        .client()
        .exchange("Early Access", "Currency")
        .await
        .unwrap();
    assert!(
        answer.value.by_name("Chaos Orb").is_some(),
        "the kept body is used"
    );
    assert!(
        answer.age() < Duration::from_secs(5),
        "and counts as fresh again"
    );
}

#[tokio::test]
async fn a_changed_answer_replaces_the_old_one() {
    let s = Setup::new().await;
    s.old_entry(
        "uniques-Standard-UniqueWeapons",
        &fixture("stash_unique_empty.json"),
        Some("W/\"old\""),
    );
    Mock::given(method("GET"))
        .and(path(UNIQUES))
        .and(query_param("type", "UniqueWeapons"))
        .and(header_exists("if-none-match"))
        .respond_with(json("stash_unique_weapons.json").insert_header("ETag", "W/\"new\""))
        .expect(1)
        .mount(&s.server)
        .await;
    let answer = s
        .client()
        .uniques("Standard", "UniqueWeapons")
        .await
        .unwrap();
    assert_eq!(answer.value.core.primary, "divine");
    assert_eq!(
        s.disk()
            .get("uniques-Standard-UniqueWeapons")
            .unwrap()
            .etag
            .as_deref(),
        Some("W/\"new\"")
    );
}

#[tokio::test]
async fn when_poe_ninja_fails_an_old_answer_is_used() {
    let s = Setup::new().await;
    s.old_entry(
        "exchange-Early Access-Currency",
        &fixture("exchange_currency.json"),
        None,
    );
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&s.server)
        .await;
    let answer = s
        .client()
        .exchange("Early Access", "Currency")
        .await
        .unwrap();
    assert!(
        answer.age() > Duration::from_secs(60 * 60),
        "it says how old it is"
    );
}

#[tokio::test]
async fn a_broken_answer_is_unavailable_and_never_kept() {
    let s = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw("<html>maintenance</html>", "text/html"),
        )
        .mount(&s.server)
        .await;
    let err = s
        .client()
        .exchange("Early Access", "Currency")
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            NetError::Unexpected {
                service: "poe.ninja",
                ..
            }
        ),
        "{err:?}"
    );
    assert!(s.disk().get("exchange-Early Access-Currency").is_none());

    // JSON of the wrong shape is unavailable too, not a crash.
    let s = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(r#"{"lines":"soon"}"#, "application/json"),
        )
        .mount(&s.server)
        .await;
    let err = s
        .client()
        .exchange("Early Access", "Currency")
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            NetError::Unexpected {
                service: "poe.ninja",
                ..
            }
        ),
        "{err:?}"
    );
}

/// A 200 that is JSON but not the answer asked for (a schema change, a
/// maintenance note): the good answer on disk stays, is used, and the bad
/// one isn't asked for again at once (rule 6). Fifth audit, finding 3.
#[tokio::test]
async fn an_answer_of_the_wrong_shape_is_a_failure_not_a_replacement() {
    for bad in [r#"{"lines":"soon"}"#, r#"{"message":"maintenance"}"#] {
        let s = Setup::new().await;
        let key = "exchange-Early Access-Currency";
        let good = fixture("exchange_currency.json");
        s.old_entry(key, &good, Some("W/\"good\""));
        Mock::given(method("GET"))
            .and(path(EXCHANGE))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(bad, "application/json")
                    .insert_header("ETag", "W/\"bad\""),
            )
            .mount(&s.server)
            .await;
        let ninja = s.client();
        for call in 0..6 {
            let answer = ninja.exchange("Early Access", "Currency").await;
            let answer = answer.unwrap_or_else(|e| panic!("{bad} call {call}: {e}"));
            assert!(
                answer.age() > Duration::from_secs(60 * 60),
                "{bad}: the old one"
            );
        }
        assert_eq!(ninja.requests_sent(), 1, "{bad}: asked once");
        let kept = s.disk().get(key).unwrap();
        assert_eq!(kept.body, good, "{bad}");
        assert_eq!(kept.etag.as_deref(), Some("W/\"good\""), "{bad}");

        // With no good answer to fall back on: an error, and still asked once.
        let s = Setup::new().await;
        Mock::given(method("GET"))
            .and(path(EXCHANGE))
            .respond_with(ResponseTemplate::new(200).set_body_raw(bad, "application/json"))
            .mount(&s.server)
            .await;
        let ninja = s.client();
        for _ in 0..6 {
            assert!(ninja.exchange("Early Access", "Currency").await.is_err());
        }
        assert_eq!(
            ninja.requests_sent(),
            1,
            "{bad}: asked once with nothing kept"
        );
        assert!(s.disk().get(key).is_none(), "{bad}");
    }
}

/// An entry on disk that no longer reads (written by an older version, or
/// by the bug above) is asked for afresh, without its ETag: a 304 would
/// only keep what can't be read.
#[tokio::test]
async fn an_unreadable_kept_answer_is_asked_for_without_its_etag() {
    let s = Setup::new().await;
    let key = "exchange-Early Access-Currency";
    s.old_entry(key, r#"{"lines":"soon"}"#, Some("W/\"bad\""));
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .and(header("if-none-match", "W/\"bad\""))
        .respond_with(ResponseTemplate::new(304))
        .mount(&s.server)
        .await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(json("exchange_currency.json"))
        .mount(&s.server)
        .await;
    let answer = s
        .client()
        .exchange("Early Access", "Currency")
        .await
        .unwrap();
    assert!(answer.age() < Duration::from_secs(60), "the new answer");
    assert_eq!(
        s.disk().get(key).unwrap().body,
        fixture("exchange_currency.json")
    );
}

/// A cache folder that can't be written (a file in its way, a full disk):
/// the hour's budget can't be kept for the next run, so nothing is sent,
/// and the error says why (rule 6). Fifth audit, finding 4.
#[tokio::test]
async fn nothing_is_asked_when_the_cache_cant_be_written() {
    let s = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(json("exchange_currency.json"))
        .mount(&s.server)
        .await;
    let blocker = s.dir.path().join("blocker");
    std::fs::write(&blocker, "a file where the folder goes").unwrap();
    let mut sent = 0;
    for _run in 0..3 {
        let ninja = NinjaClient::new(
            CONTACT,
            &s.server.uri(),
            DiskCache::new(blocker.join("ninja")),
        )
        .unwrap();
        for _ in 0..5 {
            let err = ninja
                .exchange("Early Access", "Currency")
                .await
                .unwrap_err();
            assert!(matches!(err, NetError::CacheUnwritable { .. }), "{err:?}");
            assert!(err.to_string().contains("cache"), "{err}");
        }
        sent += ninja.requests_sent();
    }
    assert_eq!(sent, 0);
    assert!(s.server.received_requests().await.unwrap().is_empty());
}

/// An answer that came but couldn't be stored (the folder filled up after
/// the budget was kept) is used from memory for the hour, not asked again.
#[tokio::test]
async fn an_answer_that_cant_be_stored_is_kept_in_memory() {
    let key = "exchange-Early Access-Currency";
    // The file names the entry takes, learned from a cache that works.
    let names: Vec<_> = {
        let dir = tempfile::tempdir().unwrap();
        let disk = DiskCache::new(dir.path());
        disk.put(
            key,
            &DiskEntry {
                body: "{}".into(),
                etag: None,
                fetched_at: SystemTime::now(),
            },
        )
        .unwrap();
        std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect()
    };
    let s = Setup::new().await;
    // Folders where the entry's files go: they can't be written.
    for name in &names {
        std::fs::create_dir_all(s.disk().dir().join(name).join("x")).unwrap();
    }
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(json("exchange_currency.json"))
        .expect(1)
        .mount(&s.server)
        .await;
    let ninja = s.client();
    for _ in 0..16 {
        ninja.exchange("Early Access", "Currency").await.unwrap();
    }
    assert_eq!(ninja.requests_sent(), 1);
}

#[tokio::test]
async fn no_more_than_the_hourly_budget_goes_out() {
    let s = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(json("exchange_currency_empty.json"))
        .expect(u64::from(HOURLY_BUDGET))
        .mount(&s.server)
        .await;
    let ninja = s.client();
    for i in 0..HOURLY_BUDGET {
        ninja
            .exchange(&format!("League {i}"), "Currency")
            .await
            .unwrap();
    }
    let err = ninja
        .exchange("One too many", "Currency")
        .await
        .unwrap_err();
    assert!(matches!(err, NetError::RateLimited { .. }), "{err:?}");
    // Answers already kept still come back.
    assert!(ninja.exchange("League 0", "Currency").await.is_ok());
}

#[tokio::test]
async fn a_failed_answer_isnt_asked_for_again_at_once_even_by_the_next_run() {
    let s = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(ResponseTemplate::new(500))
        .expect(1)
        .mount(&s.server)
        .await;
    let ninja = s.client();
    assert!(ninja.exchange("Early Access", "Currency").await.is_err());
    // Every price check after wants it again: not one more request for a
    // while, from this run or the next (a new client on the same cache).
    for _ in 0..5 {
        let err = ninja
            .exchange("Early Access", "Currency")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("try again"), "{err}");
    }
    let next_run = s.client();
    assert!(next_run.exchange("Early Access", "Currency").await.is_err());
    assert_eq!(ninja.requests_sent() + next_run.requests_sent(), 1);
}

#[tokio::test]
async fn with_no_connection_nothing_is_remembered_or_counted() {
    // A port nothing listens on: the network is "unplugged".
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let dir = tempfile::tempdir().unwrap();
    let disk = DiskCache::new(dir.path().join("ninja"));
    let ninja =
        NinjaClient::new(CONTACT, &format!("http://127.0.0.1:{port}"), disk.clone()).unwrap();
    // Each is tried (the network may be back): not refused as failed a
    // moment ago. (Two: Windows takes about 2 s to refuse each.)
    for _ in 0..2 {
        let err = ninja
            .exchange("Early Access", "Currency")
            .await
            .unwrap_err();
        assert!(matches!(err, NetError::Unreachable { .. }), "{err:?}");
    }
    // And neither counts against the hour's budget, as kept for the next run.
    let kept: pricer_net::rate_limit::Snapshot =
        serde_json::from_str(&disk.read_file("budget.json").unwrap()).unwrap();
    assert!(
        kept.rules.iter().all(|r| r.hits_unix_ms.is_empty()),
        "{kept:?}"
    );
}

#[tokio::test]
async fn the_hourly_budget_carries_over_to_the_next_run() {
    let s = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(json("exchange_currency_empty.json"))
        .expect(u64::from(HOURLY_BUDGET))
        .mount(&s.server)
        .await;
    let first = s.client();
    for i in 0..HOURLY_BUDGET {
        first
            .exchange(&format!("League {i}"), "Currency")
            .await
            .unwrap();
    }
    let err = s
        .client()
        .exchange("One too many", "Currency")
        .await
        .unwrap_err();
    assert!(matches!(err, NetError::RateLimited { .. }), "{err:?}");
}

#[tokio::test]
async fn the_trade_league_is_found_by_name() {
    let s = Setup::new().await;
    Mock::given(method("GET"))
        .and(path("/poe2/api/economy/leagues"))
        .respond_with(json("leagues.json"))
        .expect(1)
        .mount(&s.server)
        .await;
    let ninja = s.client();
    assert_eq!(
        ninja.league_for("Early Access").await.unwrap().unwrap().id,
        "Early Access"
    );
    assert_eq!(
        ninja
            .league_for("My Private League (PL1234)")
            .await
            .unwrap(),
        None,
        "a private league: no ninja prices"
    );
}

#[test]
fn no_client_without_a_contact() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        NinjaClient::new("", "https://poe.ninja", DiskCache::new(dir.path())),
        Err(NetError::NoContact)
    ));
}

/// Two programs at once on one cache folder (the overlay, and a `check` or
/// `preview` on the user's files): the hourly budget is the program's
/// (rule 6), so each counts the other's requests. Sixth audit, finding 3.
#[tokio::test]
async fn two_programs_share_the_hourly_budget() {
    let s = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(json("exchange_currency_empty.json"))
        .mount(&s.server)
        .await;
    // Both start before either has sent anything.
    let overlay = s.client();
    let check = s.client();
    overlay.exchange("Early Access", "Overlay").await.unwrap();
    for i in 1..HOURLY_BUDGET {
        check
            .exchange("Early Access", &format!("K{i}"))
            .await
            .unwrap();
    }
    for (who, client) in [("the check", &check), ("the overlay", &overlay)] {
        let err = client
            .exchange("Early Access", "One too many")
            .await
            .unwrap_err();
        assert!(
            matches!(err, NetError::RateLimited { .. }),
            "{who}: {err:?}"
        );
    }
    let sent = s.server.received_requests().await.unwrap().len();
    assert_eq!(
        sent as u32, HOURLY_BUDGET,
        "requests to poe.ninja in the hour"
    );
    // And the file holds them all, whoever saved last.
    let kept: pricer_net::rate_limit::Snapshot =
        serde_json::from_str(&s.disk().read_file("budget.json").unwrap()).unwrap();
    assert_eq!(kept.rules[0].hits_unix_ms.len() as u32, HOURLY_BUDGET);
}

/// Two lookups of one answer at once (a check's rates and the Market's,
/// which run beside each other) ask poe.ninja once. Sixth audit, finding 5.
#[tokio::test]
async fn two_lookups_at_once_ask_poe_ninja_once() {
    let s = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(json("exchange_currency.json").set_delay(Duration::from_millis(300)))
        .mount(&s.server)
        .await;
    let ninja = s.client();
    let (a, b) = tokio::join!(
        ninja.exchange("Early Access", "Currency"),
        ninja.exchange("Early Access", "Currency")
    );
    assert!(a.is_ok() && b.is_ok(), "{a:?} {b:?}");
    assert_eq!(s.server.received_requests().await.unwrap().len(), 1);
}

/// An answer kept with a time ahead of the clock (the clock was set back
/// since: a dual-boot's or NTP's correction) isn't new until the clock
/// catches up: it is asked for again. Sixth audit, finding 6.
#[tokio::test]
async fn an_answer_from_the_future_is_not_new_forever() {
    let s = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(json("exchange_currency.json"))
        .expect(1)
        .mount(&s.server)
        .await;
    s.disk()
        .put(
            "exchange-Early Access-Currency",
            &DiskEntry {
                body: fixture("exchange_currency.json"),
                etag: None,
                fetched_at: SystemTime::now() + Duration::from_secs(5 * 3600),
            },
        )
        .unwrap();
    let answer = s
        .client()
        .exchange("Early Access", "Currency")
        .await
        .unwrap();
    assert!(answer.fetched_at <= SystemTime::now(), "the new answer");
}

/// Audit (2026-12-18), rule 6: a check stopped by the next hotkey press
/// dropped its poe.ninja request mid-way, after the hour's budget was
/// spent on it: the answer was never kept, so it was asked for again. A
/// request once sent finishes and is kept, even if no one waits for it.
#[tokio::test]
async fn a_request_whose_check_was_stopped_is_still_kept() {
    let s = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(EXCHANGE))
        .respond_with(json("exchange_currency.json").set_delay(Duration::from_millis(300)))
        .expect(1)
        .mount(&s.server)
        .await;
    let client = s.client();
    // Stopped while poe.ninja is answering.
    assert!(
        tokio::time::timeout(
            Duration::from_millis(100),
            client.exchange("Early Access", "Currency")
        )
        .await
        .is_err()
    );
    tokio::time::sleep(Duration::from_millis(600)).await;
    // Kept: the next check (of any run) reads it, and asks nothing.
    assert!(s.disk().get("exchange-Early Access-Currency").is_some());
    let again = s
        .client()
        .exchange("Early Access", "Currency")
        .await
        .unwrap();
    assert!(again.value.by_name("Exalted Orb").is_some());
}
