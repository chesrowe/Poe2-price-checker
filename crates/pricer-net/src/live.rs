//! Live search alerts: the trade site's live-search socket for a search,
//! opened with the user's own POESESSID (the user's decision, 2026-12-12;
//! see CLAUDE.md rule 7), and the new listings it announces, fetched
//! through the trade client (so under its rate limits).
//!
//! The socket is opened once. When it closes or fails it is not opened
//! again by itself (rule 4: no retry loops); the overlay offers to. A
//! challenge page (Cloudflare) is reported, never worked around (rule 10).

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use pricer_core::live::{self, Message};
use pricer_core::trade::FetchResult;
use reqwest::Url;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

use crate::NetError;
use crate::trade::TradeClient;

const SERVICE: &str = "the trade site's live search";
/// The live search's path, before the league and the search id.
const LIVE_PATH: &[&str] = &["api", "trade2", "live", "poe2"];
/// The handshake must be done by then: one the site doesn't accept can
/// hang rather than fail.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
/// A ping this often keeps the socket open.
const PING_EVERY: Duration = Duration::from_secs(25);
/// The site the socket says it comes from.
const ORIGIN: &str = "https://www.pathofexile.com";

/// The user's POESESSID. Never printed: its `Debug` hides it.
#[derive(Clone, PartialEq, Eq)]
pub struct Session(String);

impl Session {
    /// A session id as pasted; `None` when it is empty or holds anything
    /// but the characters a cookie value can.
    pub fn new(id: &str) -> Option<Self> {
        let id = id.trim();
        let ok = !id.is_empty() && id.len() <= 256 && id.bytes().all(|b| b.is_ascii_alphanumeric());
        ok.then(|| Self(id.to_owned()))
    }

    /// The value as it is stored (encrypted, by the app).
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Session(hidden)")
    }
}

/// What a live search reports.
#[derive(Debug, Clone)]
pub enum Event {
    /// The site accepted the session: listings will come as they are made.
    Live,
    /// New listings, fetched.
    Found(Vec<FetchResult>),
    /// This many new listings couldn't be fetched (the socket stays open).
    FetchFailed { listings: usize, error: String },
    /// The socket closed (`None`) or failed; it isn't reopened by itself.
    Ended(Option<String>),
}

/// The socket address for a search: the trade site's base with `ws`/`wss`
/// for `http`/`https`.
pub fn socket_url(base: &str, league: &str, search_id: &str) -> Result<Url, NetError> {
    let unexpected = |message: String| NetError::Unexpected {
        service: SERVICE,
        message,
    };
    let mut url = Url::parse(base).map_err(|e| unexpected(format!("bad base URL: {e}")))?;
    let scheme = match url.scheme() {
        "https" | "wss" => "wss",
        "http" | "ws" => "ws",
        other => return Err(unexpected(format!("can't open a socket over {other}"))),
    };
    url.set_scheme(scheme)
        .map_err(|()| unexpected("bad scheme".into()))?;
    url.path_segments_mut()
        .map_err(|()| unexpected("bad base URL".into()))?
        .pop_if_empty()
        .extend(LIVE_PATH)
        .extend([league, search_id]);
    Ok(url)
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// Runs a live search until its socket closes or fails, calling `report`
/// with what happens. `base` is the trade site (or a stand-in), `fetch`
/// the client its listings are fetched with.
pub async fn run<T: TradeClient>(
    base: &str,
    user_agent: &str,
    session: &Session,
    league: &str,
    search_id: &str,
    fetch: &T,
    report: impl Fn(Event) + Send,
) {
    let socket = match tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        connect(base, user_agent, session, league, search_id),
    )
    .await
    {
        Ok(Ok(socket)) => socket,
        Ok(Err(e)) => return report(Event::Ended(Some(e.to_string()))),
        Err(_) => {
            return report(Event::Ended(Some(
                "the trade site didn't answer the live search in time (an expired session \
                 can do that: paste a fresh POESESSID)"
                    .into(),
            )));
        }
    };
    let (mut write, mut read) = socket.split();
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    loop {
        tokio::select! {
            _ = ping.tick() => {
                if let Err(e) = write.send(tungstenite::Message::Ping(Vec::new().into())).await {
                    return report(Event::Ended(Some(format!("the live search stopped: {e}"))));
                }
            }
            frame = read.next() => {
                let text = match frame {
                    None | Some(Ok(tungstenite::Message::Close(_))) => return report(Event::Ended(None)),
                    Some(Err(e)) => return report(Event::Ended(Some(format!("the live search stopped: {e}")))),
                    Some(Ok(tungstenite::Message::Text(text))) => text,
                    Some(Ok(_)) => continue,
                };
                match live::parse(&text) {
                    Message::Auth(true) => report(Event::Live),
                    Message::Auth(false) => {
                        return report(Event::Ended(Some(
                            "the trade site refused the session: log in on the site and paste a fresh POESESSID".into(),
                        )));
                    }
                    Message::New { ids, tokens } => {
                        // Tokens one a fetch (two in one were refused), ids ten.
                        let batch = if tokens { 1 } else { 10 };
                        for chunk in ids.chunks(batch) {
                            match fetch.fetch(search_id, chunk).await {
                                Ok(found) => report(Event::Found(found)),
                                Err(e) => report(Event::FetchFailed {
                                    listings: chunk.len(),
                                    error: e.to_string(),
                                }),
                            }
                        }
                    }
                    Message::Other => {}
                }
            }
        }
    }
}

/// Opens the socket: TCP, TLS for `wss`, then the handshake with the
/// session cookie, the app's User-Agent (rule 5) and the site's Origin.
async fn connect(
    base: &str,
    user_agent: &str,
    session: &Session,
    league: &str,
    search_id: &str,
) -> Result<tokio_tungstenite::WebSocketStream<Box<dyn Io>>, NetError> {
    let network = |message: String| NetError::Network {
        service: SERVICE,
        message,
    };
    let url = socket_url(base, league, search_id)?;
    let host = url.host_str().unwrap_or_default().to_owned();
    let port = url.port_or_known_default().unwrap_or(443);
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|e| network(e.to_string()))?;
    let headers = request.headers_mut();
    let value =
        |v: &str| HeaderValue::from_str(v).map_err(|_| network("a header can't hold that".into()));
    headers.insert("Cookie", value(&format!("POESESSID={}", session.expose()))?);
    headers.insert("User-Agent", value(user_agent)?);
    headers.insert("Origin", value(ORIGIN)?);

    let tcp = TcpStream::connect((host.as_str(), port))
        .await
        .map_err(|e| network(e.to_string()))?;
    let stream: Box<dyn Io> = if url.scheme() == "wss" {
        use rustls_platform_verifier::ConfigVerifierExt;
        let config = tokio_rustls::rustls::ClientConfig::with_platform_verifier()
            .map_err(|e| network(e.to_string()))?;
        let name = tokio_rustls::rustls::pki_types::ServerName::try_from(host.clone())
            .map_err(|e| network(e.to_string()))?;
        let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await
            .map_err(|e| network(e.to_string()))?;
        Box::new(tls)
    } else {
        Box::new(tcp)
    };
    match tokio_tungstenite::client_async(request, stream).await {
        Ok((socket, _)) => Ok(socket),
        Err(tungstenite::Error::Http(response)) => {
            let status = response.status().as_u16();
            let html = response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|t| t.contains("html"));
            Err(match status {
                403 if html => NetError::Challenged { service: SERVICE },
                401 | 403 => NetError::Api {
                    service: SERVICE,
                    code: i64::from(status),
                    message:
                        "the session was refused: log in on the site and paste a fresh POESESSID"
                            .into(),
                },
                429 => NetError::Status {
                    service: SERVICE,
                    status,
                },
                _ => NetError::Status {
                    service: SERVICE,
                    status,
                },
            })
        }
        Err(e) => Err(network(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_url_follows_the_site_s_scheme_and_encodes_the_league() {
        assert_eq!(
            socket_url(
                "https://www.pathofexile.com",
                "Conquerors of Wraeclast",
                "AbC12"
            )
            .unwrap()
            .as_str(),
            "wss://www.pathofexile.com/api/trade2/live/poe2/Conquerors%20of%20Wraeclast/AbC12"
        );
        assert_eq!(
            socket_url("http://127.0.0.1:9000/", "Standard", "x")
                .unwrap()
                .as_str(),
            "ws://127.0.0.1:9000/api/trade2/live/poe2/Standard/x"
        );
    }

    #[test]
    fn a_session_is_checked_and_never_printed() {
        assert!(Session::new("").is_none());
        assert!(Session::new("abc def").is_none());
        assert!(Session::new("abc;x=1").is_none());
        let s = Session::new(" 0123abcdef \n").unwrap();
        assert_eq!(s.expose(), "0123abcdef");
        assert_eq!(format!("{s:?}"), "Session(hidden)");
    }
}
