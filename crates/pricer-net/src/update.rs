//! The update check: the newest release on GitHub (one request, with the
//! app's User-Agent), and the download of its program, checked against the
//! checksum GitHub gives.

use std::time::Duration;

use pricer_core::update::{Asset, Release};
use sha2::{Digest, Sha256};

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

/// The largest program the updater downloads (the exe is about 20 MB).
pub const MAX_DOWNLOAD: u64 = 200 * 1024 * 1024;
/// How long the download may take.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

/// Downloads `asset` and checks it is what GitHub says: its size and its
/// SHA-256. Nothing unchecked is returned: an asset without a checksum is
/// refused.
pub async fn download(contact_email: &str, asset: &Asset) -> Result<Vec<u8>, NetError> {
    let unexpected = |message: String| NetError::Unexpected {
        service: SERVICE,
        message,
    };
    let Some(want) = asset.sha256() else {
        return Err(unexpected(format!("{} has no checksum", asset.name)));
    };
    if asset.size > MAX_DOWNLOAD {
        return Err(unexpected(format!(
            "{} is too big ({} bytes)",
            asset.name, asset.size
        )));
    }
    // The usual timeout is for small answers; this is a program.
    let client = crate::http::client_with_timeout(contact_email, DOWNLOAD_TIMEOUT)?;
    let mut response = client
        .get(&asset.browser_download_url)
        .header("Accept", "application/octet-stream")
        .send()
        .await
        .map_err(crate::http::network(SERVICE))?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(NetError::Status {
            service: SERVICE,
            status,
        });
    }
    let mut bytes = Vec::with_capacity(usize::try_from(asset.size).unwrap_or(0));
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(crate::http::network(SERVICE))?
    {
        bytes.extend_from_slice(&chunk);
        if bytes.len() as u64 > asset.size {
            return Err(unexpected(format!(
                "{} is bigger than GitHub said ({} bytes)",
                asset.name, asset.size
            )));
        }
    }
    if bytes.len() as u64 != asset.size {
        return Err(unexpected(format!(
            "{} came short: {} of {} bytes",
            asset.name,
            bytes.len(),
            asset.size
        )));
    }
    let got = hex(&Sha256::digest(&bytes));
    if got != want {
        return Err(unexpected(format!(
            "{}'s checksum doesn't match (sha256 {got}, not {want})",
            asset.name
        )));
    }
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
