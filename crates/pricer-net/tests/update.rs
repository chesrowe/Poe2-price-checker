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
async fn the_release_list_is_one_request_with_its_notes() {
    use wiremock::matchers::query_param;
    let github = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/chesrowe/Poe2-price-checker/releases"))
        .and(query_param("per_page", "30"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r###"[{"tag_name":"v0.2.0","html_url":"https://example.com/r/0.2.0",
                 "body":"## What's changed\n- New.\n","assets":[]},
                {"tag_name":"v0.1.9","html_url":"https://example.com/r/0.1.9","body":null}]"###,
            "application/json",
        ))
        .expect(1)
        .mount(&github)
        .await;
    let releases = pricer_net::update::releases("tester@example.com", &github.uri())
        .await
        .unwrap();
    assert_eq!(releases.len(), 2);
    let notes = pricer_core::update::notes_since(&releases, Some("0.1.9"), "0.2.0");
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].items, ["New."]);

    let private = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&private)
        .await;
    assert!(
        pricer_net::update::releases("tester@example.com", &private.uri())
            .await
            .unwrap()
            .is_empty()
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

/// An exe asset served by `server` at `/dl/poe2.exe`, described with
/// `size` and `digest`.
fn exe_asset(server: &MockServer, size: u64, digest: Option<String>) -> pricer_core::update::Asset {
    pricer_core::update::Asset {
        name: "poe2-pricer-0.2.0-windows-x64.exe".into(),
        browser_download_url: format!("{}/dl/poe2.exe", server.uri()),
        size,
        digest,
    }
}

/// `b"new program"`'s SHA-256.
const NEW_PROGRAM_SHA256: &str = "8c1e1c3bc9c5e6ba3c7b1a5bb5dc1a7a5b1a1e7e2e7e0b3f37b6d2b1b0e1b7b8";

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[tokio::test]
async fn the_program_is_downloaded_only_as_github_describes_it() {
    let body = b"new program".to_vec();
    let good = format!("sha256:{}", sha256_hex(&body));
    assert_ne!(
        good,
        format!("sha256:{NEW_PROGRAM_SHA256}"),
        "a made-up checksum"
    );
    let github = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/dl/poe2.exe"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body.clone()))
        .mount(&github)
        .await;
    let size = body.len() as u64;
    let got = pricer_net::update::download(
        "tester@example.com",
        &exe_asset(&github, size, Some(good.clone())),
    )
    .await
    .unwrap();
    assert_eq!(got, body);

    // Another checksum, another size, or none: refused.
    let wrong = format!("sha256:{NEW_PROGRAM_SHA256}");
    let e =
        pricer_net::update::download("tester@example.com", &exe_asset(&github, size, Some(wrong)))
            .await
            .unwrap_err();
    assert!(e.to_string().contains("checksum doesn't match"), "{e}");
    let e = pricer_net::update::download(
        "tester@example.com",
        &exe_asset(&github, size - 1, Some(good.clone())),
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("bigger than GitHub said"), "{e}");
    let e = pricer_net::update::download(
        "tester@example.com",
        &exe_asset(&github, size + 1, Some(good.clone())),
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("came short"), "{e}");
    let e = pricer_net::update::download("tester@example.com", &exe_asset(&github, size, None))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("no checksum"), "{e}");
}

#[tokio::test]
async fn a_failed_download_is_an_error_and_no_contact_sends_nothing() {
    let github = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&github)
        .await;
    let digest = Some(format!("sha256:{NEW_PROGRAM_SHA256}"));
    let e = pricer_net::update::download(
        "tester@example.com",
        &exe_asset(&github, 11, digest.clone()),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(e, pricer_net::NetError::Status { status: 404, .. }),
        "{e:?}"
    );
    let quiet = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&quiet)
        .await;
    let e = pricer_net::update::download("", &exe_asset(&quiet, 11, digest))
        .await
        .unwrap_err();
    assert_eq!(e, pricer_net::NetError::NoContact);
}
