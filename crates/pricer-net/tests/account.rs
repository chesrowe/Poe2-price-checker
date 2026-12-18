//! GGG's account API (the PoB import's sign-in and character requests)
//! against wiremock, never pathofexile.com itself (rule 9).
//!
//! Each test starts a server of its own (`MockServer::builder()`, not
//! wiremock's pool): a block the server sets is kept process-wide by its
//! address, so a pooled server reused by the next test would carry it over.

use pricer_core::account::Token;
use pricer_net::NetError;
use pricer_net::account::{AccountClient, SignIn};
use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const UA: &str = concat!(
    "poe2-pricer/",
    env!("CARGO_PKG_VERSION"),
    " (contact: tester@example.com)"
);

fn client(server: &MockServer) -> AccountClient {
    AccountClient::new("tester@example.com", &server.uri(), &server.uri()).unwrap()
}

fn token() -> Token {
    Token {
        access_token: "at-1".into(),
        refresh_token: Some("rt-1".into()),
        expires_at: u64::MAX,
        account: None,
        scope: None,
    }
}

#[test]
fn nothing_is_set_up_without_a_contact() {
    assert!(matches!(
        AccountClient::new("", "http://127.0.0.1:1", "http://127.0.0.1:1"),
        Err(NetError::NoContact)
    ));
}

#[tokio::test]
async fn the_code_is_traded_as_pob_with_the_verifier() {
    let ggg = MockServer::builder().start().await;
    let sign_in = SignIn::new(&[7u8; 48]);
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(header("user-agent", UA))
        .and(body_string_contains("client_id=pob&grant_type=authorization_code&code=the-code"))
        .and(body_string_contains("redirect_uri=http%3A%2F%2Flocalhost%3A49082"))
        .and(body_string_contains(format!("code_verifier={}", sign_in.verifier)))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"access_token":"at-1","expires_in":36000,"token_type":"bearer","scope":"account:profile account:characters","username":"Tester#1234","refresh_token":"rt-1"}"#,
            "application/json",
        ))
        .expect(1)
        .mount(&ggg)
        .await;
    let t = client(&ggg)
        .exchange("the-code", &sign_in, 49082)
        .await
        .unwrap();
    assert_eq!(t.access_token, "at-1");
    assert_eq!(t.refresh_token.as_deref(), Some("rt-1"));
    assert_eq!(t.account.as_deref(), Some("Tester#1234"));
}

#[tokio::test]
async fn a_refresh_keeps_the_account_and_a_refused_one_says_sign_in_again() {
    let ggg = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains(
            "grant_type=refresh_token&refresh_token=rt-1",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"access_token":"at-2","expires_in":36000,"refresh_token":"rt-2"}"#,
            "application/json",
        ))
        .expect(1)
        .mount(&ggg)
        .await;
    let mut old = token();
    old.account = Some("Tester#1234".into());
    let t = client(&ggg).refresh(&old).await.unwrap();
    assert_eq!(
        (t.access_token.as_str(), t.refresh_token.as_deref()),
        ("at-2", Some("rt-2"))
    );
    assert_eq!(t.account.as_deref(), Some("Tester#1234"));

    let refused = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_raw(
            r#"{"error":"invalid_grant","error_description":"The refresh token is invalid."}"#,
            "application/json",
        ))
        .mount(&refused)
        .await;
    let e = client(&refused).refresh(&old).await.unwrap_err();
    assert_eq!(
        e.to_string(),
        "pathofexile.com error 400: The refresh token is invalid."
    );
}

#[tokio::test]
async fn the_characters_and_one_character_are_asked_with_the_token() {
    let ggg = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/character/poe2"))
        .and(header("authorization", "Bearer at-1"))
        .and(header("user-agent", UA))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"characters":[{"id":"a","name":"Poison Shadow","realm":"poe2","class":"Pathfinder","league":"Standard","level":90,"current":true}]}"#,
            "application/json",
        ))
        .expect(1)
        .mount(&ggg)
        .await;
    Mock::given(method("GET"))
        .and(path("/character/poe2/Poison%20Shadow"))
        .and(header("authorization", "Bearer at-1"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"character":{"name":"Poison Shadow","equipment":[{"id":"x"}],"skills":[],"passives":{"hashes":[]}}}"#,
            "application/json",
        ))
        .expect(1)
        .mount(&ggg)
        .await;
    let c = client(&ggg);
    let list = c.characters(&token()).await.unwrap();
    assert_eq!(list[0].name, "Poison Shadow");
    assert!(list[0].current);
    let one = c.character(&token(), "Poison Shadow").await.unwrap();
    assert_eq!(one["equipment"][0]["id"], "x");
}

#[tokio::test]
async fn a_429_stops_every_request_until_its_wait_ends() {
    let ggg = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "120")
                .insert_header("x-rate-limit-policy", "character-list-request-limit-poe2")
                .insert_header("x-rate-limit-rules", "account")
                .insert_header("x-rate-limit-account", "2:10:60")
                .insert_header("x-rate-limit-account-state", "3:10:120"),
        )
        // Once: the second ask is refused here, never sent.
        .expect(1)
        .mount(&ggg)
        .await;
    let c = client(&ggg);
    for _ in 0..2 {
        match c.characters(&token()).await {
            Err(NetError::Penalized { retry_in, .. }) => {
                assert!(
                    retry_in.as_secs() > 100 && retry_in.as_secs() <= 120,
                    "{retry_in:?}"
                );
            }
            other => panic!("{other:?}"),
        }
    }
}

/// Audit (2026-12-18), finding 7: the app makes a new client (and a new
/// runtime) for every import, so a block kept in one client was forgotten
/// by the next, and the campaign tracker asked again every 90 s through
/// the penalty. A block is the server's, whatever client asks next.
#[test]
fn a_429_blocks_the_next_client_too() {
    let server = std::thread::spawn(|| {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let ggg = MockServer::builder().start().await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "120"))
                .expect(1)
                .mount(&ggg)
                .await;
            let uri = ggg.uri();
            // Each ask in a runtime of its own, as `pob_import` does.
            let ask = |uri: String| {
                std::thread::spawn(move || {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap()
                        .block_on(async {
                            AccountClient::new("tester@example.com", &uri, &uri)
                                .unwrap()
                                .characters(&token())
                                .await
                        })
                })
                .join()
                .unwrap()
            };
            for _ in 0..2 {
                let uri = uri.clone();
                let answer = tokio::task::spawn_blocking(move || ask(uri)).await.unwrap();
                assert!(
                    matches!(answer, Err(NetError::Penalized { .. })),
                    "{answer:?}"
                );
            }
            // Dropping the server checks the one request it expects.
            drop(ggg);
        })
    });
    server.join().unwrap();
}

#[tokio::test]
async fn a_penalty_reported_on_a_good_answer_blocks_the_next_request() {
    let ggg = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(r#"{"characters":[]}"#, "application/json")
                .insert_header("x-rate-limit-rules", "ip")
                .insert_header("x-rate-limit-ip", "5:10:60")
                .insert_header("x-rate-limit-ip-state", "6:10:60"),
        )
        .expect(1)
        .mount(&ggg)
        .await;
    let c = client(&ggg);
    assert!(c.characters(&token()).await.unwrap().is_empty());
    assert!(matches!(
        c.characters(&token()).await,
        Err(NetError::Penalized { .. })
    ));
}

#[tokio::test]
async fn a_refused_token_says_sign_in_again() {
    let ggg = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&ggg)
        .await;
    let e = client(&ggg).characters(&token()).await.unwrap_err();
    assert!(e.to_string().contains("sign in again"), "{e}");
}
