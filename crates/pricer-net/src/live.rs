//! Live search alerts: the trade site's live-search socket for a search,
//! opened with the user's own POESESSID (the user's decision, 2026-12-12;
//! see CLAUDE.md rule 7), and the new listings it announces, fetched
//! through the trade client (so under its rate limits): a token with the
//! same session, as the site requires (the user's decision, 2026-12-14).
//!
//! The socket is opened once. When it closes or fails it is not opened
//! again by itself (rule 4: no retry loops); the overlay offers to. A
//! challenge page (Cloudflare) is reported, never worked around (rule 10).

use std::collections::VecDeque;
use std::fmt;
use std::net::SocketAddr;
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
/// Each stage of opening the socket must be done by then: reaching the
/// site, securing the connection, and the site accepting the live search
/// (one it doesn't accept can hang rather than fail).
const STAGE_TIMEOUT: Duration = Duration::from_secs(12);
/// How long one of the site's addresses may take to connect before the
/// next is tried beside it (reqwest's own wait, "happy eyeballs"): an
/// address that hangs, as IPv6 does on some networks, then doesn't hold
/// the others up. Searches go through reqwest, so without this a PC could
/// search fine and still not open a live search.
const NEXT_ADDRESS_AFTER: Duration = Duration::from_millis(300);
/// A ping this often keeps the socket open.
const PING_EVERY: Duration = Duration::from_secs(25);
/// The site the socket says it comes from.
const ORIGIN: &str = "https://www.pathofexile.com";

/// The user's POESESSID. Never printed: its `Debug` hides it.
#[derive(Clone, PartialEq, Eq)]
pub struct Session(String);

impl Session {
    /// A session id as pasted; `None` when it is empty or holds anything
    /// but the characters a cookie value can. Pasted as the cookie (`POESESSID=...`,
    /// as some browsers copy it) or in quotes, the value is taken out.
    pub fn new(id: &str) -> Option<Self> {
        let id = id.trim();
        let id = ["POESESSID=", "POESESSID:", "POESESSID"]
            .iter()
            .find_map(|name| {
                id.get(..name.len())
                    .filter(|p| p.eq_ignore_ascii_case(name))
                    .map(|_| &id[name.len()..])
            })
            .unwrap_or(id);
        let id = id.trim().trim_matches(|c| c == '"' || c == '\'').trim();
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
pub async fn run<T: TradeClient + Sync>(
    base: &str,
    user_agent: &str,
    session: &Session,
    league: &str,
    search_id: &str,
    fetch: &T,
    report: impl Fn(Event) + Send,
) {
    // What happens is logged (never the session), so a live search that
    // doesn't work on some PC can be read from its log.
    let report = |event: Event| {
        match &event {
            Event::Live => tracing::info!(search_id, "live search accepted"),
            Event::Found(found) => {
                tracing::debug!(search_id, listings = found.len(), "live search found")
            }
            Event::FetchFailed { listings, error } => {
                tracing::warn!(search_id, listings, %error, "live search couldn't fetch");
            }
            Event::Ended(None) => tracing::info!(search_id, "live search closed by the site"),
            Event::Ended(Some(why)) => tracing::warn!(search_id, %why, "live search ended"),
        }
        report(event);
    };
    let socket = match connect(base, user_agent, session, league, search_id).await {
        Ok(socket) => socket,
        Err(e) => return report(Event::Ended(Some(e.to_string()))),
    };
    tracing::info!(search_id, "live search open");
    let (mut write, mut read) = socket.split();
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    // Fetches wait here and run one at a time beside the socket, which is
    // read and pinged meanwhile: a burst of new listings (each token is a
    // fetch, paced by the rate limits) mustn't starve it until the site
    // drops it.
    let mut queue: VecDeque<(Vec<String>, bool)> = VecDeque::new();
    let mut current: Option<Fetching<'_>> = None;
    // The socket has ended (why, if not closed by the site): what was
    // announced is still fetched, then the end is reported.
    let mut ended: Option<Option<String>> = None;
    loop {
        if current.is_none()
            && let Some((chunk, tokens)) = queue.pop_front()
        {
            current = Some(Box::pin(async move {
                let fetched = if tokens {
                    fetch.fetch_live(search_id, &chunk[0], session).await
                } else {
                    fetch.fetch(search_id, &chunk).await
                };
                (chunk.len(), fetched)
            }));
        }
        if current.is_none()
            && let Some(why) = ended.take()
        {
            return report(Event::Ended(why));
        }
        tokio::select! {
            (listings, fetched) = async { current.as_mut().expect("guarded").await }, if current.is_some() => {
                current = None;
                match fetched {
                    Ok(found) => report(Event::Found(found)),
                    Err(e) => report(Event::FetchFailed { listings, error: e.to_string() }),
                }
            }
            _ = ping.tick(), if ended.is_none() => {
                if let Err(e) = write.send(tungstenite::Message::Ping(Vec::new().into())).await {
                    ended = Some(Some(format!("the live search stopped: {e}")));
                }
            }
            frame = read.next(), if ended.is_none() => {
                let text = match frame {
                    None | Some(Ok(tungstenite::Message::Close(_))) => {
                        ended = Some(None);
                        continue;
                    }
                    Some(Err(e)) => {
                        ended = Some(Some(format!("the live search stopped: {e}")));
                        continue;
                    }
                    Some(Ok(tungstenite::Message::Text(text))) => text,
                    Some(Ok(_)) => continue,
                };
                let message = live::parse(&text);
                if message == Message::Other {
                    // Not a listing (a keep-alive, or a form not known yet):
                    // its start, to learn what the site sends.
                    let start: String = text.chars().take(120).collect();
                    tracing::debug!(search_id, %start, "live search said something else");
                }
                match message {
                    Message::Auth(true) => report(Event::Live),
                    Message::Auth(false) => {
                        return report(Event::Ended(Some(
                            "the trade site refused the session: log in on the site and paste a fresh POESESSID".into(),
                        )));
                    }
                    Message::New { ids, tokens } => {
                        // Tokens one a fetch (two in one were refused), with the
                        // session they were sent to (fetch_live); ids ten, anonymous.
                        let batch = if tokens { 1 } else { 10 };
                        for chunk in ids.chunks(batch) {
                            if queue.len() >= QUEUED_MOST {
                                // Fetching them all would take minutes; the
                                // trade site shows them.
                                report(Event::FetchFailed {
                                    listings: chunk.len(),
                                    error: format!("over {QUEUED_MOST} fetches waiting: not fetched"),
                                });
                            } else {
                                queue.push_back((chunk.to_vec(), tokens));
                            }
                        }
                    }
                    Message::Other => {}
                }
            }
        }
    }
}

/// A fetch under way: how many listings it asks for, and its answer.
type Fetching<'a> = std::pin::Pin<
    Box<dyn Future<Output = (usize, Result<Vec<FetchResult>, NetError>)> + Send + 'a>,
>;

/// The most fetches waiting at once; past it, new listings are reported as
/// not fetched.
const QUEUED_MOST: usize = 20;

/// What a handshake probe changes from the app's own handshake.
#[doc(hidden)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    /// The session as the app sends it.
    Session,
    /// No cookie at all.
    NoCookie,
    /// A made-up session of the right shape.
    MadeUp,
    /// The session and this POETOKEN cookie (the site's own JWT).
    SessionAndToken(&'static str),
    /// Only this POETOKEN cookie.
    TokenOnly(&'static str),
    /// The session and this cf_clearance cookie (Cloudflare's).
    SessionAndClearance(&'static str),
}

/// Which addresses a probe may use.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Any,
    V4,
    V6,
}

/// Opens the socket with `user_agent` and closes it at once: `Ok` if the
/// site took the handshake. Only for the ignored live tests, which compare
/// handshakes; the app itself always sends its own User-Agent (rule 5).
#[doc(hidden)]
pub async fn try_handshake(
    base: &str,
    user_agent: &str,
    session: &Session,
    league: &str,
    search_id: &str,
    probe: Probe,
    family: Family,
) -> Result<(), NetError> {
    let made_up = Session::new("0123456789abcdef0123456789abcdef").expect("a made-up session");
    let cookie = match probe {
        Probe::Session => Some(format!("POESESSID={}", session.expose())),
        Probe::NoCookie => None,
        Probe::MadeUp => Some(format!("POESESSID={}", made_up.expose())),
        Probe::SessionAndToken(token) => Some(format!(
            "POESESSID={}; POETOKEN={}",
            session.expose(),
            token.trim()
        )),
        Probe::TokenOnly(token) => Some(format!("POETOKEN={}", token.trim())),
        Probe::SessionAndClearance(clearance) => Some(format!(
            "POESESSID={}; cf_clearance={}",
            session.expose(),
            clearance.trim()
        )),
    };
    let mut socket = open(
        base,
        user_agent,
        cookie.as_deref(),
        family,
        league,
        search_id,
    )
    .await?;
    let _ = socket.close(None).await;
    Ok(())
}

/// Until when the live socket's handshake was refused with a 429, by the
/// site's address (a stand-in's block is its own). Process-wide: each live
/// search opens its socket afresh.
static HANDSHAKE_BLOCKED: std::sync::Mutex<
    Option<std::collections::HashMap<String, std::time::Instant>>,
> = std::sync::Mutex::new(None);

/// How long the handshake at `base` is still blocked, if it is.
fn handshake_blocked(base: &str) -> Option<Duration> {
    let blocks = HANDSHAKE_BLOCKED.lock().unwrap_or_else(|e| e.into_inner());
    let until = *blocks.as_ref()?.get(base.trim_end_matches('/'))?;
    until.checked_duration_since(std::time::Instant::now())
}

fn block_handshakes(base: &str, wait: Duration) {
    let mut blocks = HANDSHAKE_BLOCKED.lock().unwrap_or_else(|e| e.into_inner());
    blocks.get_or_insert_with(Default::default).insert(
        base.trim_end_matches('/').to_owned(),
        std::time::Instant::now() + wait,
    );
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
    let cookie = format!("POESESSID={}", session.expose());
    open(
        base,
        user_agent,
        Some(&cookie),
        Family::Any,
        league,
        search_id,
    )
    .await
}

async fn open(
    base: &str,
    user_agent: &str,
    cookie: Option<&str>,
    family: Family,
    league: &str,
    search_id: &str,
) -> Result<tokio_tungstenite::WebSocketStream<Box<dyn Io>>, NetError> {
    let network = |message: String| NetError::Network {
        service: SERVICE,
        message,
    };
    // A 429 at an earlier handshake: nothing goes out until it ends.
    if let Some(retry_in) = handshake_blocked(base) {
        return Err(NetError::Penalized {
            service: SERVICE,
            retry_in,
        });
    }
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
    if let Some(cookie) = cookie {
        headers.insert("Cookie", value(cookie)?);
    }
    headers.insert("User-Agent", value(user_agent)?);
    headers.insert("Origin", value(ORIGIN)?);

    let late = |stage: &str| network(format!("{stage} took over {}s", STAGE_TIMEOUT.as_secs()));
    let tcp = tokio::time::timeout(STAGE_TIMEOUT, reach(&host, port, family))
        .await
        .map_err(|_| {
            late(
                "reaching the site (searches reach it, so a firewall, VPN or proxy may be \
                  stopping this kind of connection)",
            )
        })?
        .map_err(|e| network(format!("couldn't reach the site: {e}")))?;
    tracing::info!(peer = ?tcp.peer_addr().ok(), "live: reached the site");
    let stream: Box<dyn Io> = if url.scheme() == "wss" {
        use rustls_platform_verifier::ConfigVerifierExt;
        let config = tokio_rustls::rustls::ClientConfig::with_platform_verifier()
            .map_err(|e| network(e.to_string()))?;
        let name = tokio_rustls::rustls::pki_types::ServerName::try_from(host.clone())
            .map_err(|e| network(e.to_string()))?;
        let tls = tokio::time::timeout(
            STAGE_TIMEOUT,
            tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, tcp),
        )
        .await
        .map_err(|_| late("securing the connection"))?
        .map_err(|e| network(format!("couldn't secure the connection: {e}")))?;
        Box::new(tls)
    } else {
        Box::new(tcp)
    };
    let handshake = tokio::time::timeout(
        STAGE_TIMEOUT,
        tokio_tungstenite::client_async(request, stream),
    )
    .await
    .map_err(|_| {
        network(format!(
            "the site didn't accept the live search within {}s (an expired session can do \
             that: log in on the site and paste a fresh POESESSID)",
            STAGE_TIMEOUT.as_secs()
        ))
    })?;
    match handshake {
        Ok((socket, _)) => Ok(socket),
        Err(tungstenite::Error::Http(response)) => {
            let status = response.status().as_u16();
            // A challenge page by its content type, or by its body (as
            // `http::read_body` tells one): a page served as text/plain
            // was read as a session refusal (audit 2026-12-18, rule 10).
            let html = response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|t| t.contains("html"))
                || response
                    .body()
                    .as_deref()
                    .is_some_and(|b| String::from_utf8_lossy(b).trim_start().starts_with('<'));
            if status == 429 {
                // Rule 4: the site's wait is kept, so asking again before
                // it ends sends nothing (it was recorded nowhere before the
                // 2026-12-18 audit). Without a Retry-After, a minute.
                let wait = response
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(crate::rate_limit::parse_retry_after)
                    .unwrap_or(Duration::from_secs(60));
                block_handshakes(base, wait);
                tracing::info!(wait_secs = wait.as_secs(), "live: handshake rate limited");
                return Err(NetError::Penalized {
                    service: SERVICE,
                    retry_in: wait,
                });
            }
            // What the site said, for the log and the message; no cookie
            // header is logged (the answer may set one).
            let said = response
                .body()
                .as_deref()
                .and_then(|b| serde_json::from_slice::<pricer_core::trade::ErrorBody>(b).ok())
                .and_then(|b| b.error)
                .map(|e| e.message)
                .filter(|m| !m.trim().is_empty());
            let headers: Vec<String> = response
                .headers()
                .iter()
                .filter(|(k, _)| !k.as_str().eq_ignore_ascii_case("set-cookie"))
                .map(|(k, v)| format!("{k}: {}", v.to_str().unwrap_or("?")))
                .collect();
            tracing::info!(status, said = ?said, headers = ?headers, "live: handshake refused");
            Err(match status {
                403 if html => NetError::Challenged { service: SERVICE },
                401 | 403 => NetError::Api {
                    service: SERVICE,
                    code: i64::from(status),
                    message: match said {
                        Some(said) => format!(
                            "the site said \"{said}\" (if that's about the session, log in \
                             on the site and paste a fresh POESESSID)"
                        ),
                        None => "the session was refused: log in on the site and paste a \
                                 fresh POESESSID"
                            .into(),
                    },
                },
                404 => NetError::Api {
                    service: SERVICE,
                    code: 404,
                    message: "the search is gone from the trade site (searches expire): \
                              search again, then Live alert"
                        .into(),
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

/// Connects to `host`: its addresses, IPv6 and IPv4 in turn, each given
/// [`NEXT_ADDRESS_AFTER`] before the next is tried beside it; the first
/// to connect is used and the others dropped.
async fn reach(host: &str, port: u16, family: Family) -> Result<TcpStream, String> {
    let addresses: Vec<SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| format!("couldn't look up {host}: {e}"))?
        .filter(|a| match family {
            Family::Any => true,
            Family::V4 => a.is_ipv4(),
            Family::V6 => a.is_ipv6(),
        })
        .collect();
    if addresses.is_empty() {
        return Err(format!("{host} has no address"));
    }
    first_to_connect(interleaved(addresses)).await
}

/// Tries `addresses` in order, each given [`NEXT_ADDRESS_AFTER`] before the
/// next starts beside it; the first connection made, or the last error.
async fn first_to_connect(addresses: Vec<SocketAddr>) -> Result<TcpStream, String> {
    let mut queue = addresses.into_iter();
    let mut tries = tokio::task::JoinSet::new();
    let mut last = String::new();
    loop {
        if let Some(address) = queue.next() {
            tries.spawn(async move {
                TcpStream::connect(address)
                    .await
                    .map_err(|e| format!("{address}: {e}"))
            });
        }
        let more = queue.len() > 0;
        tokio::select! {
            done = tries.join_next() => match done {
                // Every address tried, and failed.
                None => return Err(last),
                Some(Ok(Ok(tcp))) => return Ok(tcp),
                Some(Ok(Err(e))) => last = e,
                Some(Err(e)) => last = e.to_string(),
            },
            () = tokio::time::sleep(NEXT_ADDRESS_AFTER), if more => {}
        }
    }
}

/// Addresses alternating IPv6 and IPv4, IPv6 first (RFC 8305's order).
fn interleaved(addresses: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let (v6, v4): (Vec<_>, Vec<_>) = addresses.into_iter().partition(SocketAddr::is_ipv6);
    let mut out = Vec::with_capacity(v6.len() + v4.len());
    let (mut v6, mut v4) = (v6.into_iter(), v4.into_iter());
    loop {
        match (v6.next(), v4.next()) {
            (None, None) => return out,
            (a, b) => out.extend(a.into_iter().chain(b)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_alternate_ipv6_and_ipv4() {
        let a = |s: &str| s.parse::<SocketAddr>().unwrap();
        let mixed = vec![
            a("1.1.1.1:443"),
            a("2.2.2.2:443"),
            a("3.3.3.3:443"),
            a("[::1]:443"),
        ];
        assert_eq!(
            interleaved(mixed),
            [
                a("[::1]:443"),
                a("1.1.1.1:443"),
                a("2.2.2.2:443"),
                a("3.3.3.3:443")
            ]
        );
        assert!(interleaved(Vec::new()).is_empty());
    }

    #[tokio::test]
    async fn an_address_that_hangs_doesn_t_hold_up_one_that_answers() {
        // A listener that answers, and an address that never does (a
        // non-routable one, as a broken IPv6 route looks): the first is
        // reached in well under the stage's time.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { while listener.accept().await.is_ok() {} });
        let started = std::time::Instant::now();
        let hung: SocketAddr = format!("10.255.255.1:{port}").parse().unwrap();
        let good: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
        let tcp = first_to_connect(vec![hung, good]).await.unwrap();
        assert_eq!(tcp.peer_addr().unwrap(), good);
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
        let refused: SocketAddr = "127.0.0.1:1".parse().unwrap();
        assert!(first_to_connect(vec![refused]).await.is_err());
    }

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
        // As browsers copy the cookie: its name, a colon, quotes.
        for pasted in [
            "POESESSID=abc123",
            "poesessid: abc123",
            "\"abc123\"",
            " 'abc123' ",
        ] {
            assert_eq!(
                Session::new(pasted).map(|s| s.0),
                Some("abc123".to_owned()),
                "{pasted}"
            );
        }
        assert!(Session::new("POESESSID=").is_none());
    }
}
