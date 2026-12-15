//! The one HTTP client setup every request goes through.

use std::sync::Once;
use std::time::Duration;

use crate::error::NetError;
use crate::user_agent;

/// How long one request may take.
pub const TIMEOUT: Duration = Duration::from_secs(15);

/// A client that names the app in every request's User-Agent. Refused
/// without a contact email, so nothing goes out unidentified.
pub fn client(contact_email: &str) -> Result<reqwest::Client, NetError> {
    client_with_timeout(contact_email, TIMEOUT)
}

/// [`client`], for a request that may take longer (a download).
pub fn client_with_timeout(
    contact_email: &str,
    timeout: Duration,
) -> Result<reqwest::Client, NetError> {
    static PROVIDER: Once = Once::new();
    PROVIDER.call_once(|| {
        // reqwest is built without a crypto provider; ring needs no C toolchain
        // beyond the platform's. Fails only if another one was installed first.
        #[expect(deprecated, reason = "ring lacks post-quantum key exchange; aws-lc would need CMake and NASM on Windows")]
        let provider = rustls::crypto::ring::default_provider();
        let _ = provider.install_default();
    });
    reqwest::Client::builder()
        .user_agent(user_agent(contact_email)?)
        .timeout(timeout)
        .build()
        .map_err(|e| NetError::Network {
            service: "client setup",
            message: e.to_string(),
        })
}

/// What a response's body is, before it is read as the JSON expected.
pub(crate) async fn read_body(
    service: &'static str,
    response: reqwest::Response,
) -> Result<(reqwest::StatusCode, String), NetError> {
    let status = response.status();
    let html = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("text/html"));
    let body = response.text().await.map_err(|e| NetError::Network {
        service,
        message: e.to_string(),
    })?;
    if status == reqwest::StatusCode::FORBIDDEN && (html || body.trim_start().starts_with('<')) {
        return Err(NetError::Challenged { service });
    }
    Ok((status, body))
}

pub(crate) fn network(service: &'static str) -> impl Fn(reqwest::Error) -> NetError {
    move |e| NetError::Network {
        service,
        message: e.without_url().to_string(),
    }
}
