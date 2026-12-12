//! The update check against wiremock, never GitHub itself (rule 9).

use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn the_update_check_reads_the_newest_release_and_a_404_is_none() {
    let github = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/chesrowe/Poe2-price-checker/releases/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"tag_name":"v0.2.0","html_url":"https://example.com/r/0.2.0","body":"notes"}"#,
            "application/json",
        ))
        .expect(1)
        .mount(&github)
        .await;
    let release = pricer_net::update::latest("tester@example.com", &github.uri())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(release.tag_name, "v0.2.0");

    let private = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&private)
        .await;
    assert_eq!(
        pricer_net::update::latest("tester@example.com", &private.uri())
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn a_server_error_is_an_error_and_no_contact_sends_nothing() {
    let github = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&github)
        .await;
    let e = pricer_net::update::latest("tester@example.com", &github.uri())
        .await
        .unwrap_err();
    assert!(
        matches!(e, pricer_net::NetError::Status { status: 500, .. }),
        "{e:?}"
    );

    let quiet = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&quiet)
        .await;
    let e = pricer_net::update::latest("", &quiet.uri())
        .await
        .unwrap_err();
    assert!(matches!(e, pricer_net::NetError::NoContact), "{e:?}");
}
