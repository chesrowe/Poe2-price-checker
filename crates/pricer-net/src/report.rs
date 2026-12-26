//! Sending a bug report the player has read and agreed to.
//!
//! The report becomes an issue on the app's public GitHub page. The app
//! can't open one itself: that takes a GitHub token, and a token shipped in
//! a program anyone can download is everyone's. So it goes to a small relay
//! (`relay/` in the repository) that holds the token, takes a title and a
//! text, and does nothing but open an issue with them.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::NetError;
use crate::http;

/// The relay's address. Empty until Ches has set one up (it needs an
/// account and a token of theirs: relay/README.md says how), and until then
/// the window offers to copy a report instead of sending it.
pub const RELAY: &str = "";

const SERVICE: &str = "the bug report service";
const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Serialize)]
struct Body<'a> {
    title: &'a str,
    body: &'a str,
    version: &'a str,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

/// Sends it; the answer is the new page's address, for the player to look
/// at. Never sent twice by itself: a report whose answer got lost may well
/// have arrived.
pub async fn send(
    relay: &str,
    contact_email: &str,
    title: &str,
    body: &str,
) -> Result<String, NetError> {
    let failed = |message: String| NetError::Network {
        service: SERVICE,
        message,
    };
    // The User-Agent of every other request names the player's contact
    // email. This one is about to be public, so it goes without: checked
    // to be set all the same, as before any request.
    crate::user_agent(contact_email)?;
    http::install_crypto();
    let client = reqwest::Client::builder()
        .user_agent(format!("poe2-pricer/{}", crate::VERSION))
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(http::network(SERVICE))?;
    let response = client
        .post(relay)
        .json(&Body {
            title,
            body,
            version: crate::VERSION,
        })
        .send()
        .await
        .map_err(http::network(SERVICE))?;
    let (status, text) = http::read_body(SERVICE, response).await?;
    let answer: Option<Answer> = serde_json::from_str(&text).ok();
    if !status.is_success() {
        return Err(failed(
            answer
                .and_then(|a| a.error)
                .unwrap_or_else(|| format!("it answered {}", status.as_u16())),
        ));
    }
    // Shown as a link to click, so only ever a page of GitHub's.
    answer
        .and_then(|a| a.url)
        .filter(|u| u.starts_with("https://github.com/"))
        .ok_or_else(|| failed("it didn't say where the report went".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_json, method};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const PAGE: &str = "https://github.com/someone/app/issues/7";

    async fn answers(status: u16, body: serde_json::Value) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .expect(1)
            .mount(&server)
            .await;
        server
    }

    #[tokio::test]
    async fn a_report_goes_out_without_the_players_email() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_json(serde_json::json!({
                "title": "Wrong price", "body": "It said 5.", "version": crate::VERSION,
            })))
            .respond_with(
                ResponseTemplate::new(201).set_body_json(serde_json::json!({ "url": PAGE })),
            )
            .expect(1)
            .mount(&server)
            .await;
        let got = send(&server.uri(), "me@example.com", "Wrong price", "It said 5.").await;
        assert_eq!(got.unwrap(), PAGE);
        let sent = &server.received_requests().await.unwrap()[0];
        assert!(!format!("{:?}", sent.headers).contains("me@example.com"));
    }

    #[tokio::test]
    async fn a_refusal_is_said_in_the_relays_words_and_not_tried_again() {
        let server = answers(
            429,
            serde_json::json!({ "error": "too many reports today" }),
        )
        .await;
        let got = send(&server.uri(), "me@example.com", "a", "b").await;
        assert!(
            got.unwrap_err()
                .to_string()
                .contains("too many reports today")
        );
    }

    #[tokio::test]
    async fn only_a_github_page_is_taken_for_an_answer() {
        let server = answers(201, serde_json::json!({ "url": "https://evil.example/x" })).await;
        assert!(
            send(&server.uri(), "me@example.com", "a", "b")
                .await
                .is_err()
        );
    }
}
