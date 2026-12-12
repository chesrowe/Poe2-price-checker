//! The update check: the newest release on GitHub, asked for only when the
//! user clicks "Check for updates" (one request, with the app's User-Agent).

use pricer_core::update::Release;

use crate::NetError;

const SERVICE: &str = "GitHub";
/// GitHub's API.
pub const API_URL: &str = "https://api.github.com";
/// The app's repository.
pub const REPO: &str = "chesrowe/Poe2-price-checker";

/// The newest published release; `None` when there is none to see (a
/// private repository answers 404 to anyone not signed in).
pub async fn latest(contact_email: &str, api_url: &str) -> Result<Option<Release>, NetError> {
    let client = crate::http::client(contact_email)?;
    let url = format!(
        "{}/repos/{REPO}/releases/latest",
        api_url.trim_end_matches('/')
    );
    let response = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| NetError::Network {
            service: SERVICE,
            message: e.to_string(),
        })?;
    match response.status().as_u16() {
        404 => Ok(None),
        200 => response
            .json::<Release>()
            .await
            .map(Some)
            .map_err(|e| NetError::Unexpected {
                service: SERVICE,
                message: e.to_string(),
            }),
        status => Err(NetError::Status {
            service: SERVICE,
            status,
        }),
    }
}
