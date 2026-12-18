//! GGG's account API, for importing a character into Path of Building:
//! the token requests of the sign-in and the two character requests. Each
//! names the app (its User-Agent); a 429 or a penalty the server reports
//! blocks every request here until it ends, and a wait is never queued
//! (rule 4).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pricer_core::account::{self, CharacterSummary, Token};
use sha2::{Digest, Sha256};

use crate::NetError;
use crate::http::{network, read_body};
use crate::rate_limit::{parse_retry_after, read_headers};

const SERVICE: &str = "pathofexile.com";

/// A PKCE pair and the state for one sign-in.
#[derive(Debug, Clone)]
pub struct SignIn {
    pub verifier: String,
    pub challenge: String,
    pub state: String,
}

impl SignIn {
    /// From 32 random bytes for the verifier and 16 for the state.
    pub fn new(random: &[u8; 48]) -> SignIn {
        let verifier = account::base64url(&random[..32]);
        let challenge = account::base64url(&Sha256::digest(verifier.as_bytes()));
        let state = account::base64url(&random[32..]);
        SignIn {
            verifier,
            challenge,
            state,
        }
    }
}

/// PoB's name for a character: the SHA-1 of its name, in hex.
pub fn character_hash(name: &str) -> String {
    use sha1::Sha1;
    Sha1::digest(name.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Until when GGG's account API refused more requests (a 429, or a
/// penalty it reported), by the servers asked (`www` and `api`, so a
/// stand-in's block is its own). Kept for the whole process, not per
/// client: the app makes a client (and a runtime) for each import, and a
/// block kept in the client was forgotten by the next one, so the campaign
/// tracker asked again every 90 s through a penalty (audit 2026-12-18,
/// finding 7; rule 4). A std `Instant`, as no one runtime's clock outlives
/// the clients.
static BLOCKED_UNTIL: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);

/// The client. Any number may be made: the blocks the server sets are
/// kept process-wide ([`BLOCKED_UNTIL`]).
pub struct AccountClient {
    http: reqwest::Client,
    www: String,
    api: String,
}

impl AccountClient {
    /// `www` and `api`: GGG's website and API (stand-ins in tests).
    pub fn new(contact_email: &str, www: &str, api: &str) -> Result<AccountClient, NetError> {
        Ok(AccountClient {
            http: crate::http::limited_client(contact_email)?,
            www: www.trim_end_matches('/').to_owned(),
            api: api.trim_end_matches('/').to_owned(),
        })
    }

    /// The key of this client's servers in [`BLOCKED_UNTIL`].
    fn servers(&self) -> String {
        format!("{} {}", self.www, self.api)
    }

    fn blocked_until(&self) -> Option<Instant> {
        let blocks = BLOCKED_UNTIL.lock().unwrap_or_else(|e| e.into_inner());
        blocks.as_ref()?.get(&self.servers()).copied()
    }

    /// Blocks every request to these servers until `until` (never shortens
    /// a block already longer).
    fn block_until(&self, until: Instant) {
        let mut blocks = BLOCKED_UNTIL.lock().unwrap_or_else(|e| e.into_inner());
        let entry = blocks
            .get_or_insert_with(HashMap::new)
            .entry(self.servers())
            .or_insert(until);
        *entry = (*entry).max(until);
    }

    /// The sign-in page for `sign_in`, redirecting to `port`.
    pub fn authorize_url(&self, sign_in: &SignIn, port: u16) -> String {
        account::authorize_url(&self.www, &sign_in.state, &sign_in.challenge, port)
    }

    /// Trades the sign-in's code for a token.
    pub async fn exchange(
        &self,
        code: &str,
        sign_in: &SignIn,
        port: u16,
    ) -> Result<Token, NetError> {
        let mut t = self
            .token(account::code_form(code, &sign_in.verifier, port), None)
            .await?;
        // GGG says what it granted; if it ever doesn't, it is what was asked.
        if t.scope.is_none() {
            t.scope = Some(account::SCOPES.to_owned());
        }
        Ok(t)
    }

    /// A new token for `old`, by its refresh token.
    pub async fn refresh(&self, old: &Token) -> Result<Token, NetError> {
        let refresh = old.refresh_token.as_deref().ok_or(NetError::Api {
            service: SERVICE,
            code: 401,
            message: "the sign-in has ended: sign in again".into(),
        })?;
        let mut t = self
            .token(account::refresh_form(refresh), Some(refresh))
            .await?;
        if t.account.is_none() {
            t.account.clone_from(&old.account);
        }
        // A refresh keeps what was granted when GGG doesn't say it again.
        if t.scope.is_none() {
            t.scope.clone_from(&old.scope);
        }
        Ok(t)
    }

    async fn token(&self, form: String, old_refresh: Option<&str>) -> Result<Token, NetError> {
        let url = format!("{}/oauth/token", self.www);
        let body = self
            .send(
                self.http
                    .post(&url)
                    .header("Content-Type", "application/x-www-form-urlencoded")
                    .body(form),
            )
            .await?;
        account::read_token(&body, now_unix(), old_refresh).map_err(|e| NetError::Unexpected {
            service: SERVICE,
            message: e.to_string(),
        })
    }

    /// The account's PoE2 characters.
    pub async fn characters(&self, token: &Token) -> Result<Vec<CharacterSummary>, NetError> {
        let url = format!("{}/character/{}", self.api, account::REALM);
        let body = self
            .send(self.http.get(&url).bearer_auth(&token.access_token))
            .await?;
        account::read_characters(&body).map_err(|e| NetError::Unexpected {
            service: SERVICE,
            message: e.to_string(),
        })
    }

    /// One character, whole (equipment, skills, passives), for PoB.
    pub async fn character(
        &self,
        token: &Token,
        name: &str,
    ) -> Result<serde_json::Value, NetError> {
        let url = format!("{}{}", self.api, account::character_path(name));
        let body = self
            .send(self.http.get(&url).bearer_auth(&token.access_token))
            .await?;
        account::read_character(&body).map_err(|e| NetError::Unexpected {
            service: SERVICE,
            message: e.to_string(),
        })
    }

    /// Sends one request, unless the server blocked us; reads its limits.
    async fn send(&self, request: reqwest::RequestBuilder) -> Result<String, NetError> {
        let now = Instant::now();
        if let Some(until) = self.blocked_until()
            && until > now
        {
            return Err(NetError::Penalized {
                service: SERVICE,
                retry_in: until - now,
            });
        }
        let response = request.send().await.map_err(network(SERVICE))?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        // A penalty the server reports, or a 429's wait: nothing more until
        // it ends.
        let mut block = header("retry-after")
            .and_then(|v| parse_retry_after(&v))
            .filter(|_| response.status().as_u16() == 429);
        if let Some(limits) = read_headers(header) {
            let left = limits
                .rules
                .iter()
                .filter_map(|(_, s)| s.map(|s| s.penalty_left))
                .max()
                .unwrap_or_default();
            if left > Duration::ZERO {
                block = Some(block.unwrap_or_default().max(left));
            }
        }
        let status_429 = response.status().as_u16() == 429;
        if status_429 && block.is_none() {
            block = Some(Duration::from_secs(60));
        }
        if let Some(wait) = block {
            self.block_until(Instant::now() + wait);
            if status_429 {
                return Err(NetError::Penalized {
                    service: SERVICE,
                    retry_in: wait,
                });
            }
        }
        let (status, body) = read_body(SERVICE, response).await?;
        match status.as_u16() {
            200 => Ok(body),
            401 => Err(NetError::Api {
                service: SERVICE,
                code: 401,
                message: "the sign-in was refused: sign in again".into(),
            }),
            404 => Err(NetError::Api {
                service: SERVICE,
                code: 404,
                message: "not found (is the character's profile on another account?)".into(),
            }),
            s => {
                // An OAuth error says why.
                let why = serde_json::from_str::<serde_json::Value>(&body)
                    .ok()
                    .and_then(|v| {
                        v["error_description"]
                            .as_str()
                            .or(v["error"]["message"].as_str())
                            .or(v["error"].as_str())
                            .map(str::to_owned)
                    });
                match why {
                    Some(message) => Err(NetError::Api {
                        service: SERVICE,
                        code: i64::from(s),
                        message,
                    }),
                    None => Err(NetError::Status {
                        service: SERVICE,
                        status: s,
                    }),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_follows_rfc_7636s_example() {
        // RFC 7636, appendix B: the verifier's bytes and its challenge.
        let mut random = [0u8; 48];
        random[..32].copy_from_slice(&[
            116, 24, 223, 180, 151, 153, 224, 37, 79, 250, 96, 125, 216, 173, 187, 186, 22, 212,
            37, 77, 105, 214, 191, 240, 91, 88, 5, 88, 83, 132, 141, 121,
        ]);
        let s = SignIn::new(&random);
        assert_eq!(s.verifier, "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert_eq!(s.challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(s.state, "AAAAAAAAAAAAAAAAAAAAAA");
    }

    #[test]
    fn a_characters_hash_is_pobs_sha1_of_its_name() {
        assert_eq!(
            character_hash("abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
    }
}
