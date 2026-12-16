//! Craft of Exile's data against wiremock, never the site itself (rule 9).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pricer_net::NetError;
use pricer_net::cache::DiskCache;
use pricer_net::coe::CoeClient;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const PAGE_V1: &str = r#"<script src="json/poe2/1.0.0.1/data.json?v=1"></script>"#;
const PAGE_V2: &str = r#"<script src="json/poe2/1.0.0.2/data.json?v=2"></script>"#;
const DATA: &str = r#"coedata={"items":{"entries":[
    {"id":1,"key":"Metadata/Items/Rings/FourRing1","class":33},
    {"id":2,"key":"Metadata/Items/Currency/CurrencyEssenceAttribute"}]},
    "mods":{"entries":[{"id":0,"key":"Strength1","group":1}]},
    "modgroups":{"entries":[{"id":1,"tags":[7],"type":2,"influence":6}]},
    "tags":{"entries":[{"id":7,"key":"attribute","label":1}]},
    "classes":{"entries":[{"id":33,"class":5}]},
    "essences":{"entries":[{"id":0,"item":2,"type":1}],"byessences":{"0":{"5":[0]}}},
    "classmods":{"33":{"0":1000}}};trailing"#;

async fn page(server: &MockServer, body: &str, times: u64) {
    Mock::given(method("GET"))
        .and(path("/"))
        .and(query_param("game", "poe2"))
        .and(header(
            "user-agent",
            format!(
                "poe2-pricer/{} (contact: tester@example.com)",
                pricer_net::VERSION
            )
            .as_str(),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .expect(times)
        .mount(server)
        .await;
}

async fn data(server: &MockServer, file: &str, times: u64) {
    Mock::given(method("GET"))
        .and(path(file))
        .respond_with(ResponseTemplate::new(200).set_body_string(DATA))
        .expect(times)
        .mount(server)
        .await;
}

fn client(server: &MockServer, dir: &std::path::Path) -> CoeClient {
    CoeClient::new("tester@example.com", &server.uri(), DiskCache::new(dir)).unwrap()
}

/// Makes the kept copy look `age` old.
fn age_kept(dir: &std::path::Path, age: Duration) {
    let file = dir.join("data.json");
    let mut kept: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let then = SystemTime::now() - age;
    kept["checked_unix"] = then.duration_since(UNIX_EPOCH).unwrap().as_secs().into();
    std::fs::write(&file, serde_json::to_vec(&kept).unwrap()).unwrap();
}

#[tokio::test]
async fn the_page_then_the_data_once_and_kept_for_a_day() {
    let site = MockServer::start().await;
    page(&site, PAGE_V1, 1).await;
    data(&site, "/json/poe2/1.0.0.1/data.json", 1).await;
    let dir = tempfile::tempdir().unwrap();
    let coe = client(&site, dir.path());
    assert!(coe.cached().is_none());

    let got = coe.data().await.unwrap();
    assert!(!got.stale);
    assert_eq!(got.data.patch, "1.0.0.1");
    assert_eq!(
        got.data.mods_of("Metadata/Items/Rings/FourRing1"),
        [("Strength1".to_owned(), 1000)]
    );
    // Asked again (and by a new client on the same folder): the kept copy,
    // no request (the mocks expect one each).
    assert_eq!(coe.data().await.unwrap().data, got.data);
    assert_eq!(
        client(&site, dir.path()).data().await.unwrap().data,
        got.data
    );
}

#[tokio::test]
async fn after_a_day_only_the_page_is_asked_unless_it_names_a_new_file() {
    let site = MockServer::start().await;
    page(&site, PAGE_V1, 2).await;
    data(&site, "/json/poe2/1.0.0.1/data.json", 1).await;
    let dir = tempfile::tempdir().unwrap();
    let coe = client(&site, dir.path());
    coe.data().await.unwrap();
    age_kept(dir.path(), Duration::from_secs(25 * 3600));
    let again = coe.data().await.unwrap();
    assert!(!again.stale);
    site.verify().await;

    // A new file named: fetched.
    let site = MockServer::start().await;
    page(&site, PAGE_V2, 1).await;
    data(&site, "/json/poe2/1.0.0.2/data.json", 1).await;
    let coe = client(&site, dir.path());
    age_kept(dir.path(), Duration::from_secs(25 * 3600));
    assert_eq!(coe.data().await.unwrap().data.patch, "1.0.0.2");
}

#[tokio::test]
async fn a_failed_refresh_uses_the_kept_copy_and_waits_an_hour() {
    let site = MockServer::start().await;
    page(&site, PAGE_V1, 1).await;
    data(&site, "/json/poe2/1.0.0.1/data.json", 1).await;
    let dir = tempfile::tempdir().unwrap();
    client(&site, dir.path()).data().await.unwrap();
    age_kept(dir.path(), Duration::from_secs(25 * 3600));

    let down = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&down)
        .await;
    let coe = client(&down, dir.path());
    let got = coe.data().await.unwrap();
    assert!(got.stale);
    assert_eq!(got.data.patch, "1.0.0.1");
    // Within the hour: not asked again.
    assert!(coe.data().await.unwrap().stale);
}

#[tokio::test]
async fn nothing_kept_and_the_site_down_is_an_error_and_no_contact_sends_nothing() {
    let down = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&down)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let e = client(&down, dir.path()).data().await.unwrap_err();
    assert!(matches!(e, NetError::Status { status: 500, .. }), "{e:?}");

    let page_without = MockServer::start().await;
    page(&page_without, "<html></html>", 1).await;
    let e = client(&page_without, dir.path()).data().await.unwrap_err();
    assert!(matches!(e, NetError::Unexpected { .. }), "{e:?}");

    assert!(matches!(
        CoeClient::new("", &down.uri(), DiskCache::new(dir.path())),
        Err(NetError::NoContact)
    ));
}
